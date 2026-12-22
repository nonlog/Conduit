//! Windows clipboard bridge.
//!
//! `AddClipboardFormatListener` on a message-only window is why there is no timer and
//! no polling here. Exactly one thread is created at startup and joined at shutdown;
//! clipboard traffic never adds a second one, and neither does an image — transcoding
//! happens inline on this same thread, because it is already the thread that must not
//! be a tokio worker.

use anyhow::{anyhow, Result};
use clipboard_win::monitor::{Monitor, Shutdown};
use clipboard_win::{formats, Getter as _, Setter as _};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::sync::broadcast;
use tracing::{debug, info, warn};

use crate::image;

/// Comfortably under the 65519-byte plaintext ceiling once `ClipText` and `Envelope`
/// framing are added. A longer clip is skipped with a log rather than truncated, and
/// rather than handed to `Session::send`, whose refusal would tear down the session.
const MAX_TEXT: usize = 64_000;

/// Matches `MAX_MESSAGE` in the proto. Chunking means the frame ceiling does not apply,
/// but something must bound it, and a clipboard is not a file transfer: 10 MiB is a
/// generous phone screenshot and a cheap thing to refuse before allocating.
pub const MAX_IMAGE: usize = 10 * 1024 * 1024;

/// Depth 4: clipboard changes are human-paced, so a full ring means the session is
/// wedged and the newest clip is the only one worth keeping anyway. Broadcast rather
/// than mpsc because the bridge outlives sessions — each session subscribes, and a
/// clip copied while nothing is connected simply ages out.
const QUEUE: usize = 16;

/// What one clipboard change carries.
///
/// `Arc` on the image because every session subscriber gets a clone of this value, and
/// a broadcast ring of depth 4 would otherwise hold four copies of a 10 MiB screenshot.
#[derive(Clone, Debug)]
pub enum Clip {
    Text(String),
    /// Always PNG. The wire format is PNG in both directions, so a `CF_DIB` is
    /// transcoded on the way out and back on the way in, never sent raw.
    Image(Arc<Vec<u8>>),
    /// Windows Explorer `Ctrl+C` file list (`CF_HDROP`), opt-in via `clipboard_files=true`.
    Files(Vec<PathBuf>),
}

/// Windows puts CRLF on the clipboard; the wire and Android both use LF.
/// Broadcast clipboard item tagged with its originating peer (`None` = local Windows copy).
/// Peer sessions skip events whose `origin_peer_id` matches themselves so multi-device relay
/// (`Phone A -> PC -> Phone B`) never loops back to the sender.
#[derive(Clone, Debug)]
pub struct ClipEvent {
    pub origin_peer_id: Option<String>,
    pub hops: u32,
    pub clip: Clip,
}

fn to_lf(s: &str) -> String {
    s.replace("\r\n", "\n")
}

fn to_crlf(s: &str) -> String {
    to_lf(s).replace('\n', "\r\n")
}

/// How long a remote write's `WM_CLIPBOARDUPDATE` echo is suppressed.
const REMOTE_ECHO_WINDOW: Duration = Duration::from_secs(30);

/// Duplicate `WM_CLIPBOARDUPDATE` bursts from a single `Ctrl+C` (e.g. multi-format writes)
/// are suppressed within this window, while an intentional re-copy afterwards is sent again.
const LOCAL_BURST_WINDOW: Duration = Duration::from_millis(1500);

/// How long an image hash is remembered across peers so slow-relay or 4-device mesh echoes loop 0 times.
const RECENT_IMAGE_WINDOW: Duration = Duration::from_secs(300);

/// How long a text item is remembered across peers to suppress rapid multi-path relay echoes.
const RECENT_TEXT_WINDOW: Duration = Duration::from_secs(30);

const RECENT_CACHE_CAP: usize = 64;

pub fn image_digest(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

/// Bounded backoff delays when another clipboard monitor (Ditto, PowerToys, Chromium) holds
/// `OpenClipboard` at the moment `WM_CLIPBOARDUPDATE` arrives. Fast path is 0 ms.
const OPEN_RETRY_DELAYS_MS: &[u64] = &[0, 10, 20, 40, 60, 80, 100];

/// Identifies clipboard content for echo suppression.
///
/// Text is compared by value, images by length. A digest would be more precise, but the
/// two images this has to tell apart are "the one we just wrote" and "a different one a
/// human copied", and those differ in length essentially always — the failure mode is a
/// re-copy of an image that is byte-identical to the last one, which is a no-op anyway.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
enum Seen {
    #[default]
    Nothing,
    Text(String),
    Image([u8; 32]),
    Files(Vec<PathBuf>),
}

/// Separates remote-to-local echo suppression from local duplicate-event debouncing so
/// intentional re-copies of the same text or image are never permanently locked out.
#[derive(Debug, Default)]
struct EchoGuard {
    remote_write: Option<(Seen, Instant)>,
    last_local: Option<(Seen, Instant)>,
    recent_remote_images: VecDeque<([u8; 32], Instant)>,
    recent_images: VecDeque<([u8; 32], Instant)>,
    recent_texts: VecDeque<(String, Instant)>,
}

impl EchoGuard {
    /// Records an incoming remote write before touching the Windows clipboard.
    /// Returns `false` only if an identical remote write was just applied within the burst window.
    fn begin_remote_write(&mut self, seen: Seen, now: Instant) -> bool {
        if let Some((prev, at)) = &self.remote_write {
            if *prev == seen && now.saturating_duration_since(*at) <= LOCAL_BURST_WINDOW {
                return false;
            }
        }
        if let Seen::Image(digest) = seen {
            self.record_remote_image_echo(digest, now);
        }
        self.remote_write = Some((seen, now));
        true
    }

    /// Records an explicit user-triggered write (e.g. clicking Copy on an OTP toast) so
    /// the clipboard listener suppresses the echo without ever skipping the write itself.
    fn record_explicit_write(&mut self, seen: Seen, now: Instant) {
        self.remote_write = Some((seen, now));
    }

    fn refresh_remote_write(&mut self, seen: Seen, now: Instant) {
        if let Seen::Image(digest) = seen {
            self.record_remote_image_echo(digest, now);
        }
        self.remote_write = Some((seen, now));
    }

    fn record_remote_image_echo(&mut self, digest: [u8; 32], now: Instant) {
        self.prune_recent(now);
        self.recent_remote_images.retain(|(d, _)| *d != digest);
        self.recent_remote_images.push_back((digest, now));
        while self.recent_remote_images.len() > RECENT_CACHE_CAP {
            self.recent_remote_images.pop_front();
        }
    }

    fn prune_recent(&mut self, now: Instant) {
        while self
            .recent_remote_images
            .front()
            .is_some_and(|pair| now.saturating_duration_since(pair.1) > REMOTE_ECHO_WINDOW)
        {
            self.recent_remote_images.pop_front();
        }
        while self
            .recent_images
            .front()
            .is_some_and(|pair| now.saturating_duration_since(pair.1) > RECENT_IMAGE_WINDOW)
        {
            self.recent_images.pop_front();
        }
        while self
            .recent_texts
            .front()
            .is_some_and(|(_, at)| now.saturating_duration_since(*at) > RECENT_TEXT_WINDOW)
        {
            self.recent_texts.pop_front();
        }
    }

    fn record_image_digest(&mut self, digest: [u8; 32], now: Instant) {
        self.prune_recent(now);
        self.recent_images.retain(|(d, _)| *d != digest);
        self.recent_images.push_back((digest, now));
        while self.recent_images.len() > RECENT_CACHE_CAP {
            self.recent_images.pop_front();
        }
    }

    fn record_if_fresh_remote_image(&mut self, digest: [u8; 32], now: Instant) -> bool {
        self.prune_recent(now);
        if self.recent_images.iter().any(|(d, _)| *d == digest) {
            return false;
        }
        self.record_image_digest(digest, now);
        true
    }

    fn record_text_recent(&mut self, text: &str, now: Instant) {
        self.prune_recent(now);
        self.recent_texts.retain(|(t, _)| t != text);
        self.recent_texts.push_back((text.to_owned(), now));
        while self.recent_texts.len() > RECENT_CACHE_CAP {
            self.recent_texts.pop_front();
        }
    }

    fn record_if_fresh_remote_text(&mut self, text: &str, now: Instant) -> bool {
        self.prune_recent(now);
        if self.recent_texts.iter().any(|pair| pair.0 == text) {
            return false;
        }
        self.record_text_recent(text, now);
        true
    }

    /// Clears a pending remote-write echo record when the OS clipboard write failed,
    /// so a retry or explicit Copy click is never blocked by a failed attempt.
    fn clear_remote_write(&mut self, seen: &Seen) {
        if let Seen::Image(digest) = seen {
            self.recent_remote_images.retain(|(d, _)| d != digest);
        }
        if self
            .remote_write
            .as_ref()
            .is_some_and(|(prev, _)| prev == seen)
        {
            self.remote_write = None;
        }
    }

    /// Returns `true` if a local `WM_CLIPBOARDUPDATE` should be broadcast to peers.
    fn should_emit_local(&mut self, seen: &Seen, now: Instant) -> bool {
        self.prune_recent(now);
        if let Seen::Image(digest) = seen {
            if self.recent_remote_images.iter().any(|(d, at)| {
                d == digest && now.saturating_duration_since(*at) <= REMOTE_ECHO_WINDOW
            }) {
                return false;
            }
        }
        if let Some((remote, at)) = &self.remote_write {
            if *remote == *seen && now.saturating_duration_since(*at) <= REMOTE_ECHO_WINDOW {
                if !matches!(seen, Seen::Image(..)) {
                    self.remote_write = None;
                }
                return false;
            }
        }
        if let Some((local, at)) = &self.last_local {
            if *local == *seen && now.saturating_duration_since(*at) <= LOCAL_BURST_WINDOW {
                return false;
            }
        }
        self.last_local = Some((seen.clone(), now));
        match seen {
            Seen::Image(digest) => self.record_image_digest(*digest, now),
            Seen::Text(text) => self.record_text_recent(text, now),
            _ => {}
        }
        true
    }
}

pub struct Bridge {
    /// Tracks remote writes (echo suppression) and recent local emits (burst debounce).
    guard: Arc<Mutex<EchoGuard>>,
    files_enabled: Arc<AtomicBool>,
    tx: broadcast::Sender<ClipEvent>,
    /// Dropping this posts the monitor's close message, which unblocks the thread.
    /// `Mutex` purely for the `Sync` bound `Arc<Bridge>` needs — the raw `HWND` inside
    /// makes `Shutdown` `Send` but not `Sync`, and it is only ever touched in [`Drop`].
    shutdown: Mutex<Option<Shutdown>>,
    thread: Option<JoinHandle<()>>,
}

impl Bridge {
    /// Starts the listener thread.
    pub fn start() -> Result<Self> {
        let (tx, _) = broadcast::channel(QUEUE);
        let guard = Arc::new(Mutex::new(EchoGuard::default()));
        let files_enabled = Arc::new(AtomicBool::new(false));

        // `Monitor` is not Send, so the thread builds it and hands back only the
        // shutdown handle. This channel also carries the construction error out.
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let thread_guard = guard.clone();
        let thread_files = files_enabled.clone();
        let thread_tx = tx.clone();
        let thread = std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                let mut monitor = match Monitor::new() {
                    Ok(m) => m,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                if ready_tx.send(Ok(monitor.shutdown_channel())).is_err() {
                    return; // caller gave up; drop the monitor and unwind
                }
                pump(&mut monitor, &thread_guard, &thread_files, &thread_tx);
            })?;

        let shutdown = match ready_rx.recv() {
            Ok(Ok(shutdown)) => shutdown,
            Ok(Err(e)) => return Err(anyhow!("AddClipboardFormatListener failed: {e}")),
            Err(_) => {
                let _ = thread.join();
                return Err(anyhow!("clipboard thread died before it was ready"));
            }
        };
        info!("clipboard listener up");
        Ok(Self {
            guard,
            files_enabled,
            tx,
            shutdown: Mutex::new(Some(shutdown)),
            thread: Some(thread),
        })
    }

    /// Enables or disables opt-in `Ctrl+C` (`CF_HDROP`) file clipboard bridging.
    pub fn set_files_enabled(&self, enabled: bool) {
        self.files_enabled.store(enabled, Ordering::Release);
    }

    /// Local and peer-relayed clipboard updates, tagged with origin peer id. One
    /// subscription per session; the bridge outlives all of them.
    pub fn subscribe(&self) -> broadcast::Receiver<ClipEvent> {
        self.tx.subscribe()
    }

    /// Relays an authenticated peer's clipboard update to all other connected peers without
    /// looping it back to `origin_peer_id`.
    pub fn relay_from_peer(&self, origin_peer_id: &str, hops: u32, clip: Clip) {
        let _ = self.tx.send(ClipEvent {
            origin_peer_id: Some(origin_peer_id.to_owned()),
            hops,
            clip,
        });
    }

    /// Returns `false` if this exact image was already received, relayed, or sent recently.
    pub fn record_if_fresh_remote_image(&self, bytes: &[u8]) -> bool {
        let digest = image_digest(bytes);
        let mut guard = self.guard.lock().expect("clipboard mutex poisoned");
        guard.record_if_fresh_remote_image(digest, Instant::now())
    }

    /// Remembers a derived/transcoded image digest so peers echoing it back are suppressed.
    pub fn record_image_digest(&self, bytes: &[u8]) {
        let digest = image_digest(bytes);
        let mut guard = self.guard.lock().expect("clipboard mutex poisoned");
        guard.record_image_digest(digest, Instant::now());
    }

    /// Returns `false` if this exact text was already received, relayed, or sent recently.
    pub fn record_if_fresh_remote_text(&self, text: &str) -> bool {
        let normalised = to_lf(text);
        let mut guard = self.guard.lock().expect("clipboard mutex poisoned");
        guard.record_if_fresh_remote_text(&normalised, Instant::now())
    }

    /// Puts remote text on the local clipboard with bounded backoff on `OpenClipboard` contention.
    pub fn apply(&self, text: &str) -> Result<()> {
        let normalised = to_lf(text);
        let seen = Seen::Text(normalised.clone());
        {
            // Recorded before the write, because the listener fires on another thread
            // and may observe the change before the clipboard handle is even closed.
            let mut guard = self.guard.lock().expect("clipboard mutex poisoned");
            if !guard.begin_remote_write(seen.clone(), Instant::now()) {
                debug!("duplicate remote clip within burst window, skipped");
                return Ok(());
            }
        }
        let crlf = to_crlf(&normalised);
        let result = with_clipboard_backoff(|| {
            clipboard_win::raw::empty().map_err(|e| anyhow!("EmptyClipboard failed: {e}"))?;
            formats::Unicode
                .write_clipboard(&crlf)
                .map_err(|e| anyhow!("SetClipboardData failed: {e}"))
        })
        .and_then(|inner| inner);
        if result.is_err() {
            let mut guard = self.guard.lock().expect("clipboard mutex poisoned");
            guard.clear_remote_write(&seen);
        }
        result
    }

    /// Puts a secret (such as a one-time verification code) on the local clipboard marked
    /// private so Windows Clipboard History (Win+V), Cloud Clipboard, and clipboard monitors
    /// do not archive it — matching NectarLink's private-clip posture.
    pub fn apply_private(&self, text: &str) -> Result<()> {
        self.write_private(text, false)
    }

    /// Explicitly writes a private secret in response to a user action (such as clicking the
    /// toast Copy button), bypassing duplicate-burst suppression so a recent auto-copy or
    /// failed attempt never turns the button into a no-op.
    pub fn apply_private_explicit(&self, text: &str) -> Result<()> {
        self.write_private(text, true)
    }

    fn write_private(&self, text: &str, force: bool) -> Result<()> {
        let normalised = to_lf(text);
        let seen = Seen::Text(normalised.clone());
        {
            let mut guard = self.guard.lock().expect("clipboard mutex poisoned");
            if force {
                guard.record_explicit_write(seen.clone(), Instant::now());
            } else if !guard.begin_remote_write(seen.clone(), Instant::now()) {
                debug!("duplicate remote private clip within burst window, skipped");
                return Ok(());
            }
        }
        let crlf = to_crlf(&normalised);
        let result = with_clipboard_backoff(|| write_private_clipboard_formats(&crlf))
            .and_then(|inner| inner);
        if result.is_err() {
            let mut guard = self.guard.lock().expect("clipboard mutex poisoned");
            guard.clear_remote_write(&seen);
        }
        result
    }

    /// Puts a remote PNG on the local clipboard, in both formats Windows apps expect.
    ///
    /// Blocking and slow enough to matter — a 10 MiB screenshot is a decode plus an
    /// encode — so callers hand this to `spawn_blocking` rather than run it on a worker.
    pub fn apply_image(&self, png: &[u8]) -> Result<()> {
        let digest = image_digest(png);
        let seen = Seen::Image(digest);
        {
            let mut guard = self.guard.lock().expect("clipboard mutex poisoned");
            if !guard.begin_remote_write(seen.clone(), Instant::now()) {
                debug!("duplicate remote image within burst window, skipped");
                return Ok(());
            }
            guard.record_image_digest(digest, Instant::now());
        }
        let dib = image::png_to_dib(png)?;
        let png_format =
            png_format().ok_or_else(|| anyhow!("could not register the PNG format"))?;
        {
            let mut guard = self.guard.lock().expect("clipboard mutex poisoned");
            guard.refresh_remote_write(seen.clone(), Instant::now());
        }

        // One open session for both formats. Two `set_clipboard` calls would each empty
        // the clipboard first, so the second would delete the first — and an app that
        // reads only `CF_DIB`, or only PNG, would find nothing.
        let result = with_clipboard_backoff(|| {
            clipboard_win::raw::empty().map_err(|e| anyhow!("EmptyClipboard failed: {e}"))?;
            // Use `set_without_clear` because `RawData::write_clipboard` calls `raw::set`,
            // which empties the clipboard on every call and would wipe the PNG format.
            // PNG first: it is the lossless original, and paste targets that
            // understand it should not have to fall back.
            clipboard_win::raw::set_without_clear(png_format, png)
                .map_err(|e| anyhow!("writing PNG to the clipboard failed: {e}"))?;
            clipboard_win::raw::set_without_clear(formats::CF_DIB, &dib)
                .map_err(|e| anyhow!("writing CF_DIB to the clipboard failed: {e}"))
        })
        .and_then(|inner| inner);
        let mut guard = self.guard.lock().expect("clipboard mutex poisoned");
        if result.is_err() {
            guard.clear_remote_write(&seen);
        } else {
            guard.refresh_remote_write(seen, Instant::now());
        }
        result
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        // Order matters: the posted close message is what lets the join return.
        drop(
            self.shutdown
                .get_mut()
                .expect("clipboard mutex poisoned")
                .take(),
        );
        if let Some(thread) = self.thread.take() {
            crate::shutdown::join_native(thread, "clipboard");
        }
        info!("clipboard listener down");
    }
}

/// Writes Unicode text and Windows privacy markers inside an already-open clipboard session.
///
/// Must use `raw::set_without_clear` for the marker formats: `formats::RawData::write_clipboard`
/// delegates to `raw::set`, which calls `EmptyClipboard()` on every invocation and would wipe
/// `CF_UNICODETEXT` and every earlier marker format.
fn write_private_clipboard_formats(crlf: &str) -> Result<()> {
    let zero = 0u32.to_le_bytes();
    clipboard_win::raw::empty().map_err(|e| anyhow!("EmptyClipboard failed: {e}"))?;
    formats::Unicode
        .write_clipboard(&crlf)
        .map_err(|e| anyhow!("writing private text to the clipboard failed: {e}"))?;
    for name in [
        "ExcludeClipboardContentFromMonitorProcessing",
        "CanIncludeInClipboardHistory",
        "CanUploadToCloudClipboard",
    ] {
        if let Some(id) = clipboard_win::raw::register_format(name).map(|f| f.get()) {
            let _ = clipboard_win::raw::set_without_clear(id, &zero);
        }
    }
    Ok(())
}

/// The registered `"PNG"` clipboard format, which is what browsers, Chromium apps and
/// modern screenshot tools put alongside their `CF_DIB`. Registering an existing name
/// returns the existing id, so this is a lookup after the first call.
fn png_format() -> Option<u32> {
    clipboard_win::raw::register_format("PNG").map(|id| id.get())
}

/// Reads whatever the clipboard now holds, or `None` if it is nothing we carry.
///
/// PNG is preferred because it needs no conversion and preserves alpha. Windows 11's
/// Snipping Tool commonly publishes DIB/DIBV5 rather than `CF_BITMAP`, so both HGLOBAL
/// DIB formats are tried before the legacy bitmap-handle fallback.
fn is_dword_zero(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == 0
}

/// Checks Windows' standard password-manager exclusion markers without opening the clipboard.
fn has_private_marker_format() -> bool {
    for name in [
        "ExcludeClipboardContentFromMonitorProcessing",
        "Clipboard Viewer Ignore",
    ] {
        if let Some(id) = clipboard_win::raw::register_format(name).map(|f| f.get()) {
            if clipboard_win::raw::is_format_avail(id) {
                return true;
            }
        }
    }
    false
}

/// Opens the Windows clipboard once with bounded sleep backoff so concurrent clipboard
/// managers (Ditto, PowerToys, Chromium) holding `OpenClipboard` for a few milliseconds
/// do not cause silent drops.
fn with_clipboard_backoff<R>(mut f: impl FnMut() -> R) -> Result<R> {
    let mut last_err = None;
    for &delay_ms in OPEN_RETRY_DELAYS_MS {
        if delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(delay_ms));
        }
        let mut out = None;
        match clipboard_win::with_clipboard_attempts(1, || {
            out = Some(f());
        }) {
            Ok(()) => {
                if let Some(value) = out {
                    return Ok(value);
                }
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(anyhow!(
        "OpenClipboard remained busy after {} attempts: {}",
        OPEN_RETRY_DELAYS_MS.len(),
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "unknown error".into())
    ))
}

fn read_clipboard(files_enabled: bool) -> Option<Clip> {
    if has_private_marker_format() {
        debug!("clipboard marked private by password manager, skipped");
        return None;
    }
    // Single OpenClipboard lock for private-history check, files, images, and Unicode text.
    // Opening twice raced with third-party clipboard managers (e.g. Ditto) and silently
    // dropped text copies when the second open hit ERROR_ACCESS_DENIED.
    match with_clipboard_backoff(|| {
        if let Some(id) =
            clipboard_win::raw::register_format("CanIncludeInClipboardHistory").map(|f| f.get())
        {
            let mut flag = Vec::new();
            if formats::RawData(id).read_clipboard(&mut flag).is_ok() && is_dword_zero(&flag) {
                debug!("clipboard marked excluded from history, skipped");
                return None;
            }
        }
        if files_enabled {
            let mut list: Vec<String> = Vec::new();
            if formats::FileList.read_clipboard(&mut list).is_ok() {
                let paths: Vec<PathBuf> = list.into_iter().take(32).map(PathBuf::from).collect();
                if !paths.is_empty() {
                    return Some(Clip::Files(paths));
                }
            }
        }
        if let Some(format) = png_format() {
            let mut png = Vec::new();
            if formats::RawData(format).read_clipboard(&mut png).is_ok() && !png.is_empty() {
                debug!(bytes = png.len(), "clipboard carried a PNG");
                return Some(Clip::Image(Arc::new(png)));
            }
        }
        for (format, name) in [(formats::CF_DIBV5, "DIBV5"), (formats::CF_DIB, "DIB")] {
            let mut dib = Vec::new();
            if formats::RawData(format).read_clipboard(&mut dib).is_ok() && !dib.is_empty() {
                debug!(bytes = dib.len(), format = name, "clipboard carried a DIB");
                match image::dib_to_png(&dib) {
                    Ok(png) => return Some(Clip::Image(Arc::new(png))),
                    Err(e) => {
                        warn!(error = %e, format = name, "could not transcode the clipboard DIB")
                    }
                }
            }
        }
        // Some older apps expose only CF_BITMAP. clipboard-win serialises that HBITMAP
        // as a complete BMP file (including the 14-byte BITMAPFILEHEADER).
        let mut bitmap = Vec::new();
        if formats::Bitmap.read_clipboard(&mut bitmap).is_ok() && !bitmap.is_empty() {
            debug!(bytes = bitmap.len(), "clipboard carried a CF_BITMAP");
            match image::to_png(&bitmap) {
                Ok(png) => return Some(Clip::Image(Arc::new(png.into_owned()))),
                Err(e) => warn!(error = %e, "could not transcode clipboard CF_BITMAP"),
            }
        }
        // No text either is the normal case for a copied file or a custom format.
        let mut raw = String::new();
        if formats::Unicode.read_clipboard(&mut raw).is_ok() {
            let text = to_lf(&raw);
            return (!text.is_empty()).then_some(Clip::Text(text));
        }
        None
    }) {
        Ok(clip) => clip,
        Err(e) => {
            warn!(error = %e, "clipboard busy across all retry attempts; update skipped");
            None
        }
    }
}

/// Blocks in `GetMessage` until shutdown. Returning drops the `Monitor`, which
/// removes the format listener and destroys the window.
fn pump(
    monitor: &mut Monitor,
    guard: &Mutex<EchoGuard>,
    files_enabled: &AtomicBool,
    tx: &broadcast::Sender<ClipEvent>,
) {
    loop {
        match monitor.recv() {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => {
                warn!(error = %e, "clipboard message loop failed");
                return;
            }
        }
        let Some(clip) = read_clipboard(files_enabled.load(Ordering::Acquire)) else {
            debug!("clipboard update carried nothing we sync");
            continue;
        };

        let seen = match &clip {
            Clip::Text(text) => {
                if text.len() > MAX_TEXT {
                    warn!(bytes = text.len(), "clip too large for one frame, skipped");
                    continue;
                }
                Seen::Text(text.clone())
            }
            Clip::Image(png) => {
                if png.len() > MAX_IMAGE {
                    warn!(bytes = png.len(), "image too large to sync, skipped");
                    continue;
                }
                Seen::Image(image_digest(png))
            }
            Clip::Files(paths) => Seen::Files(paths.clone()),
        };
        {
            let mut guard = guard.lock().expect("clipboard mutex poisoned");
            if !guard.should_emit_local(&seen, Instant::now()) {
                debug!("clipboard echo or burst duplicate dropped");
                continue;
            }
        }
        // No subscriber means no session is up, which is not an error: the clip is
        // simply not going anywhere.
        let _ = tx.send(ClipEvent {
            origin_peer_id: None,
            hops: 0,
            clip,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_endings_round_trip_without_growing() {
        assert_eq!(to_lf("a\r\nb"), "a\nb");
        assert_eq!(to_crlf("a\nb"), "a\r\nb");
        // The idempotence that keeps `last` comparable in both directions: text that
        // has been through a write and back must normalise to what we stored.
        assert_eq!(to_lf(&to_crlf("a\nb")), "a\nb");
        assert_eq!(
            to_crlf("a\r\nb"),
            "a\r\nb",
            "must not double up existing CRLF"
        );
    }

    #[test]
    fn text_and_an_image_are_never_mistaken_for_each_other() {
        // Both arms of `Seen` are compared with the same `==`, so a bridge that
        // stored the wrong arm would suppress a real clip. Length collision between
        // the two variants must not read as equal.
        let a = image_digest(b"abcd");
        let b = image_digest(b"abcde");
        assert_ne!(Seen::Text("abcd".into()), Seen::Image(a));
        assert_eq!(Seen::Image(a), Seen::Image(a));
        assert_ne!(Seen::Image(a), Seen::Image(b));
        assert_ne!(Seen::Nothing, Seen::Text(String::new()));
    }

    #[test]
    fn the_png_clipboard_format_is_stable_across_calls() {
        // Registration must be idempotent, or `apply_image` would write under one id
        // and `read_clipboard` would look under another — a silent no-paste.
        let first = png_format().expect("PNG format should register");
        assert_eq!(Some(first), png_format());
        // Registered formats live above 0xC000; a smaller value would mean we had
        // collided with a predefined format such as CF_DIB.
        assert!(first >= 0xC000, "unexpected id {first:#x}");
    }

    #[test]
    fn private_history_flag_detects_zero_dword() {
        assert!(is_dword_zero(&0u32.to_le_bytes()));
        assert!(!is_dword_zero(&1u32.to_le_bytes()));
        assert!(!is_dword_zero(&[0, 0]));
    }

    #[test]
    fn echo_guard_suppresses_remote_echo_and_burst_but_allows_recopy() {
        let mut guard = EchoGuard::default();
        let t0 = Instant::now();
        let hello = Seen::Text("hello".into());

        // Remote write suppresses the immediate WM_CLIPBOARDUPDATE echo once.
        assert!(guard.begin_remote_write(hello.clone(), t0));
        assert!(!guard.should_emit_local(&hello, t0 + Duration::from_millis(50)));
        // A deliberate local re-copy afterwards is emitted.
        assert!(guard.should_emit_local(&hello, t0 + Duration::from_millis(100)));
        // Duplicate OS notification burst within 1.5s is dropped.
        assert!(!guard.should_emit_local(&hello, t0 + Duration::from_millis(500)));
        // Deliberate re-copy after 1.5s is emitted again (never permanently locked out).
        assert!(guard.should_emit_local(&hello, t0 + Duration::from_millis(2000)));
    }

    #[test]
    fn echo_guard_explicit_write_and_clear_on_failure_never_block_retry() {
        let mut guard = EchoGuard::default();
        let t0 = Instant::now();
        let otp = Seen::Text("588792".into());

        // Failed remote write clears its guard so an immediate retry proceeds.
        assert!(guard.begin_remote_write(otp.clone(), t0));
        guard.clear_remote_write(&otp);
        assert!(guard.begin_remote_write(otp.clone(), t0 + Duration::from_millis(10)));

        // Explicit write records echo suppression without skipping within burst window.
        guard.record_explicit_write(otp.clone(), t0 + Duration::from_millis(50));
        assert!(!guard.should_emit_local(&otp, t0 + Duration::from_millis(100)));
    }

    #[test]
    fn echo_guard_suppresses_repeated_image_updates_and_cross_peer_loops() {
        let mut guard = EchoGuard::default();
        let t0 = Instant::now();
        let img = image_digest(b"png-bytes-1");
        let other = image_digest(b"png-bytes-2");
        let seen = Seen::Image(img);

        assert!(guard.begin_remote_write(seen.clone(), t0));
        // Multi-format PNG + CF_DIB writes and interleaved text copies must not clear
        // the per-image remote echo guard within the 30s window.
        assert!(!guard.should_emit_local(&seen, t0 + Duration::from_millis(50)));
        guard.record_explicit_write(
            Seen::Text("interleaved".into()),
            t0 + Duration::from_millis(100),
        );
        assert!(!guard.should_emit_local(&seen, t0 + Duration::from_secs(20)));
        // A genuinely different local image still broadcasts immediately.
        assert!(guard.should_emit_local(&Seen::Image(other), t0 + Duration::from_millis(250)));

        // Both locally emitted and recently received image digests are deduplicated for 300s.
        assert!(!guard.record_if_fresh_remote_image(other, t0 + Duration::from_secs(10)));
        assert!(guard.record_if_fresh_remote_image(img, t0 + Duration::from_secs(1)));
        assert!(!guard.record_if_fresh_remote_image(img, t0 + Duration::from_secs(15)));
        assert!(!guard.record_if_fresh_remote_image(img, t0 + Duration::from_secs(90)));
        assert!(guard.record_if_fresh_remote_image(img, t0 + Duration::from_secs(305)));
    }

    #[test]
    fn private_clipboard_write_preserves_unicode_text_alongside_privacy_markers() -> Result<()> {
        with_clipboard_backoff(|| write_private_clipboard_formats("746312"))
            .and_then(|inner| inner)?;
        let text = with_clipboard_backoff(|| {
            let mut out = String::new();
            formats::Unicode
                .read_clipboard(&mut out)
                .map_err(|e| anyhow!("reading back private clipboard text failed: {e}"))?;
            Ok(out)
        })
        .and_then(|inner| inner)?;
        assert_eq!(text, "746312");
        assert!(has_private_marker_format());
        Ok(())
    }
}
