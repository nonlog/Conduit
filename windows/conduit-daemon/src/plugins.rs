//! Out-of-process add-on boundary and negotiated Capability Matrix (`Phase 5`).
//!
//! Heavy or store-restricted features (screen mirror, virtual webcam/mic, SMS/telephony,
//! remote input, cloud storage browse) never enter `conduit-daemon.exe`. Instead, core
//! Conduit negotiates a bounded `CapabilityManifest` over Noise XX and launches optional
//! verified sidecar binaries on demand over local Named Pipes + `iroh` QUIC ALPN streams.
//! Zero background threads, zero timers, and zero idle memory when add-ons are inactive.

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::elevated;
use crate::wire::pb;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const PLUGINS_FILE: &str = "plugins.tsv";
pub const CAPABILITIES_FILE: &str = "capabilities.tsv";
pub const REMOTE_FILES_FILE: &str = "remote-files.tsv";
pub const PHONE_APPS_FILE: &str = "phone-apps.tsv";
pub const PHONE_STATE_FILE: &str = "phone-state.txt";
pub const MAX_PLUGINS: usize = 16;

#[derive(Clone, Copy, Debug)]
pub struct BuiltinAddon {
    pub id: &'static str,
    pub name: &'static str,
    pub alpn: &'static str,
    pub capability: &'static str,
    pub summary: &'static str,
}

pub const CATALOG: [BuiltinAddon; 5] = [
    BuiltinAddon {
        id: "screen-mirror",
        name: "Screen Mirror & Audio",
        alpn: "conduit/plugin/screen-mirror/1",
        capability: "plugin.screen-mirror",
        summary: "View and control your phone screen with audio on this PC",
    },
    BuiltinAddon {
        id: "virtual-webcam",
        name: "Phone as Webcam & Mic",
        alpn: "conduit/plugin/virtual-webcam/1",
        capability: "plugin.virtual-webcam",
        summary: "Use your phone's camera and microphone in desktop video calls",
    },
    BuiltinAddon {
        id: "telephony-sms",
        name: "SMS & Call Companion",
        alpn: "conduit/plugin/telephony-sms/1",
        capability: "plugin.telephony-sms",
        summary: "Read and reply to text messages and see incoming calls on PC",
    },
    BuiltinAddon {
        id: "remote-input",
        name: "Remote Input & Media",
        alpn: "conduit/plugin/remote-input/1",
        capability: "plugin.remote-input",
        summary: "Control your phone with your PC keyboard, trackpad, and media keys",
    },
    BuiltinAddon {
        id: "cloud-files",
        name: "Remote Storage Browse",
        alpn: "conduit/plugin/cloud-files/1",
        capability: "plugin.cloud-files",
        summary: "Browse your phone's folders on demand without copying everything",
    },
];

#[derive(Clone, Copy, Debug)]
pub struct CoreCapability {
    pub id: &'static str,
    pub category: &'static str,
    pub title: &'static str,
}

pub const CORE_CAPABILITIES: [CoreCapability; 11] = [
    CoreCapability {
        id: "clipboard.text",
        category: "Core",
        title: "Encrypted text clipboard",
    },
    CoreCapability {
        id: "clipboard.image",
        category: "Core",
        title: "Image & screenshot clipboard",
    },
    CoreCapability {
        id: "clipboard.files",
        category: "Core",
        title: "Explorer Ctrl+C file bridge",
    },
    CoreCapability {
        id: "files.resumable",
        category: "Core",
        title: "Resumable SHA-256 file & folder sync",
    },
    CoreCapability {
        id: "notifications.mirror",
        category: "Core",
        title: "Actionable notification & OTP mirror",
    },
    CoreCapability {
        id: "notifications.live_update",
        category: "Core",
        title: "Android 16 Live Update progress",
    },
    CoreCapability {
        id: "handoff.url_geo_video",
        category: "Core",
        title: "URL, geo: map & video timestamp handoff",
    },
    CoreCapability {
        id: "device.battery",
        category: "Core",
        title: "Event-driven phone battery & alerts",
    },
    CoreCapability {
        id: "device.ring",
        category: "Core",
        title: "Bi-directional Find My Device ring",
    },
    CoreCapability {
        id: "transport.iroh_quic",
        category: "Transport",
        title: "iroh QUIC NAT hole-punching + relay",
    },
    CoreCapability {
        id: "transport.usb_adb",
        category: "Transport",
        title: "Zero-radio USB ADB loopback tunnel",
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginRow {
    pub id: String,
    pub name: String,
    pub version: String,
    pub transport: String,
    pub alpn: String,
    pub installed: bool,
    pub enabled: bool,
    pub running: bool,
    pub peer_ready: bool,
    pub pipe_name: String,
    pub summary: String,
}

#[derive(Clone, Debug, Default)]
struct PeerState {
    elevated_mode: String,
    background_clipboard: bool,
    sensitive_notifications: bool,
    capabilities: BTreeSet<String>,
    ready_plugins: BTreeSet<String>,
}

struct Inner {
    enabled: BTreeSet<String>,
    children: HashMap<String, Child>,
    peer: PeerState,
}

pub struct PluginManager {
    inner: Mutex<Inner>,
    config_lock: Mutex<()>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn one_line(value: &str) -> String {
    value.replace(['\t', '\r', '\n'], " ").trim().to_owned()
}

pub fn validate_plugin_id(id: &str) -> Result<&'static BuiltinAddon> {
    let trimmed = id.trim();
    if trimmed.is_empty()
        || trimmed.len() > 48
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        bail!("Invalid add-on identifier {trimmed:?}");
    }
    CATALOG
        .iter()
        .find(|slot| slot.id == trimmed)
        .with_context(|| format!("Unknown Conduit add-on slot {trimmed:?}"))
}

pub fn pipe_name_for(id: &str) -> String {
    format!(r"\\.\pipe\Conduit.Plugin.{id}.v1")
}

pub fn plugins_root(dir: &Path) -> PathBuf {
    dir.join("plugins")
}

pub fn binary_path_for(dir: &Path, id: &str) -> PathBuf {
    plugins_root(dir)
        .join(id)
        .join(format!("conduit-plugin-{id}.exe"))
}

pub fn find_scrcpy() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("CONDUIT_SCRCPY") {
        let p = PathBuf::from(explicit.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for entry in std::env::split_paths(&path_env) {
            let candidate = entry.join("scrcpy.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let mut fallbacks = Vec::new();
    if let Ok(home) = std::env::var("USERPROFILE") {
        let h = PathBuf::from(home);
        fallbacks.push(h.join("scoop").join("shims").join("scrcpy.exe"));
        fallbacks.push(
            h.join("scoop")
                .join("apps")
                .join("scrcpy")
                .join("current")
                .join("scrcpy.exe"),
        );
    }
    fallbacks.push(PathBuf::from(r"D:\Programs\Scoop\shims\scrcpy.exe"));
    fallbacks.push(PathBuf::from(
        r"D:\Programs\Scoop\apps\scrcpy\current\scrcpy.exe",
    ));
    fallbacks.into_iter().find(|p| p.is_file())
}

fn resolve_adb_serial(dir: &Path) -> Result<String> {
    let msg = "Android platform-tools (adb.exe) not found; install adb first";
    let adb = crate::usb_adb::find_adb().context(msg)?;
    let out = Command::new(&adb)
        .args(["devices", "-l"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("running adb devices")?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let devices = crate::usb_adb::parse_devices_output(&stdout);
    if let Some(usb) = devices.iter().find(|d| d.is_usb && d.state == "device") {
        return Ok(usb.serial.clone());
    }
    if let Some(any) = devices.iter().find(|d| d.state == "device") {
        return Ok(any.serial.clone());
    }
    let cached = elevated::read_cached(dir).target_serial;
    if !cached.is_empty() && cached.contains(':') {
        let _ = Command::new(&adb)
            .args(["connect", &cached])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let retry = Command::new(&adb)
            .args(["devices", "-l"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .context("re-checking adb devices")?;
        let retry_out = String::from_utf8_lossy(&retry.stdout);
        let refreshed = crate::usb_adb::parse_devices_output(&retry_out);
        if let Some(dev) = refreshed.iter().find(|d| d.state == "device") {
            return Ok(dev.serial.clone());
        }
    }
    bail!("No active USB or Wi-Fi debugging device found. Connect via USB or Wi-Fi setup.")
}

fn verify_sidecar_binary(exe_path: &Path) -> Result<String> {
    if !exe_path.is_file() {
        bail!(
            "Add-on sidecar binary not installed at {}",
            exe_path.display()
        );
    }
    let sha_file = exe_path.with_extension("exe.sha256");
    if sha_file.is_file() {
        let expected_raw = std::fs::read_to_string(&sha_file)
            .with_context(|| format!("reading {}", sha_file.display()))?;
        let expected = expected_raw
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("Invalid SHA-256 manifest in {}", sha_file.display());
        }
        let mut file = std::fs::File::open(exe_path)?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 32 * 1024];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        let actual: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if actual != expected {
            bail!(
                "Refusing to launch {}: SHA-256 mismatch (expected {expected}, got {actual})",
                exe_path.display()
            );
        }
    }
    let ver_file = exe_path.with_extension("version");
    let version = std::fs::read_to_string(ver_file)
        .ok()
        .map(|s| one_line(&s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
    Ok(version)
}

pub fn local_capability_ids(dir: &Path) -> Vec<String> {
    let cfg = crate::config::Config::load(dir).unwrap_or_default();
    let elev = elevated::read_cached(dir);
    let mut caps: Vec<String> = CORE_CAPABILITIES.iter().map(|c| c.id.to_owned()).collect();
    if elev.background_clipboard || elev.is_elevated() {
        caps.push("elevated.background_clipboard".to_owned());
    }
    if elev.sensitive_notifications {
        caps.push("elevated.sensitive_notifications".to_owned());
    }
    for id in cfg.resolved_enabled_plugins() {
        if let Ok(slot) = validate_plugin_id(&id) {
            caps.push(slot.capability.to_owned());
        }
    }
    caps
}

impl PluginManager {
    pub fn new(dir: &Path, enabled_ids: &[String]) -> Self {
        let mut enabled = BTreeSet::new();
        for id in enabled_ids.iter().take(MAX_PLUGINS) {
            if let Ok(slot) = validate_plugin_id(id) {
                enabled.insert(slot.id.to_owned());
            }
        }
        let mgr = Self {
            inner: Mutex::new(Inner {
                enabled,
                children: HashMap::new(),
                peer: PeerState {
                    elevated_mode: "none".to_owned(),
                    ..Default::default()
                },
            }),
            config_lock: Mutex::new(()),
        };
        let _ = std::fs::create_dir_all(plugins_root(dir));
        let _ = mgr.publish_files(dir);
        mgr
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn reap_finished(inner: &mut Inner) {
        inner.children.retain(|_, child| match child.try_wait() {
            Ok(Some(_)) | Err(_) => false,
            Ok(None) => true,
        });
    }

    pub fn set_enabled_list(&self, dir: &Path, enabled_ids: &[String]) -> Result<()> {
        {
            let mut inner = self.lock();
            Self::reap_finished(&mut inner);
            let mut next = BTreeSet::new();
            for id in enabled_ids.iter().take(MAX_PLUGINS) {
                if let Ok(slot) = validate_plugin_id(id) {
                    next.insert(slot.id.to_owned());
                }
            }
            let to_stop: Vec<String> = inner
                .children
                .keys()
                .filter(|id| !next.contains(*id))
                .cloned()
                .collect();
            for id in to_stop {
                if let Some(mut child) = inner.children.remove(&id) {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
            inner.enabled = next;
        }
        self.publish_files(dir)
    }

    pub fn set_plugin_enabled(&self, dir: &Path, id: &str, enable: bool) -> Result<()> {
        let slot = validate_plugin_id(id)?;
        let _guard = self
            .config_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut cfg = crate::config::Config::load(dir)?;
        let mut list = cfg.resolved_enabled_plugins();
        list.retain(|item| item != slot.id);
        if enable {
            list.push(slot.id.to_owned());
        }
        cfg.enabled_plugins = Some(list.join(";"));
        cfg.save(dir)?;
        self.set_enabled_list(dir, &list)
    }

    pub fn start_plugin(&self, dir: &Path, id: &str) -> Result<()> {
        self.start_plugin_mode_payload(dir, id, "start", "")
    }

    pub fn start_plugin_mode(&self, dir: &Path, id: &str, mode: &str) -> Result<()> {
        self.start_plugin_mode_payload(dir, id, mode, "")
    }

    pub fn start_plugin_mode_payload(
        &self,
        dir: &Path,
        id: &str,
        mode: &str,
        payload: &str,
    ) -> Result<()> {
        let slot = validate_plugin_id(id)?;
        let _ = self.set_plugin_enabled(dir, slot.id, true);
        let exe = binary_path_for(dir, slot.id);
        if exe.is_file() && mode == "start" {
            let _version = verify_sidecar_binary(&exe)?;
            {
                let mut inner = self.lock();
                Self::reap_finished(&mut inner);
                if !inner.children.contains_key(slot.id) {
                    let pipe = pipe_name_for(slot.id);
                    let child = Command::new(&exe)
                        .args([
                            "--pipe",
                            &pipe,
                            "--alpn",
                            slot.alpn,
                            "--data-dir",
                            &dir.to_string_lossy(),
                        ])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .creation_flags(CREATE_NO_WINDOW)
                        .spawn()
                        .with_context(|| format!("spawning sidecar {}", exe.display()))?;
                    inner.children.insert(slot.id.to_owned(), child);
                }
            }
            return self.publish_files(dir);
        }

        if matches!(slot.id, "telephony-sms" | "cloud-files") {
            return self.publish_files(dir);
        }

        let scrcpy_err = "scrcpy.exe is required for screen/camera/input streaming";
        let scrcpy = find_scrcpy().context(scrcpy_err)?;
        let serial = resolve_adb_serial(dir)?;
        let mut cmd = Command::new(&scrcpy);
        cmd.arg("-s").arg(&serial);
        let mut child_key = slot.id.to_owned();
        match slot.id {
            "screen-mirror" => match mode {
                "mirror_screen_off" => {
                    cmd.args([
                        "--max-fps=60",
                        "--turn-screen-off",
                        "--stay-awake",
                        "--audio-dup",
                        "--window-title",
                        "Conduit · Phone Screen (Privacy)",
                    ]);
                }
                "audio_only" => {
                    cmd.args([
                        "--no-video",
                        "--audio-dup",
                        "--window-title",
                        "Conduit · Phone Audio",
                    ]);
                }
                "launch_app" => {
                    let mut lines = payload.lines();
                    let raw_pkg = lines.next().unwrap_or_default().trim();
                    if raw_pkg.is_empty()
                        || raw_pkg.len() > 160
                        || !raw_pkg
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
                    {
                        bail!("Invalid Android package name for app window");
                    }
                    let app_label = lines
                        .next()
                        .map(one_line)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| raw_pkg.to_owned());
                    let title = format!("Conduit · {app_label}");
                    child_key = format!("app:{raw_pkg}");
                    cmd.args([
                        "--new-display=1080x2340/420",
                        &format!("--start-app={raw_pkg}"),
                        "--max-fps=60",
                        "--audio-dup",
                        "--window-title",
                        &title,
                    ]);
                }
                _ => {
                    cmd.args([
                        "--max-fps=60",
                        "--audio-dup",
                        "--window-title",
                        "Conduit · Screen Mirror",
                    ]);
                }
            },
            "virtual-webcam" => {
                let facing = if mode == "camera_front" {
                    "front"
                } else {
                    "back"
                };
                let with_torch = mode == "camera_back_torch";
                let with_mic = mode != "camera_back_nomic";
                let title = if facing == "front" {
                    "Conduit · Front Camera (60fps)"
                } else if with_torch {
                    "Conduit · Back Camera (Torch)"
                } else {
                    "Conduit · Back Camera (60fps)"
                };
                cmd.args([
                    "--video-source=camera",
                    &format!("--camera-facing={facing}"),
                    "--camera-fps=60",
                ]);
                if with_torch {
                    cmd.arg("--camera-torch");
                }
                if with_mic {
                    cmd.arg("--audio-source=mic");
                } else {
                    cmd.arg("--no-audio");
                }
                cmd.args(["--window-title", title]);
            }
            "remote-input" => {
                cmd.args([
                    "--no-video",
                    "--no-audio",
                    "--keyboard=uhid",
                    "--mouse=uhid",
                    "--window-title",
                    "Conduit · Phone Keyboard & Trackpad",
                ]);
            }
            _ => {}
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        {
            let mut inner = self.lock();
            Self::reap_finished(&mut inner);
            if let Some(mut prev) = inner.children.remove(&child_key) {
                let _ = prev.kill();
                let _ = prev.wait();
            }
            let child = cmd
                .spawn()
                .with_context(|| format!("launching {}", scrcpy.display()))?;
            inner.children.insert(child_key, child);
        }
        self.publish_files(dir)
    }

    pub fn stop_plugin(&self, dir: &Path, id: &str) -> Result<()> {
        let slot = validate_plugin_id(id)?;
        {
            let mut inner = self.lock();
            if let Some(mut child) = inner.children.remove(slot.id) {
                let _ = child.kill();
                let _ = child.wait();
            }
            if slot.id == "screen-mirror" {
                let app_keys: Vec<String> = inner
                    .children
                    .keys()
                    .filter(|k| k.starts_with("app:"))
                    .cloned()
                    .collect();
                for k in app_keys {
                    if let Some(mut child) = inner.children.remove(&k) {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                }
            }
            Self::reap_finished(&mut inner);
        }
        self.publish_files(dir)
    }

    pub fn stop_all(&self) {
        let mut inner = self.lock();
        for (_, mut child) in inner.children.drain() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn rows(&self, dir: &Path) -> Vec<PluginRow> {
        let mut inner = self.lock();
        Self::reap_finished(&mut inner);
        let has_scrcpy = find_scrcpy().is_some();
        CATALOG
            .iter()
            .map(|slot| {
                let exe = binary_path_for(dir, slot.id);
                let sidecar_present = exe.is_file();
                let builtin_ready =
                    matches!(slot.id, "telephony-sms" | "cloud-files") || has_scrcpy;
                let installed = sidecar_present || builtin_ready;
                let version = if sidecar_present {
                    verify_sidecar_binary(&exe)
                        .unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_owned())
                } else {
                    env!("CARGO_PKG_VERSION").to_owned()
                };
                PluginRow {
                    id: slot.id.to_owned(),
                    name: slot.name.to_owned(),
                    version,
                    transport: "named-pipe+iroh".to_owned(),
                    alpn: slot.alpn.to_owned(),
                    installed,
                    enabled: inner.enabled.contains(slot.id),
                    running: inner.children.contains_key(slot.id)
                        || (slot.id == "screen-mirror"
                            && inner.children.keys().any(|k| k.starts_with("app:"))),
                    peer_ready: inner.peer.ready_plugins.contains(slot.id),
                    pipe_name: pipe_name_for(slot.id),
                    summary: slot.summary.to_owned(),
                }
            })
            .collect()
    }

    pub fn build_manifest(&self, dir: &Path) -> pb::CapabilityManifest {
        let rows = self.rows(dir);
        let elev = elevated::read_cached(dir);
        let mut capabilities: Vec<String> =
            CORE_CAPABILITIES.iter().map(|c| c.id.to_owned()).collect();
        if elev.background_clipboard || elev.is_elevated() {
            capabilities.push("elevated.background_clipboard".to_owned());
        }
        if elev.sensitive_notifications {
            capabilities.push("elevated.sensitive_notifications".to_owned());
        }
        for row in &rows {
            if row.enabled {
                if let Ok(slot) = validate_plugin_id(&row.id) {
                    capabilities.push(slot.capability.to_owned());
                }
            }
        }
        let plugins = rows
            .into_iter()
            .map(|row| pb::PluginDescriptor {
                id: row.id,
                name: row.name,
                version: row.version,
                transport: row.transport,
                alpn: row.alpn,
                installed: row.installed,
                enabled: row.enabled,
                running: row.running,
                summary: row.summary,
            })
            .collect();
        pb::CapabilityManifest {
            platform: "windows".to_owned(),
            elevated_mode: elev.mode,
            background_clipboard: elev.background_clipboard,
            sensitive_notifications: elev.sensitive_notifications,
            capabilities,
            plugins,
            timestamp_ms: now_ms(),
        }
    }

    pub fn record_peer_manifest(&self, dir: &Path, manifest: &pb::CapabilityManifest) {
        elevated::record_peer_elevated(
            dir,
            &manifest.elevated_mode,
            manifest.background_clipboard,
            manifest.sensitive_notifications,
        );
        {
            let mut inner = self.lock();
            inner.peer.elevated_mode = manifest.elevated_mode.trim().to_owned();
            inner.peer.background_clipboard = manifest.background_clipboard;
            inner.peer.sensitive_notifications = manifest.sensitive_notifications;
            inner.peer.capabilities = manifest
                .capabilities
                .iter()
                .take(64)
                .map(|s| one_line(s))
                .filter(|s| !s.is_empty())
                .collect();
            inner.peer.ready_plugins = manifest
                .plugins
                .iter()
                .take(MAX_PLUGINS)
                .filter(|p| p.installed && p.enabled)
                .map(|p| one_line(&p.id))
                .collect();
        }
        let _ = self.publish_files(dir);
    }

    pub fn handle_remote_control(&self, dir: &Path, ctrl: &pb::PluginControl) -> Result<()> {
        let slot = validate_plugin_id(&ctrl.plugin_id)?;
        let act = ctrl.action.trim();
        let body = String::from_utf8_lossy(&ctrl.payload);
        match act {
            "list_reply" if slot.id == "cloud-files" => {
                std::fs::create_dir_all(dir)?;
                let capped: String = body.chars().take(48 * 1024).collect();
                let tmp = dir.join("remote-files.tsv.tmp");
                std::fs::write(&tmp, capped)?;
                std::fs::rename(&tmp, dir.join(REMOTE_FILES_FILE))?;
            }
            "open_explorer" if slot.id == "cloud-files" => {
                let configured = crate::config::Config::load(dir)
                    .ok()
                    .and_then(|cfg| cfg.receive_dir)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .filter(|p| p.is_dir());
                let folder = configured.unwrap_or_else(|| {
                    std::env::var_os("USERPROFILE")
                        .map(|home| PathBuf::from(home).join("Downloads"))
                        .unwrap_or_else(|| PathBuf::from("."))
                });
                let _ = Command::new("explorer.exe")
                    .arg(folder)
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn();
            }
            "apps_reply" if slot.id == "screen-mirror" => {
                std::fs::create_dir_all(dir)?;
                let capped: String = body.chars().take(48 * 1024).collect();
                let tmp = dir.join("phone-apps.tsv.tmp");
                std::fs::write(&tmp, capped)?;
                std::fs::rename(&tmp, dir.join(PHONE_APPS_FILE))?;
            }
            "state_reply" if matches!(slot.id, "remote-input" | "telephony-sms") => {
                std::fs::create_dir_all(dir)?;
                let capped: String = body.chars().take(16 * 1024).collect();
                let tmp = dir.join("phone-state.txt.tmp");
                std::fs::write(&tmp, capped)?;
                std::fs::rename(&tmp, dir.join(PHONE_STATE_FILE))?;
            }
            "pc_mouse_move" | "pc_mouse_click" | "pc_mouse_down" | "pc_mouse_up"
            | "pc_mouse_scroll" | "pc_type_text" | "pc_key" | "pc_lock"
                if slot.id == "remote-input" =>
            {
                crate::remote_input::execute(act, &body)?;
            }
            "start" | "mirror_screen_off" | "audio_only" | "camera_front" | "camera_back"
            | "camera_back_torch" | "camera_back_nomic" => {
                self.start_plugin_mode_payload(dir, slot.id, act, &body)?;
            }
            "launch_app" if slot.id == "screen-mirror" => {
                self.start_plugin_mode_payload(dir, slot.id, "launch_app", &body)?;
            }
            "enable" => {
                self.set_plugin_enabled(dir, slot.id, true)?;
            }
            "stop" => {
                self.stop_plugin(dir, slot.id)?;
            }
            "status" => {
                self.publish_files(dir)?;
            }
            other => bail!("unsupported add-on control action {other:?}"),
        }
        Ok(())
    }

    pub fn publish_files(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        let rows = self.rows(dir);
        let elev = elevated::read_cached(dir);
        let peer_snapshot = {
            let inner = self.lock();
            inner.peer.clone()
        };

        let mut plugins_body = String::new();
        for r in &rows {
            plugins_body.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                one_line(&r.id),
                one_line(&r.name),
                one_line(&r.version),
                one_line(&r.transport),
                one_line(&r.alpn),
                if r.installed { "1" } else { "0" },
                if r.enabled { "1" } else { "0" },
                if r.running { "1" } else { "0" },
                if r.peer_ready { "1" } else { "0" },
                one_line(&r.pipe_name),
                one_line(&r.summary),
            ));
        }
        static PUB_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let seq = PUB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p_tmp = dir.join(format!("plugins.{}.{}.tmp", std::process::id(), seq));
        std::fs::write(&p_tmp, plugins_body)?;
        if let Err(err) = std::fs::rename(&p_tmp, dir.join(PLUGINS_FILE)) {
            let _ = std::fs::remove_file(&p_tmp);
            return Err(err.into());
        }

        let mut caps_body = String::new();
        for cap in &CORE_CAPABILITIES {
            let peer_ready = peer_snapshot.capabilities.is_empty()
                || peer_snapshot.capabilities.contains(cap.id);
            caps_body.push_str(&format!(
                "{}\t{}\t1\t{}\t{}\n",
                cap.id,
                cap.category,
                if peer_ready { "1" } else { "0" },
                cap.title,
            ));
        }
        let bg_clip_ready = elev.background_clipboard
            || peer_snapshot.background_clipboard
            || peer_snapshot
                .capabilities
                .contains("elevated.background_clipboard");
        caps_body.push_str(&format!(
            "elevated.background_clipboard\tElevated\t1\t{}\tBackground clipboard sync (ADB / Shizuku / LSPosed)\n",
            if bg_clip_ready { "1" } else { "0" }
        ));
        let otp_ready = elev.sensitive_notifications
            || peer_snapshot.sensitive_notifications
            || peer_snapshot
                .capabilities
                .contains("elevated.sensitive_notifications");
        caps_body.push_str(&format!(
            "elevated.sensitive_notifications\tElevated\t1\t{}\tAndroid 15+ sensitive OTP notification unlock\n",
            if otp_ready { "1" } else { "0" }
        ));
        for row in &rows {
            if let Ok(slot) = validate_plugin_id(&row.id) {
                let peer_ready =
                    row.peer_ready || peer_snapshot.capabilities.contains(slot.capability);
                caps_body.push_str(&format!(
                    "{}\tAdd-on\t{}\t{}\t{}\n",
                    slot.capability,
                    if row.enabled { "1" } else { "0" },
                    if peer_ready { "1" } else { "0" },
                    row.name,
                ));
            }
        }
        let c_tmp = dir.join(format!("capabilities.{}.{}.tmp", std::process::id(), seq));
        std::fs::write(&c_tmp, caps_body)?;
        if let Err(err) = std::fs::rename(&c_tmp, dir.join(CAPABILITIES_FILE)) {
            let _ = std::fs::remove_file(&c_tmp);
            return Err(err.into());
        }
        Ok(())
    }
}

impl Drop for PluginManager {
    fn drop(&mut self) {
        self.stop_all();
    }
}

pub fn offline_list(dir: &Path) -> Vec<PluginRow> {
    let cfg = crate::config::Config::load(dir).unwrap_or_default();
    let mgr = PluginManager::new(dir, &cfg.resolved_enabled_plugins());
    mgr.rows(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_plugin_ids_strictly() {
        assert_eq!(
            validate_plugin_id("screen-mirror").unwrap().id,
            "screen-mirror"
        );
        assert_eq!(
            validate_plugin_id("virtual-webcam").unwrap().alpn,
            "conduit/plugin/virtual-webcam/1"
        );
        assert!(validate_plugin_id("../evil").is_err());
        assert!(validate_plugin_id("unknown-slot").is_err());
        assert!(validate_plugin_id("").is_err());
    }

    #[test]
    fn publishes_plugins_and_capabilities_tables_and_records_peer_manifest() {
        let dir = std::env::temp_dir().join(format!(
            "conduit-plugins-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let mgr = PluginManager::new(&dir, &["screen-mirror".to_owned()]);
        let plugins_text = std::fs::read_to_string(dir.join(PLUGINS_FILE)).unwrap();
        assert!(plugins_text.contains("screen-mirror\tScreen Mirror & Audio\t"));
        assert!(plugins_text.contains(r"\\.\pipe\Conduit.Plugin.screen-mirror.v1"));

        let peer_manifest = pb::CapabilityManifest {
            platform: "android".into(),
            elevated_mode: "shizuku".into(),
            background_clipboard: true,
            sensitive_notifications: true,
            capabilities: vec![
                "clipboard.text".into(),
                "elevated.sensitive_notifications".into(),
                "plugin.screen-mirror".into(),
            ],
            plugins: vec![pb::PluginDescriptor {
                id: "screen-mirror".into(),
                installed: true,
                enabled: true,
                ..Default::default()
            }],
            timestamp_ms: 12345,
        };
        mgr.record_peer_manifest(&dir, &peer_manifest);

        let caps_text = std::fs::read_to_string(dir.join(CAPABILITIES_FILE)).unwrap();
        assert!(caps_text.contains("elevated.sensitive_notifications\tElevated\t1\t1\t"));
        assert!(caps_text.contains("plugin.screen-mirror\tAdd-on\t1\t1\t"));
        assert_eq!(elevated::read_cached(&dir).mode, "shizuku");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
