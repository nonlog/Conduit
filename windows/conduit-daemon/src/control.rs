//! Local Windows control plane for commands that belong to the already-running daemon.
//!
//! A second `conduit-daemon.exe send <path>` process must not open another peer listener or
//! another relay park. It sends one bounded request over a local named pipe and exits; the resident
//! daemon keeps ownership of the one Noise session. This is also the IPC seam a future Explorer or
//! Fluent UI can reuse without becoming a transport owner.

use anyhow::{bail, Context, Result};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use tokio::sync::{broadcast, mpsc, oneshot};
use tracing::{info, warn};

use crate::{file, pairing};

const PIPE: &str = r"\\.\pipe\Conduit.Send.v1";
const MAX_REQUEST: usize = 32 * 1024;
const CLIENT_RETRIES: usize = 20;
const CLIENT_RETRY: Duration = Duration::from_millis(50);
const REMOTE_RESULT_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const LOCAL_RESULT_TIMEOUT: Duration = Duration::from_secs(5);
/// Begins with NUL, which a valid Win32 path cannot contain, so old path-only clients remain valid.
const RELOAD_COMMAND: &str = "\0reload\0";
const PAIR_START_COMMAND: &str = "\0pair-start\0";
const PAIR_CANCEL_COMMAND: &str = "\0pair-cancel\0";
const PAIR_FORGET_COMMAND: &str = "\0pair-forget\0";
const PAIR_REKEY_COMMAND: &str = "\0pair-rekey\0";
const LINK_PAUSE_COMMAND: &str = "\0link-disconnect\0";
const LINK_RESUME_COMMAND: &str = "\0link-connect\0";
const PEER_CONNECT_COMMAND: &str = "\0peer-connect\0";
const PEER_DISCONNECT_COMMAND: &str = "\0peer-disconnect\0";
const PEER_SELECT_COMMAND: &str = "\0peer-select\0";
const PEER_FORGET_COMMAND: &str = "\0peer-forget\0";
const PEER_RENAME_COMMAND: &str = "\0peer-rename\0";
const PEER_NOTIFICATIONS_COMMAND: &str = "\0peer-notifications\0";
const CLIPBOARD_CLEAR_COMMAND: &str = "\0clipboard-clear\0";
const CLIPBOARD_REMOVE_COMMAND: &str = "\0clipboard-remove\0";
const SEND_TO_COMMAND: &str = "\0send-to\0";
const SHARE_URL_COMMAND: &str = "\0share-url\0";
const SEND_NO_QUEUE_COMMAND: &str = "\0send-no-queue\0";
const TRANSFER_CANCEL_COMMAND: &str = "\0transfer-cancel\0";
const TRANSFER_PAUSE_COMMAND: &str = "\0transfer-pause\0";
const TRANSFER_RESUME_COMMAND: &str = "\0transfer-resume\0";
const TRANSFERS_CLEAR_COMMAND: &str = "\0transfers-clear\0";
const QUEUE_CLEAR_COMMAND: &str = "\0queue-clear\0";
const QUEUE_REMOVE_COMMAND: &str = "\0queue-remove\0";
const LOCALSEND_SEND_COMMAND: &str = "\0localsend-send\0";
const NOTIFICATIONS_CLEAR_COMMAND: &str = "\0notifications-clear\0";
const NOTIFICATIONS_PRUNE_COMMAND: &str = "\0notifications-prune\0";
const NOTIFICATIONS_UNDO_COMMAND: &str = "\0notifications-undo\0";
const NOTIF_DISMISS_COMMAND: &str = "\0notif-dismiss\0";
const NOTIF_MUTE_APP_COMMAND: &str = "\0notif-mute-app\0";
const TASK_NOTIFY_COMMAND: &str = "\0task-notify\0";
const UPDATE_HINT_COMMAND: &str = "\0update-hint\0";
const DEVICE_RING_COMMAND: &str = "\0device-ring\0";
const PLUGIN_ACTION_COMMAND: &str = "\0plugin-action\0";
const STATUS_COMMAND: &str = "\0status\0";
const INSTALL_APK_COMMAND: &str = "\0install-apk\0";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransferProgress {
    pub transferred: u64,
    pub total: u64,
}

pub struct SendRequest {
    pub id: Vec<u8>,
    /// Paired peer id used by the process-wide route table.
    pub peer_id: String,
    /// Ephemeral authenticated-session owner used by transfer state.
    pub owner: String,
    pub path: PathBuf,
    pub relative_path: Option<String>,
    pub resume_token: Vec<u8>,
    pub start_offset: u64,
    pub completion: Option<oneshot::Sender<std::result::Result<(), String>>>,
    pub progress: tokio::sync::watch::Sender<TransferProgress>,
}

impl SendRequest {
    pub fn finish(&mut self, result: std::result::Result<(), String>) {
        if let Some(completion) = self.completion.take() {
            let _ = completion.send(result);
        }
    }
}

pub struct ReloadRequest {
    pub completion: oneshot::Sender<std::result::Result<(), String>>,
}

/// Trust, link and per-peer commands, all of which only the main event loop may execute: they
/// rewrite `paired-peers.tsv` or change which sessions exist.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PairAction {
    Start,
    Cancel,
    /// Rotates this computer's local Noise identity online without disturbing remote peers.
    Rekey,
    /// `None` forgets every paired device; `Some(id)` forgets exactly one.
    Forget(Option<String>),
    Disconnect,
    Connect,
    PeerConnect(String),
    PeerDisconnect(String),
    PeerSelect(String),
    PeerForget(String),
    PeerRename(String, String),
    PeerNotifications(String, bool),
}

pub struct PairRequest {
    pub action: PairAction,
    pub completion: oneshot::Sender<std::result::Result<(), String>>,
}

/// A validated release update hint broadcast to connected peers.
#[derive(Clone, Debug)]
pub struct UpdateHintRequest {
    pub version: String,
    pub release_url: String,
    pub sha256: String,
    pub notes: String,
}

#[derive(Clone, Debug)]
pub struct DeviceRingRequest {
    pub to: Option<String>,
    pub stop: bool,
    pub duration_secs: u32,
    pub reason: String,
}

#[derive(Clone, Debug)]
pub struct PluginControlSignal {
    pub target_peer_id: Option<String>,
    pub plugin_id: String,
    pub action: String,
    pub iroh_alpn: String,
    pub payload: Vec<u8>,
}

/// Inbound PluginControl frame emitted by a connected peer session.
#[derive(Clone, Debug)]
pub struct PluginControlReply {
    pub peer_id: String,
    pub plugin_id: String,
    pub action: String,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedPeerInfo {
    pub id: String,
    pub name: String,
}

/// A user-shared web page for one peer (or the selected peer when `to` is unset).
#[derive(Clone, Debug)]
pub struct SharedUrlRequest {
    pub to: Option<String>,
    pub url: String,
    pub title: String,
}

/// A PC -> phone task or coding-agent alert pushed over the live Noise session.
#[derive(Clone, Debug)]
pub struct TaskNotifyRequest {
    pub to: Option<String>,
    pub source: String,
    pub title: String,
    pub body: String,
    pub tag: String,
    pub url: String,
    pub urgent: bool,
}

/// Desktop -> phone notification management commands.
#[derive(Clone, Debug)]
pub enum NotifControlRequest {
    Dismiss { key: String },
    MuteApp { package: String, muted: bool },
}

/// Serves local requests forever. The pipe remains backward compatible with the original
/// path-only sender: only a NUL-prefixed payload is interpreted as a daemon command.
#[allow(clippy::too_many_arguments)]
pub async fn serve(
    send_tx: mpsc::Sender<SendRequest>,
    reload_tx: mpsc::Sender<ReloadRequest>,
    pair_tx: mpsc::Sender<PairRequest>,
    share_tx: broadcast::Sender<SharedUrlRequest>,
    update_hint_tx: broadcast::Sender<UpdateHintRequest>,
    device_ring_tx: broadcast::Sender<DeviceRingRequest>,
    task_notify_tx: broadcast::Sender<TaskNotifyRequest>,
    notif_control_tx: broadcast::Sender<NotifControlRequest>,
    manifest_refresh_tx: broadcast::Sender<()>,
    plugin_control_tx: broadcast::Sender<PluginControlSignal>,
    plugin_reply_tx: broadcast::Sender<PluginControlReply>,
    plugin_manager: std::sync::Arc<crate::plugins::PluginManager>,
    toasts: Option<std::sync::Arc<crate::toast::Notifier>>,
    transfers: std::sync::Arc<crate::transfer::Transfers>,
    offline_queue: std::sync::Arc<crate::offline_queue::OfflineQueue>,
    history: std::sync::Arc<crate::notification_history::History>,
    clipboard_history: crate::clipboard_history::ClipboardHistory,
    fingerprint: std::sync::Arc<std::sync::RwLock<String>>,
    dir: PathBuf,
) -> Result<()> {
    let clients = std::sync::Arc::new(tokio::sync::Semaphore::new(64));
    loop {
        let permit = clients
            .clone()
            .acquire_owned()
            .await
            .context("local client gate stopped")?;
        let pipe = create_pipe_server(PIPE).context("creating the Conduit local control pipe")?;
        pipe.connect()
            .await
            .context("accepting a Conduit control client")?;
        let send_tx = send_tx.clone();
        let reload_tx = reload_tx.clone();
        let pair_tx = pair_tx.clone();
        let share_tx = share_tx.clone();
        let update_hint_tx = update_hint_tx.clone();
        let device_ring_tx = device_ring_tx.clone();
        let task_notify_tx = task_notify_tx.clone();
        let notif_control_tx = notif_control_tx.clone();
        let manifest_refresh_tx = manifest_refresh_tx.clone();
        let plugin_control_tx = plugin_control_tx.clone();
        let plugin_reply_tx = plugin_reply_tx.clone();
        let plugin_manager = plugin_manager.clone();
        let toasts = toasts.clone();
        let transfers = transfers.clone();
        let offline_queue = offline_queue.clone();
        let history = history.clone();
        let clipboard_history = clipboard_history.clone();
        let fingerprint = fingerprint.clone();
        let dir = dir.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = handle(
                pipe,
                send_tx,
                reload_tx,
                pair_tx,
                share_tx,
                update_hint_tx,
                device_ring_tx,
                task_notify_tx,
                notif_control_tx,
                manifest_refresh_tx,
                plugin_control_tx,
                plugin_reply_tx,
                plugin_manager,
                toasts,
                transfers,
                offline_queue,
                history,
                clipboard_history,
                fingerprint,
                dir,
            )
            .await
            {
                warn!(error = %e, "local control request failed");
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle(
    mut pipe: NamedPipeServer,
    send_tx: mpsc::Sender<SendRequest>,
    reload_tx: mpsc::Sender<ReloadRequest>,
    pair_tx: mpsc::Sender<PairRequest>,
    share_tx: broadcast::Sender<SharedUrlRequest>,
    update_hint_tx: broadcast::Sender<UpdateHintRequest>,
    device_ring_tx: broadcast::Sender<DeviceRingRequest>,
    task_notify_tx: broadcast::Sender<TaskNotifyRequest>,
    notif_control_tx: broadcast::Sender<NotifControlRequest>,
    manifest_refresh_tx: broadcast::Sender<()>,
    plugin_control_tx: broadcast::Sender<PluginControlSignal>,
    plugin_reply_tx: broadcast::Sender<PluginControlReply>,
    plugin_manager: std::sync::Arc<crate::plugins::PluginManager>,
    toasts: Option<std::sync::Arc<crate::toast::Notifier>>,
    transfers: std::sync::Arc<crate::transfer::Transfers>,
    offline_queue: std::sync::Arc<crate::offline_queue::OfflineQueue>,
    history: std::sync::Arc<crate::notification_history::History>,
    clipboard_history: crate::clipboard_history::ClipboardHistory,
    fingerprint: std::sync::Arc<std::sync::RwLock<String>>,
    dir: PathBuf,
) -> Result<()> {
    let request = tokio::time::timeout(LOCAL_RESULT_TIMEOUT, read_request(&mut pipe))
        .await
        .context("local client did not complete its bounded request")??;
    if request == NOTIFICATIONS_CLEAR_COMMAND
        || request == NOTIFICATIONS_PRUNE_COMMAND
        || request == NOTIFICATIONS_UNDO_COMMAND
    {
        let result = if request == NOTIFICATIONS_CLEAR_COMMAND {
            history.clear()
        } else if request == NOTIFICATIONS_UNDO_COMMAND {
            history.undo().map(|_| ())
        } else {
            history.prune().map(|_| ())
        };
        let response = match result {
            Ok(()) => "OK\n".to_owned(),
            Err(error) => format!("ERR {error:#}\n"),
        };
        tokio::time::timeout(LOCAL_RESULT_TIMEOUT, pipe.write_all(response.as_bytes())).await??;
        let _ = pipe.shutdown().await;
        return Ok(());
    }
    if request == CLIPBOARD_CLEAR_COMMAND {
        reply(&mut pipe, clipboard_history.clear()).await;
        return Ok(());
    }
    if let Some(id) = request.strip_prefix(CLIPBOARD_REMOVE_COMMAND) {
        let outcome = clipboard_history.remove(id.trim()).map(|_| ());
        reply(&mut pipe, outcome).await;
        return Ok(());
    }
    if let Some(key) = request.strip_prefix(NOTIF_DISMISS_COMMAND) {
        let key = key.trim();
        let outcome: Result<()> = if key.is_empty() {
            Err(anyhow::anyhow!("notification key is missing"))
        } else {
            let _ = history.remove_key(key)?;
            if let Some(ref toasts) = toasts {
                toasts.post(crate::toast::Cmd::Hide {
                    key: key.to_owned(),
                });
            }
            // Best-effort sync to phone if currently connected; local dismiss still succeeds offline.
            let _ = notif_control_tx.send(NotifControlRequest::Dismiss {
                key: key.to_owned(),
            });
            Ok(())
        };
        reply(&mut pipe, outcome).await;
        return Ok(());
    }
    if let Some(rest) = request.strip_prefix(NOTIF_MUTE_APP_COMMAND) {
        let outcome: Result<()> = (|| {
            let mut fields = rest.splitn(2, '\t');
            let muted = fields.next().unwrap_or("1") != "0";
            let package = fields.next().unwrap_or_default().trim();
            if package.is_empty()
                || package.len() > 256
                || !package
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
            {
                bail!("invalid Android package name");
            }
            notif_control_tx
                .send(NotifControlRequest::MuteApp {
                    package: package.to_owned(),
                    muted,
                })
                .map_err(|_| anyhow::anyhow!("no live phone session is available"))?;
            Ok(())
        })();
        reply(&mut pipe, outcome).await;
        return Ok(());
    }
    if request == STATUS_COMMAND {
        let payload = collect_status_json(&dir, true);
        reply_data(&mut pipe, &payload).await;
        return Ok(());
    }
    if let Some(rest) = request.strip_prefix(INSTALL_APK_COMMAND) {
        let outcome =
            handle_install_apk_command(&dir, rest, &plugin_control_tx, &plugin_reply_tx).await;
        match outcome {
            Ok(val) => reply_data(&mut pipe, &val).await,
            Err(e) => reply(&mut pipe, Err(e)).await,
        }
        return Ok(());
    }
    if let Some(rest) = request.strip_prefix(TASK_NOTIFY_COMMAND) {
        let outcome: Result<()> = (|| {
            let mut fields = rest.splitn(7, '\t');
            let to = fields.next().unwrap_or_default().trim();
            let source = fields.next().unwrap_or_default().trim();
            let tag = fields.next().unwrap_or_default().trim();
            let url = fields.next().unwrap_or_default().trim();
            let urgent = fields.next().unwrap_or("0") == "1";
            let title = fields.next().unwrap_or_default().trim();
            let body = fields.next().unwrap_or_default().trim();
            if title.is_empty() && body.is_empty() {
                bail!("notification title or body is required");
            }
            if !url.is_empty() {
                let lower = url.to_ascii_lowercase();
                if (!lower.starts_with("http://") && !lower.starts_with("https://"))
                    || url.len() > 4096
                {
                    bail!("notification URL must be a bounded http or https URL");
                }
            }
            let resolved_to = if to == "*" {
                None
            } else if to.is_empty() {
                pairing::selected_peer(&dir).or_else(|| pairing::peer_id(&dir))
            } else {
                Some(resolve_peer_target(&dir, to)?)
            };
            task_notify_tx
                .send(TaskNotifyRequest {
                    to: resolved_to,
                    source: source.to_owned(),
                    title: title.to_owned(),
                    body: body.to_owned(),
                    tag: tag.to_owned(),
                    url: url.to_owned(),
                    urgent,
                })
                .map_err(|_| anyhow::anyhow!("no live Conduit phone session is available"))?;
            Ok(())
        })();
        reply(&mut pipe, outcome).await;
        return Ok(());
    }
    if request == TRANSFERS_CLEAR_COMMAND {
        transfers.clear_history();
        tokio::time::timeout(LOCAL_RESULT_TIMEOUT, pipe.write_all(b"OK\n")).await??;
        let _ = pipe.shutdown().await;
        return Ok(());
    }
    if let Some(id) = request.strip_prefix(TRANSFER_CANCEL_COMMAND) {
        let result = crate::transfer::parse_id(id).and_then(|id| transfers.cancel(&id));
        reply(&mut pipe, result).await;
        return Ok(());
    }
    if let Some(id) = request.strip_prefix(TRANSFER_PAUSE_COMMAND) {
        let result = crate::transfer::parse_id(id).and_then(|id| transfers.pause(&id));
        reply(&mut pipe, result).await;
        return Ok(());
    }
    if let Some(id) = request.strip_prefix(TRANSFER_RESUME_COMMAND) {
        let result = crate::transfer::parse_id(id).and_then(|id| transfers.resume(&id));
        reply(&mut pipe, result).await;
        return Ok(());
    }
    if request == QUEUE_CLEAR_COMMAND {
        let result = offline_queue.clear().map(|_| ());
        reply(&mut pipe, result).await;
        return Ok(());
    }
    if let Some(id) = request.strip_prefix(QUEUE_REMOVE_COMMAND) {
        let result = offline_queue.remove(id.trim()).map(|_| ());
        reply(&mut pipe, result).await;
        return Ok(());
    }
    if let Some(rest) = request.strip_prefix(LOCALSEND_SEND_COMMAND) {
        let outcome: Result<()> = async {
            let (target, path) = rest
                .split_once('\0')
                .context("localsend send needs <host:port> and <path>")?;
            let current_fp = fingerprint
                .read()
                .map(|guard| guard.clone())
                .unwrap_or_default();
            crate::localsend::send_file_to_peer(
                target.trim(),
                Path::new(path),
                &crate::advert::hostname(),
                &current_fp,
            )
            .await
        }
        .await;
        reply(&mut pipe, outcome).await;
        return Ok(());
    }
    if request == RELOAD_COMMAND {
        let outcome: Result<()> = async {
            let (completion, done) = oneshot::channel();
            reload_tx
                .try_send(ReloadRequest { completion })
                .map_err(|e| anyhow::anyhow!("settings reload queue is unavailable: {e}"))?;
            match tokio::time::timeout(LOCAL_RESULT_TIMEOUT, done).await {
                Ok(Ok(Ok(()))) => Ok(()),
                Ok(Ok(Err(message))) => bail!("could not apply settings: {message}"),
                Ok(Err(_)) => bail!("daemon dropped the settings reload request"),
                Err(_) => bail!("timed out applying settings"),
            }
        }
        .await;
        reply(&mut pipe, outcome).await;
        return Ok(());
    }
    if let Some(rest) = request.strip_prefix(UPDATE_HINT_COMMAND) {
        let outcome: Result<()> = (|| {
            let mut fields = rest.splitn(4, '\t');
            let version = fields.next().unwrap_or_default().trim();
            let release_url = fields.next().unwrap_or_default().trim();
            let sha256 = fields.next().unwrap_or_default().trim();
            let notes = fields.next().unwrap_or_default().trim();
            if crate::update::parse_semver(version).is_none() {
                bail!("invalid release version");
            }
            if !crate::update::is_valid_release_url(release_url) {
                bail!("untrusted release URL");
            }
            let _ = update_hint_tx.send(UpdateHintRequest {
                version: version.to_owned(),
                release_url: release_url.to_owned(),
                sha256: sha256.to_owned(),
                notes: notes.to_owned(),
            });
            Ok(())
        })();
        reply(&mut pipe, outcome).await;
        return Ok(());
    }
    if let Some(rest) = request.strip_prefix(DEVICE_RING_COMMAND) {
        let outcome: Result<()> = (|| {
            let mut fields = rest.splitn(4, '\t');
            let to = fields.next().unwrap_or_default().trim();
            let stop = matches!(fields.next().unwrap_or_default().trim(), "1" | "true");
            let duration_secs: u32 = fields
                .next()
                .unwrap_or_default()
                .trim()
                .parse()
                .unwrap_or(30);
            let reason = fields.next().unwrap_or_default().trim();
            let resolved_to = if to.is_empty() {
                None
            } else {
                Some(resolve_peer_target(&dir, to)?)
            };
            let _ = device_ring_tx.send(DeviceRingRequest {
                to: resolved_to,
                stop,
                duration_secs,
                reason: reason.to_owned(),
            });
            Ok(())
        })();
        reply(&mut pipe, outcome).await;
        return Ok(());
    }
    if let Some(rest) = request.strip_prefix(PLUGIN_ACTION_COMMAND) {
        let outcome: Result<()> = (|| {
            let mut fields = rest.splitn(4, '\t');
            let action = fields.next().unwrap_or_default().trim();
            let plugin_id = fields.next().unwrap_or_default().trim();
            let subaction = fields.next().unwrap_or_default().trim();
            let raw_payload = fields.next().unwrap_or_default().replace('\x1f', "\n");
            match action {
                "refresh" => {
                    plugin_manager.publish_files(&dir)?;
                    let _ = manifest_refresh_tx.send(());
                }
                "enable" => {
                    let slot = crate::plugins::validate_plugin_id(plugin_id)?;
                    plugin_manager.set_plugin_enabled(&dir, slot.id, true)?;
                    let _ = plugin_control_tx.send(PluginControlSignal {
                        target_peer_id: None,
                        plugin_id: slot.id.to_owned(),
                        action: "enable".to_owned(),
                        iroh_alpn: slot.alpn.to_owned(),
                        payload: Vec::new(),
                    });
                    if slot.id == "cloud-files" {
                        let _ = plugin_control_tx.send(PluginControlSignal {
                            target_peer_id: None,
                            plugin_id: slot.id.to_owned(),
                            action: "list".to_owned(),
                            iroh_alpn: slot.alpn.to_owned(),
                            payload: Vec::new(),
                        });
                    } else if matches!(slot.id, "remote-input" | "telephony-sms") {
                        let _ = plugin_control_tx.send(PluginControlSignal {
                            target_peer_id: None,
                            plugin_id: slot.id.to_owned(),
                            action: "query_state".to_owned(),
                            iroh_alpn: slot.alpn.to_owned(),
                            payload: Vec::new(),
                        });
                    }
                    let _ = manifest_refresh_tx.send(());
                }
                "disable" => {
                    let slot = crate::plugins::validate_plugin_id(plugin_id)?;
                    plugin_manager.set_plugin_enabled(&dir, slot.id, false)?;
                    let _ = plugin_control_tx.send(PluginControlSignal {
                        target_peer_id: None,
                        plugin_id: slot.id.to_owned(),
                        action: "stop".to_owned(),
                        iroh_alpn: slot.alpn.to_owned(),
                        payload: Vec::new(),
                    });
                    let _ = manifest_refresh_tx.send(());
                }
                "start" => {
                    let slot = crate::plugins::validate_plugin_id(plugin_id)?;
                    plugin_manager.start_plugin(&dir, slot.id)?;
                    let _ = plugin_control_tx.send(PluginControlSignal {
                        target_peer_id: None,
                        plugin_id: slot.id.to_owned(),
                        action: "start".to_owned(),
                        iroh_alpn: slot.alpn.to_owned(),
                        payload: Vec::new(),
                    });
                    let _ = manifest_refresh_tx.send(());
                }
                "stop" => {
                    let slot = crate::plugins::validate_plugin_id(plugin_id)?;
                    plugin_manager.stop_plugin(&dir, slot.id)?;
                    let _ = plugin_control_tx.send(PluginControlSignal {
                        target_peer_id: None,
                        plugin_id: slot.id.to_owned(),
                        action: "stop".to_owned(),
                        iroh_alpn: slot.alpn.to_owned(),
                        payload: Vec::new(),
                    });
                    let _ = manifest_refresh_tx.send(());
                }
                "invoke" => {
                    let slot = crate::plugins::validate_plugin_id(plugin_id)?;
                    if subaction.is_empty() || subaction.len() > 48 {
                        bail!("invalid add-on subaction");
                    }
                    plugin_manager.set_plugin_enabled(&dir, slot.id, true)?;
                    if matches!(
                        subaction,
                        "camera_front" | "camera_back" | "camera_back_torch" | "camera_back_nomic"
                    ) {
                        plugin_manager.start_plugin_mode_payload(
                            &dir,
                            slot.id,
                            subaction,
                            &raw_payload,
                        )?;
                    } else {
                        let bytes: Vec<u8> = raw_payload.bytes().take(14 * 1024).collect();
                        let _ = plugin_control_tx.send(PluginControlSignal {
                            target_peer_id: None,
                            plugin_id: slot.id.to_owned(),
                            action: subaction.to_owned(),
                            iroh_alpn: slot.alpn.to_owned(),
                            payload: bytes,
                        });
                    }
                    let _ = manifest_refresh_tx.send(());
                }
                other => bail!("unknown add-on action {other:?}"),
            }
            Ok(())
        })();
        reply(&mut pipe, outcome).await;
        return Ok(());
    }
    if let Some(rest) = request.strip_prefix(SHARE_URL_COMMAND) {
        let outcome: Result<()> = async {
            let mut fields = rest.splitn(3, '\t');
            let to = fields.next().unwrap_or_default();
            let url = fields.next().context("shared URL is missing")?;
            let title = fields.next().unwrap_or_default();
            crate::handoff::validate_url(url)?;
            let target = if to.is_empty() {
                None
            } else {
                Some(resolve_peer_target(&dir, to)?)
            };
            if share_tx
                .send(SharedUrlRequest {
                    to: target.clone(),
                    url: url.to_owned(),
                    title: title.to_owned(),
                })
                .is_err()
            {
                let selected = pairing::selected_peer(&dir);
                let phone = pairing::peer_id(&dir);
                let peer = target.as_deref().or(selected.as_deref()).or(phone.as_deref());
                offline_queue.enqueue_url(peer, url.to_owned(), title.to_owned())?;
                info!(url = %url, peer = peer.unwrap_or("*"), "queued shared URL until peer reconnects");
            }
            Ok(())
        }
        .await;
        reply(&mut pipe, outcome).await;
        return Ok(());
    }

    if let Some(action) = trust_action(&request) {
        let outcome = run_trust_action(pair_tx, action).await;
        reply(&mut pipe, outcome).await;
        return Ok(());
    }

    let (requested_peer, path, no_queue) =
        if let Some(rest) = request.strip_prefix(SEND_NO_QUEUE_COMMAND) {
            match rest.split_once('\0') {
                Some((to, path)) if !path.is_empty() => (
                    (!to.is_empty()).then(|| to.to_owned()),
                    path.to_owned(),
                    true,
                ),
                _ => {
                    reply(&mut pipe, Err(anyhow::anyhow!("send path is missing"))).await;
                    return Ok(());
                }
            }
        } else if let Some(rest) = request.strip_prefix(SEND_TO_COMMAND) {
            match rest.split_once('\0') {
                Some((to, path)) if !to.is_empty() && !path.is_empty() => {
                    (Some(to.to_owned()), path.to_owned(), false)
                }
                _ => {
                    reply(
                        &mut pipe,
                        Err(anyhow::anyhow!("send --to needs a device id and a path")),
                    )
                    .await;
                    return Ok(());
                }
            }
        } else if request.starts_with('\0') {
            reply(&mut pipe, Err(anyhow::anyhow!("unknown local command"))).await;
            return Ok(());
        } else {
            (None, request, false)
        };

    let resolved_requested_peer = match requested_peer.as_deref() {
        Some(raw) => match resolve_peer_target(&dir, raw) {
            Ok(id) => Some(id),
            Err(e) => {
                reply(&mut pipe, Err(e)).await;
                return Ok(());
            }
        },
        None => None,
    };
    let selected = pairing::selected_peer(&dir);
    let phone = pairing::peer_id(&dir);
    let outcome = send_path_or_queue(
        &mut pipe,
        Path::new(&path),
        resolved_requested_peer.as_deref(),
        selected.as_deref(),
        phone.as_deref(),
        no_queue,
        send_tx,
        transfers,
        offline_queue,
    )
    .await;
    match outcome {
        Ok((path, queued)) => {
            let _ = tokio::time::timeout(Duration::from_secs(2), pipe.write_all(b"OK\n")).await;
            if queued {
                info!(path = %path.display(), "queued offline transfer until peer reconnects");
            } else {
                info!(path = %path.display(), "peer confirmed file publication");
            }
        }
        Err(e) => {
            let reply = format!("ERR {e:#}\n");
            let _ = tokio::time::timeout(Duration::from_secs(2), pipe.write_all(reply.as_bytes()))
                .await;
        }
    }
    let _ = pipe.shutdown().await;
    Ok(())
}

/// Parses one trust/link/per-peer command body. Commands take an optional device id suffix.
fn trust_action(request: &str) -> Option<PairAction> {
    let id = |rest: &str| rest.trim().to_owned();
    match request {
        PAIR_START_COMMAND => Some(PairAction::Start),
        PAIR_CANCEL_COMMAND => Some(PairAction::Cancel),
        PAIR_REKEY_COMMAND => Some(PairAction::Rekey),
        LINK_PAUSE_COMMAND => Some(PairAction::Disconnect),
        LINK_RESUME_COMMAND => Some(PairAction::Connect),
        _ => {
            if let Some(rest) = request.strip_prefix(PAIR_FORGET_COMMAND) {
                let id = id(rest);
                return Some(PairAction::Forget((!id.is_empty()).then_some(id)));
            }
            if let Some(rest) = request.strip_prefix(PEER_CONNECT_COMMAND) {
                return Some(PairAction::PeerConnect(id(rest)));
            }
            if let Some(rest) = request.strip_prefix(PEER_DISCONNECT_COMMAND) {
                return Some(PairAction::PeerDisconnect(id(rest)));
            }
            if let Some(rest) = request.strip_prefix(PEER_SELECT_COMMAND) {
                return Some(PairAction::PeerSelect(id(rest)));
            }
            if let Some(rest) = request.strip_prefix(PEER_FORGET_COMMAND) {
                return Some(PairAction::PeerForget(id(rest)));
            }
            if let Some(rest) = request.strip_prefix(PEER_RENAME_COMMAND) {
                let (peer_id, name) = rest.split_once(char::from(9))?;
                let peer_id = peer_id.trim().to_owned();
                let name = name.trim().to_owned();
                return (!peer_id.is_empty() && !name.is_empty())
                    .then_some(PairAction::PeerRename(peer_id, name));
            }
            if let Some(rest) = request.strip_prefix(PEER_NOTIFICATIONS_COMMAND) {
                let (peer_id, flag) = rest.split_once(char::from(9))?;
                let peer_id = peer_id.trim().to_owned();
                let enabled = match flag.trim() {
                    "1" => true,
                    "0" => false,
                    _ => return None,
                };
                return (!peer_id.is_empty())
                    .then_some(PairAction::PeerNotifications(peer_id, enabled));
            }
            None
        }
    }
}

async fn run_trust_action(pair_tx: mpsc::Sender<PairRequest>, action: PairAction) -> Result<()> {
    let (completion, done) = oneshot::channel();
    pair_tx
        .try_send(PairRequest { action, completion })
        .map_err(|e| anyhow::anyhow!("pairing control queue is unavailable: {e}"))?;
    match tokio::time::timeout(LOCAL_RESULT_TIMEOUT, done).await {
        Ok(Ok(Ok(()))) => Ok(()),
        Ok(Ok(Err(message))) => bail!("{message}"),
        Ok(Err(_)) => bail!("daemon dropped the pairing request"),
        Err(_) => bail!("timed out updating pairing"),
    }
}

async fn reply(pipe: &mut NamedPipeServer, outcome: Result<()>) {
    let body = match outcome {
        Ok(()) => "OK\n".to_owned(),
        Err(e) => format!("ERR {e:#}\n"),
    };
    let _ = pipe.write_all(body.as_bytes()).await;
    let _ = pipe.shutdown().await;
}

#[allow(clippy::too_many_arguments)]
async fn send_path_or_queue(
    pipe: &mut NamedPipeServer,
    path: &Path,
    requested: Option<&str>,
    selected: Option<&str>,
    phone: Option<&str>,
    no_queue: bool,
    send_tx: mpsc::Sender<SendRequest>,
    transfers: std::sync::Arc<crate::transfer::Transfers>,
    offline_queue: std::sync::Arc<crate::offline_queue::OfflineQueue>,
) -> Result<(PathBuf, bool)> {
    let expanded = tokio::task::spawn_blocking({
        let path = path.to_path_buf();
        move || file::expand_outbound_paths(&path)
    })
    .await??;
    let route = transfers.route_for(requested, selected, phone);
    let (peer_id, expected_owner) = match route {
        Ok(pair) => pair,
        Err(err) => {
            if no_queue {
                return Err(err);
            }
            let target_peer = requested.or(selected).or(phone);
            for (file_path, rel_path) in &expanded {
                let meta = tokio::fs::metadata(file_path).await?;
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let token = file::resume_token_for(
                    target_peer.unwrap_or("*"),
                    file_path,
                    meta.len(),
                    mtime,
                );
                offline_queue.enqueue_file(
                    target_peer,
                    file_path.clone(),
                    rel_path.clone(),
                    Some(token),
                )?;
            }
            return Ok((path.to_path_buf(), true));
        }
    };
    let mut last_path = path.to_path_buf();
    for (file_path, rel_path) in expanded {
        last_path = send_single_file(
            pipe,
            &file_path,
            rel_path,
            &peer_id,
            &expected_owner,
            &send_tx,
            &transfers,
        )
        .await?;
    }
    Ok((last_path, false))
}

#[allow(clippy::too_many_arguments)]
async fn send_single_file(
    pipe: &mut NamedPipeServer,
    path: &Path,
    relative_path: Option<String>,
    peer_id: &str,
    expected_owner: &str,
    send_tx: &mpsc::Sender<SendRequest>,
    transfers: &std::sync::Arc<crate::transfer::Transfers>,
) -> Result<PathBuf> {
    let mut sessions = transfers.session_changes();
    let meta = tokio::fs::metadata(path).await?;
    let total = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let resume_token = file::resume_token_for(peer_id, path, total, mtime);
    let (id, owner) = transfers.enqueue(expected_owner, path, total)?;
    let (completion, mut done) = oneshot::channel();
    let (progress, mut progress_rx) = tokio::sync::watch::channel(TransferProgress {
        transferred: 0,
        total,
    });
    let path = path.to_path_buf();
    if let Err(e) = send_tx.try_send(SendRequest {
        id: id.clone(),
        peer_id: peer_id.to_owned(),
        owner: owner.clone(),
        path: path.clone(),
        relative_path,
        resume_token,
        start_offset: 0,
        completion: Some(completion),
        progress,
    }) {
        transfers.update(&owner, &id, 0, "failed", "Outbound queue is full");
        bail!("outbound file queue is unavailable: {e}");
    }

    let deadline = tokio::time::Instant::now() + REMOTE_RESULT_TIMEOUT;
    let mut progress_open = true;
    let mut client_open = true;
    loop {
        tokio::select! {
            update = progress_rx.changed(), if progress_open => {
                match update {
                    Ok(()) if client_open => {
                        let update = *progress_rx.borrow_and_update();
                        let line = format!(
                            "PROGRESS {} {}\n",
                            update.transferred, update.total
                        );
                        if !matches!(tokio::time::timeout(Duration::from_secs(2),
                            pipe.write_all(line.as_bytes())).await, Ok(Ok(()))) {
                            // Explorer can disappear without cancelling a transfer already accepted by
                            // the daemon. Keep the oneshot alive so the transfer remains transactional.
                            client_open = false;
                        }
                    }
                    Ok(()) => { progress_rx.borrow_and_update(); }
                    Err(_) => progress_open = false,
                }
            }
            result = &mut done => {
                break match result {
                    Ok(Ok(())) => Ok(path),
                    Ok(Err(message)) => bail!("peer did not publish the file: {message}"),
                    Err(_) => bail!("the Conduit session ended before the peer confirmed the file"),
                };
            }
            change = sessions.changed() => {
                if change.is_err() || !sessions.borrow_and_update().contains(&owner) {
                    // A queued request may still be in the global bounded channel when its
                    // session ends. Its Explorer/CLI client must not wait for a reconnect.
                    if let Ok(result) = done.try_recv() {
                        break result.map(|()| path).map_err(anyhow::Error::msg);
                    }
                    bail!("the authenticated session ended before confirming this file");
                }
            }
            _ = tokio::time::sleep_until(deadline) => {
                bail!("timed out waiting for the peer to publish the file");
            }
        }
    }
}

async fn read_request(pipe: &mut NamedPipeServer) -> Result<String> {
    let len = pipe.read_u32().await? as usize;
    if len == 0 || len > MAX_REQUEST {
        bail!("invalid local control request length {len}");
    }
    let mut bytes = vec![0u8; len];
    pipe.read_exact(&mut bytes).await?;
    String::from_utf8(bytes).context("local control request is not UTF-8")
}

/// CLI side of `conduit-daemon.exe send [--to <id>] <path>`. Success means the peer published the
/// Downloads row, not merely that the resident daemon accepted the local path. The addressed form
/// never falls back to another device.
pub async fn queue_to_progress<F>(to: Option<&str>, path: &Path, on_progress: F) -> Result<PathBuf>
where
    F: FnMut(u64, u64),
{
    queue_to_progress_opts(to, path, false, on_progress).await
}

pub async fn queue_to_progress_opts<F>(
    to: Option<&str>,
    path: &Path,
    no_queue: bool,
    on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, u64),
{
    // Validate either regular file or bounded recursive folder before hitting the pipe.
    let _ = file::expand_outbound_paths(path)?;
    let path =
        std::fs::canonicalize(path).with_context(|| format!("opening {}", path.display()))?;
    let text = path
        .to_str()
        .context("the path cannot be represented as UTF-8")?;
    let request = if no_queue {
        format!("{SEND_NO_QUEUE_COMMAND}{}\0{text}", to.unwrap_or_default())
    } else {
        match to {
            Some(id) => format!("{SEND_TO_COMMAND}{id}\0{text}"),
            None => text.to_owned(),
        }
    };
    let bytes = request.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_REQUEST {
        bail!("path is too long for the local send request");
    }

    let mut client = open_client().await?;
    client.write_u32(bytes.len() as u32).await?;
    client.write_all(bytes).await?;

    let mut lines = BufReader::new(client).lines();
    let mut on_progress = on_progress;
    loop {
        let line = tokio::time::timeout(
            REMOTE_RESULT_TIMEOUT + Duration::from_secs(5),
            lines.next_line(),
        )
        .await
        .context("timed out waiting for the resident Conduit daemon")??
        .context("resident Conduit daemon closed the control pipe without a result")?;

        if line == "OK" {
            return Ok(path);
        }
        if let Some(error) = line.strip_prefix("ERR ") {
            bail!("{}", error.trim_end());
        }
        if let Some(rest) = line.strip_prefix("PROGRESS ") {
            let mut fields = rest.split_whitespace();
            let transferred = fields.next().and_then(|value| value.parse::<u64>().ok());
            let total = fields.next().and_then(|value| value.parse::<u64>().ok());
            if let (Some(transferred), Some(total)) = (transferred, total) {
                on_progress(transferred, total);
                continue;
            }
        }
        bail!("unexpected local control response {line:?}");
    }
}

/// Asks the already-running daemon to re-read config and apply it in place.
pub async fn reload() -> Result<()> {
    simple_command(RELOAD_COMMAND, "Conduit settings to apply").await
}

pub async fn notifications(clear: bool) -> Result<()> {
    simple_command(
        if clear {
            NOTIFICATIONS_CLEAR_COMMAND
        } else {
            NOTIFICATIONS_PRUNE_COMMAND
        },
        "notification history update",
    )
    .await
}

pub async fn clipboard_clear() -> Result<()> {
    simple_command(CLIPBOARD_CLEAR_COMMAND, "clipboard history clear").await
}

pub async fn clipboard_remove(id: &str) -> Result<()> {
    let cleaned = id.trim();
    if cleaned.is_empty() {
        bail!("clipboard item id is missing");
    }
    simple_command(
        &format!("{CLIPBOARD_REMOVE_COMMAND}{cleaned}"),
        "clipboard item removal",
    )
    .await
}
pub async fn clear_transfers() -> Result<()> {
    simple_command(TRANSFERS_CLEAR_COMMAND, "transfer history clear").await
}

pub async fn cancel(id: &str) -> Result<()> {
    crate::transfer::parse_id(id)?;
    simple_command(
        &format!("{TRANSFER_CANCEL_COMMAND}{id}"),
        "transfer cancellation",
    )
    .await
}

pub async fn pause(id: &str) -> Result<()> {
    crate::transfer::parse_id(id)?;
    simple_command(&format!("{TRANSFER_PAUSE_COMMAND}{id}"), "transfer pause").await
}

pub async fn resume(id: &str) -> Result<()> {
    crate::transfer::parse_id(id)?;
    simple_command(&format!("{TRANSFER_RESUME_COMMAND}{id}"), "transfer resume").await
}

pub async fn clear_queue() -> Result<()> {
    simple_command(QUEUE_CLEAR_COMMAND, "offline queue clear").await
}

pub async fn remove_queue_item(id: &str) -> Result<()> {
    let cleaned = id.trim();
    if cleaned.is_empty() {
        bail!("queue item id is missing");
    }
    simple_command(
        &format!("{QUEUE_REMOVE_COMMAND}{cleaned}"),
        "offline queue item removal",
    )
    .await
}

pub async fn localsend_send(target: &str, path: &Path) -> Result<()> {
    let path = file::validate_outbound(path)?;
    let text = path
        .to_str()
        .context("the path cannot be represented as UTF-8")?;
    let cmd = format!("{LOCALSEND_SEND_COMMAND}{}\0{text}", target.trim());
    let bytes = cmd.as_bytes();
    let mut client = open_client().await?;
    client.write_u32(bytes.len() as u32).await?;
    client.write_all(bytes).await?;
    let mut reply = Vec::new();
    tokio::time::timeout(REMOTE_RESULT_TIMEOUT, client.read_to_end(&mut reply))
        .await
        .context("timed out waiting for LocalSend transfer")??;
    let reply = String::from_utf8(reply).context("control response is not UTF-8")?;
    if reply == "OK\n" {
        Ok(())
    } else if let Some(error) = reply.strip_prefix("ERR ") {
        bail!("{}", error.trim_end())
    } else {
        bail!("unexpected local control response {reply:?}")
    }
}

pub async fn pair(action: PairAction) -> Result<()> {
    let what = "Conduit pairing state to update";
    match action {
        PairAction::Start => simple_command(PAIR_START_COMMAND, what).await,
        PairAction::Cancel => simple_command(PAIR_CANCEL_COMMAND, what).await,
        PairAction::Rekey => simple_command(PAIR_REKEY_COMMAND, what).await,
        PairAction::Forget(id) => match id {
            Some(id) => simple_command(&format!("{PAIR_FORGET_COMMAND}{id}"), what).await,
            None => simple_command(PAIR_FORGET_COMMAND, what).await,
        },
        PairAction::Disconnect => simple_command(LINK_PAUSE_COMMAND, what).await,
        PairAction::Connect => simple_command(LINK_RESUME_COMMAND, what).await,
        PairAction::PeerConnect(id) => {
            simple_command(&format!("{PEER_CONNECT_COMMAND}{id}"), what).await
        }
        PairAction::PeerDisconnect(id) => {
            simple_command(&format!("{PEER_DISCONNECT_COMMAND}{id}"), what).await
        }
        PairAction::PeerSelect(id) => {
            simple_command(&format!("{PEER_SELECT_COMMAND}{id}"), what).await
        }
        PairAction::PeerForget(id) => {
            simple_command(&format!("{PEER_FORGET_COMMAND}{id}"), what).await
        }
        PairAction::PeerRename(id, name) => {
            let clean = name.replace([char::from(9), char::from(10), char::from(13)], " ");
            let sep = char::from(9);
            simple_command(&format!("{PEER_RENAME_COMMAND}{id}{sep}{clean}"), what).await
        }
        PairAction::PeerNotifications(id, enabled) => {
            let sep = char::from(9);
            let flag = if enabled { "1" } else { "0" };
            simple_command(
                &format!("{PEER_NOTIFICATIONS_COMMAND}{id}{sep}{flag}"),
                what,
            )
            .await
        }
    }
}

/// `share-url [--to <id>] <url> [title]`. The daemon puts it on the addressed live session, so a
/// shared page can never be delivered to whichever peer happened to connect first.
pub async fn broadcast_update_hint(
    version: &str,
    release_url: &str,
    sha256: &str,
    notes: &str,
) -> Result<()> {
    let command = format!(
        "{UPDATE_HINT_COMMAND}{}\t{}\t{}\t{}",
        version.replace(['\t', '\n', '\r'], " "),
        release_url.replace(['\t', '\n', '\r'], " "),
        sha256.replace(['\t', '\n', '\r'], " "),
        notes.replace(['\t', '\n', '\r'], " "),
    );
    simple_command(&command, "update hint broadcast").await
}

pub async fn ring_device(
    to: Option<&str>,
    stop: bool,
    duration_secs: u32,
    reason: &str,
) -> Result<()> {
    let command = format!(
        "{DEVICE_RING_COMMAND}{}\t{}\t{}\t{}",
        to.unwrap_or_default(),
        if stop { "1" } else { "0" },
        duration_secs,
        reason.replace(['\t', '\n', '\r'], " "),
    );
    simple_command(&command, "device ring").await
}

pub async fn plugin_action(action: &str, plugin_id: &str) -> Result<()> {
    let command = format!(
        "{PLUGIN_ACTION_COMMAND}{}\t{}",
        action.replace(['\t', '\n', '\r'], " "),
        plugin_id.replace(['\t', '\n', '\r'], " "),
    );
    simple_command(&command, "add-on action").await
}

pub async fn plugin_invoke(plugin_id: &str, subaction: &str, payload: &str) -> Result<()> {
    let clean = payload.replace('\r', "").replace('\t', " ");
    let encoded_payload = clean.replace('\n', "\x1f");
    let command = format!(
        "{PLUGIN_ACTION_COMMAND}invoke\t{}\t{}\t{}",
        plugin_id.replace(['\t', '\n', '\r'], " "),
        subaction.replace(['\t', '\n', '\r'], " "),
        encoded_payload,
    );
    simple_command(&command, "add-on command").await
}

pub async fn share_url(to: Option<&str>, url: &str, title: &str) -> Result<()> {
    let command = format!(
        "{SHARE_URL_COMMAND}{}\t{}\t{}",
        to.unwrap_or_default(),
        url.replace(['\t', '\n', '\r'], " "),
        title.replace(['\t', '\n', '\r'], " "),
    );
    simple_command(&command, "shared URL delivery").await
}

pub async fn undo_notifications() -> Result<()> {
    simple_command(NOTIFICATIONS_UNDO_COMMAND, "notification history undo").await
}

pub async fn dismiss_notification(key: &str) -> Result<()> {
    let cleaned = key.replace(['\t', '\n', '\r'], " ");
    simple_command(
        &format!("{NOTIF_DISMISS_COMMAND}{cleaned}"),
        "notification dismissal",
    )
    .await
}

pub async fn mute_notification_app(package: &str, muted: bool) -> Result<()> {
    let cleaned = package.trim();
    simple_command(
        &format!(
            "{NOTIF_MUTE_APP_COMMAND}{}\t{cleaned}",
            if muted { "1" } else { "0" }
        ),
        "notification app mute update",
    )
    .await
}

pub async fn task_notify(request: &TaskNotifyRequest) -> Result<()> {
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    let command = format!(
        "{TASK_NOTIFY_COMMAND}{}\t{}\t{}\t{}\t{}\t{}\t{}",
        clean(request.to.as_deref().unwrap_or_default()),
        clean(&request.source),
        clean(&request.tag),
        clean(&request.url),
        if request.urgent { "1" } else { "0" },
        clean(&request.title),
        clean(&request.body),
    );
    simple_command(&command, "phone task notification delivery").await
}

async fn simple_command(command: &str, what: &str) -> Result<()> {
    let bytes = command.as_bytes();
    let mut client = open_client().await?;
    client.write_u32(bytes.len() as u32).await?;
    client.write_all(bytes).await?;
    let mut reply = Vec::new();
    tokio::time::timeout(
        LOCAL_RESULT_TIMEOUT + Duration::from_secs(1),
        client.read_to_end(&mut reply),
    )
    .await
    .with_context(|| format!("timed out waiting for {what}"))??;
    let reply = String::from_utf8(reply).context("control response is not UTF-8")?;
    if reply == "OK\n" {
        Ok(())
    } else if let Some(error) = reply.strip_prefix("ERR ") {
        bail!("{}", error.trim_end())
    } else {
        bail!("unexpected local control response {reply:?}")
    }
}

async fn open_client() -> Result<NamedPipeClient> {
    let mut last = None;
    for _ in 0..CLIENT_RETRIES {
        match ClientOptions::new().open(PIPE) {
            Ok(pipe) => return Ok(pipe),
            Err(e) if pipe_busy(&e) => {
                last = Some(e);
                tokio::time::sleep(CLIENT_RETRY).await;
            }
            Err(e) => return Err(e).context("opening the Conduit local control pipe"),
        }
    }
    Err(anyhow::anyhow!(
        "Conduit daemon is not accepting local requests{}",
        last.map(|e| format!(": {e}")).unwrap_or_default()
    ))
}

fn pipe_busy(error: &io::Error) -> bool {
    // ERROR_PIPE_BUSY. Windows maps it inconsistently across Rust versions, so preserve the raw
    // value rather than relying only on ErrorKind::WouldBlock.
    error.kind() == io::ErrorKind::WouldBlock || error.raw_os_error() == Some(231)
}

async fn reply_data(pipe: &mut NamedPipeServer, value: &serde_json::Value) {
    let line = format!("DATA {}\n", value);
    let _ = tokio::time::timeout(Duration::from_secs(2), pipe.write_all(line.as_bytes())).await;
    let _ = pipe.shutdown().await;
}

fn load_live_peers_tsv(dir: &Path) -> Vec<serde_json::Value> {
    let Ok(raw) = std::fs::read_to_string(dir.join("peers.tsv")) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 8 || cols[0].is_empty() {
                return None;
            }
            let id = cols[0].to_owned();
            let name = cols[1].to_owned();
            let kind = cols[2].to_owned();
            let state = cols[3].to_owned();
            let route = cols[4].to_owned();
            let relay = cols[5].to_owned();
            let enabled = cols[6] == "1";
            let selected = cols[7] == "1";
            let phone_route = cols.get(8).copied().unwrap_or_default().to_owned();
            let notifications_enabled = cols.get(9).copied() != Some("0");
            Some(serde_json::json!({
                "id": id,
                "name": name,
                "kind": kind,
                "state": state,
                "connected": state == "connected",
                "route": route,
                "relay": relay,
                "enabled": enabled,
                "selected": selected,
                "phone_route": phone_route,
                "notifications_enabled": notifications_enabled,
            }))
        })
        .collect()
}

/// Resolves a peer query by exact device_id, case-insensitive exact name, or unique substring.
pub fn resolve_peer_info(dir: &Path, query: &str) -> Result<ResolvedPeerInfo> {
    let q = query.trim();
    if q.is_empty() {
        bail!("peer target cannot be empty");
    }
    let mut candidates: Vec<ResolvedPeerInfo> = pairing::peers(dir)
        .into_iter()
        .map(|p| ResolvedPeerInfo {
            id: p.id,
            name: p.name,
        })
        .collect();
    for live in load_live_peers_tsv(dir) {
        let Some(id) = live["id"].as_str() else {
            continue;
        };
        let name = live["name"].as_str().unwrap_or_default().to_owned();
        if let Some(existing) = candidates.iter_mut().find(|c| c.id == id) {
            if !name.is_empty() {
                existing.name = name;
            }
        } else {
            candidates.push(ResolvedPeerInfo {
                id: id.to_owned(),
                name,
            });
        }
    }
    if candidates.is_empty() {
        if let Some(id) = pairing::peer_id(dir) {
            let name = pairing::peer_name(dir).unwrap_or_else(|| id.clone());
            candidates.push(ResolvedPeerInfo { id, name });
        }
    }
    if let Some(found) = candidates.iter().find(|c| c.id == q) {
        return Ok(found.clone());
    }
    let q_lower = q.to_ascii_lowercase();
    let exact_name: Vec<&ResolvedPeerInfo> = candidates
        .iter()
        .filter(|c| c.name.to_ascii_lowercase() == q_lower)
        .collect();
    if exact_name.len() == 1 {
        return Ok(exact_name[0].clone());
    }
    let partial: Vec<&ResolvedPeerInfo> = candidates
        .iter()
        .filter(|c| {
            c.name.to_ascii_lowercase().contains(&q_lower)
                || c.id.to_ascii_lowercase().contains(&q_lower)
        })
        .collect();
    match partial.len() {
        1 => Ok(partial[0].clone()),
        0 => {
            let known: Vec<String> = candidates
                .iter()
                .map(|c| format!("{} ({})", c.name, c.id))
                .collect();
            if known.is_empty() {
                bail!("no paired Conduit devices found");
            }
            bail!(
                "unknown peer target {q:?}; paired devices: {}",
                known.join(", ")
            );
        }
        _ => {
            let names: Vec<String> = partial
                .iter()
                .map(|c| format!("{} ({})", c.name, c.id))
                .collect();
            bail!("ambiguous peer target {q:?}; matches: {}", names.join(", "));
        }
    }
}

pub fn resolve_peer_target(dir: &Path, query: &str) -> Result<String> {
    Ok(resolve_peer_info(dir, query)?.id)
}

pub fn default_peer_info(dir: &Path) -> Option<ResolvedPeerInfo> {
    let selected = pairing::selected_peer(dir).or_else(|| pairing::peer_id(dir))?;
    resolve_peer_info(dir, &selected).ok()
}

fn resolve_connected_phone_for_apk(dir: &Path, to: Option<&str>) -> Result<ResolvedPeerInfo> {
    let live = load_live_peers_tsv(dir);
    if let Some(raw) = to.map(str::trim).filter(|s| !s.is_empty()) {
        let info = resolve_peer_info(dir, raw)?;
        let connected = live.iter().any(|p| {
            p["id"].as_str() == Some(info.id.as_str()) && p["connected"].as_bool() == Some(true)
        });
        if !connected {
            bail!(
                "target device {} ({}) is not currently connected",
                info.name,
                info.id
            );
        }
        return Ok(info);
    }
    if let Some(sel) = live.iter().find(|p| {
        p["kind"].as_str() == Some("phone")
            && p["connected"].as_bool() == Some(true)
            && p["selected"].as_bool() == Some(true)
    }) {
        return Ok(ResolvedPeerInfo {
            id: sel["id"].as_str().unwrap_or_default().to_owned(),
            name: sel["name"].as_str().unwrap_or_default().to_owned(),
        });
    }
    if let Some(any) = live
        .iter()
        .find(|p| p["kind"].as_str() == Some("phone") && p["connected"].as_bool() == Some(true))
    {
        return Ok(ResolvedPeerInfo {
            id: any["id"].as_str().unwrap_or_default().to_owned(),
            name: any["name"].as_str().unwrap_or_default().to_owned(),
        });
    }
    bail!("no connected Conduit phone is currently online")
}

/// Builds a structured JSON status snapshot from the daemon state directory.
pub fn collect_status_json(dir: &Path, daemon_running: bool) -> serde_json::Value {
    let mut status_map = std::collections::BTreeMap::<String, String>::new();
    if let Ok(raw) = std::fs::read_to_string(dir.join("status.txt")) {
        for line in raw.lines() {
            if let Some((k, v)) = line.split_once('=') {
                status_map.insert(k.trim().to_owned(), v.trim().to_owned());
            }
        }
    }
    let selected_peer_id = pairing::selected_peer(dir);
    let mut peers = load_live_peers_tsv(dir);
    if peers.is_empty() {
        for p in pairing::peers(dir) {
            let sel = selected_peer_id.as_deref() == Some(p.id.as_str());
            peers.push(serde_json::json!({
                "id": p.id,
                "name": p.name,
                "kind": p.kind.as_str(),
                "state": "offline",
                "connected": false,
                "route": "",
                "relay": "",
                "enabled": p.enabled,
                "selected": sel,
                "phone_route": "",
            }));
        }
    } else if !daemon_running {
        for p in &mut peers {
            p["state"] = serde_json::json!("offline");
            p["connected"] = serde_json::json!(false);
        }
    }
    let recent_transfers: Vec<serde_json::Value> =
        std::fs::read_to_string(dir.join("transfers.tsv"))
            .unwrap_or_default()
            .lines()
            .take(10)
            .filter_map(|line| {
                let cols: Vec<&str> = line.split('\t').collect();
                if cols.len() < 6 {
                    return None;
                }
                Some(serde_json::json!({
                    "id": cols[0],
                    "direction": cols[1],
                    "transferred": cols[2].parse::<u64>().unwrap_or(0),
                    "total": cols[3].parse::<u64>().unwrap_or(0),
                    "state": cols[4],
                    "name": cols[5],
                    "error": cols.get(6).copied().unwrap_or_default(),
                }))
            })
            .collect();
    let offline_queue_count = std::fs::read_to_string(dir.join("offline-queue.tsv"))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count();
    let link_enabled = status_map
        .get("link_enabled")
        .map(|v| v != "false")
        .unwrap_or(true);
    let state = if daemon_running {
        status_map
            .get("state")
            .cloned()
            .unwrap_or_else(|| "unknown".to_owned())
    } else {
        "daemon_stopped".to_owned()
    };
    serde_json::json!({
        "daemon_running": daemon_running,
        "version": env!("CARGO_PKG_VERSION"),
        "state": state,
        "link_enabled": link_enabled,
        "selected_peer_id": selected_peer_id,
        "peers": peers,
        "recent_transfers": recent_transfers,
        "offline_queue_count": offline_queue_count,
    })
}

async fn handle_install_apk_command(
    dir: &Path,
    rest: &str,
    plugin_control_tx: &broadcast::Sender<PluginControlSignal>,
    plugin_reply_tx: &broadcast::Sender<PluginControlReply>,
) -> Result<serde_json::Value> {
    let mut fields = rest.splitn(3, '\t');
    let to = fields.next().unwrap_or_default().trim();
    let sha256_hex = fields
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let filename = fields.next().unwrap_or_default().trim();
    if sha256_hex.len() != 64 || !sha256_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("install-apk requires a 64-character lowercase SHA-256 hex digest");
    }
    let peer = resolve_connected_phone_for_apk(dir, (!to.is_empty()).then_some(to))?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let req_id = format!(
        "{:016x}",
        nanos ^ (std::process::id() as u64).rotate_left(17)
    );

    let mut replies = plugin_reply_tx.subscribe();
    let payload = format!("{req_id}\t{sha256_hex}\t{filename}").into_bytes();
    plugin_control_tx
        .send(PluginControlSignal {
            target_peer_id: Some(peer.id.clone()),
            plugin_id: "apk-installer".to_owned(),
            action: "install_apk".to_owned(),
            iroh_alpn: String::new(),
            payload,
        })
        .map_err(|_| anyhow::anyhow!("no live Conduit peer session is listening"))?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(95);
    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            bail!("timed out waiting for APK install confirmation from {} (update Conduit Android to v0.1.57+ or use adb_serial fallback)", peer.name);
        }
        let remaining = deadline - now;
        match tokio::time::timeout(remaining, replies.recv()).await {
            Ok(Ok(reply)) => {
                if reply.peer_id != peer.id
                    || reply.plugin_id != "apk-installer"
                    || reply.action != "install_result"
                {
                    continue;
                }
                let text = String::from_utf8_lossy(&reply.payload);
                let mut parts = text.splitn(4, '\t');
                let rid = parts.next().unwrap_or_default().trim();
                if rid != req_id {
                    continue;
                }
                let ok = parts.next().unwrap_or("0").trim() == "1";
                let method = parts.next().unwrap_or("unknown").trim().to_owned();
                let detail = parts.next().unwrap_or_default().trim().to_owned();
                return Ok(serde_json::json!({
                    "ok": ok,
                    "peer_id": peer.id,
                    "peer_name": peer.name,
                    "method": method,
                    "detail": detail,
                }));
            }
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
            Ok(Err(broadcast::error::RecvError::Closed)) => {
                bail!(
                    "plugin reply channel closed while waiting for {}",
                    peer.name
                );
            }
            Err(_) => {
                bail!(
                    "timed out waiting for APK install confirmation from {}",
                    peer.name
                );
            }
        }
    }
}

/// Queries live daemon status over the named pipe, falling back to persisted files if stopped.
pub async fn query_status(dir: &Path) -> serde_json::Value {
    match data_command(STATUS_COMMAND, "daemon status", LOCAL_RESULT_TIMEOUT).await {
        Ok(val) => val,
        Err(_) => collect_status_json(dir, false),
    }
}

/// Triggers on-demand verified APK installation on a connected phone via PluginControl.
pub async fn install_apk_remote(
    to: Option<&str>,
    sha256_hex: &str,
    filename: &str,
) -> Result<serde_json::Value> {
    let clean = |s: &str| s.replace(['\t', '\r', '\n', '\0'], " ");
    let cmd = format!(
        "{INSTALL_APK_COMMAND}{}\t{}\t{}",
        clean(to.unwrap_or_default()),
        clean(sha256_hex),
        clean(filename),
    );
    data_command(&cmd, "remote APK install", Duration::from_secs(100)).await
}

async fn data_command(command: &str, what: &str, timeout: Duration) -> Result<serde_json::Value> {
    let bytes = command.as_bytes();
    let mut client = open_client().await?;
    client.write_u32(bytes.len() as u32).await?;
    client.write_all(bytes).await?;
    let mut reply = Vec::new();
    tokio::time::timeout(
        timeout + Duration::from_secs(2),
        client.read_to_end(&mut reply),
    )
    .await
    .with_context(|| format!("timed out waiting for {what}"))??;
    let reply = String::from_utf8(reply).context("control response is not UTF-8")?;
    if let Some(json_str) = reply.strip_prefix("DATA ") {
        serde_json::from_str(json_str.trim()).context("parsing local control JSON response")
    } else if let Some(error) = reply.strip_prefix("ERR ") {
        bail!("{}", error.trim_end())
    } else {
        bail!("unexpected local control response {reply:?}")
    }
}

/// Computes lowercase SHA-256 hex digest and byte length of a local file.
pub fn sha256_file_hex(path: &Path) -> Result<(String, u64)> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file =
        std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    Ok((hex, total))
}

/// Full pipeline: transfer APK via Conduit (resumable + SHA-256 verified), then install on-demand
/// via Zygisk-Sui/Shizuku/su on the phone, with optional 1-line ADB pm install fallback.
pub async fn send_and_install_apk(
    dir: &Path,
    to: Option<&str>,
    apk_path: &Path,
    adb_serial: Option<&str>,
) -> Result<serde_json::Value> {
    if !apk_path.is_file() {
        bail!("APK file does not exist: {}", apk_path.display());
    }
    let filename = apk_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !filename.to_ascii_lowercase().ends_with(".apk") {
        bail!("file must end with .apk: {filename}");
    }
    let (sha256_hex, size_bytes) = sha256_file_hex(apk_path)?;
    let resolved_peer = match to {
        Some(q) => Some(resolve_peer_info(dir, q)?),
        None => default_peer_info(dir),
    };

    let t_transfer = std::time::Instant::now();
    let sent_path = queue_to_progress_opts(to, apk_path, true, |_, _| {}).await?;
    let transfer_ms = t_transfer.elapsed().as_millis() as u64;

    let t_install = std::time::Instant::now();
    let remote_res = install_apk_remote(to, &sha256_hex, &filename).await;
    let install_ms = t_install.elapsed().as_millis() as u64;

    match remote_res {
        Ok(val) if val["ok"].as_bool() == Some(true) => Ok(serde_json::json!({
            "ok": true,
            "transferred": true,
            "installed": true,
            "method": val["method"],
            "detail": val["detail"],
            "peer_id": val["peer_id"],
            "peer_name": val["peer_name"],
            "path": sent_path.display().to_string(),
            "filename": filename,
            "size_bytes": size_bytes,
            "sha256": sha256_hex,
            "transfer_ms": transfer_ms,
            "install_ms": install_ms,
        })),
        remote_other => {
            let (remote_method, remote_detail) = match &remote_other {
                Ok(v) => (
                    v["method"].as_str().unwrap_or("unknown").to_owned(),
                    v["detail"].as_str().unwrap_or_default().to_owned(),
                ),
                Err(e) => ("unavailable".to_owned(), format!("{e:#}")),
            };
            if let Some(serial) = adb_serial.map(str::trim).filter(|s| !s.is_empty()) {
                if !filename.chars().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ' | '(' | ')')
                }) {
                    bail!("APK filename contains unsafe characters for ADB fallback: {filename}");
                }
                let remote_apk = format!("/sdcard/Download/{filename}");
                let t_adb = std::time::Instant::now();
                let out = std::process::Command::new("adb")
                    .args(["-s", serial, "shell", "pm", "install", "-r", &remote_apk])
                    .output()
                    .context("running adb pm install fallback")?;
                let combined = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                )
                .trim()
                .to_owned();
                let adb_ok = out.status.success() && combined.contains("Success");
                return Ok(serde_json::json!({
                    "ok": adb_ok,
                    "transferred": true,
                    "installed": adb_ok,
                    "method": "adb_pm_install",
                    "detail": combined,
                    "remote_installer_fallback_reason": remote_detail,
                    "peer_id": resolved_peer.as_ref().map(|p| p.id.as_str()),
                    "peer_name": resolved_peer.as_ref().map(|p| p.name.as_str()),
                    "path": sent_path.display().to_string(),
                    "filename": filename,
                    "size_bytes": size_bytes,
                    "sha256": sha256_hex,
                    "transfer_ms": transfer_ms,
                    "install_ms": t_adb.elapsed().as_millis() as u64,
                }));
            }
            Ok(serde_json::json!({
                "ok": false,
                "transferred": true,
                "installed": false,
                "method": remote_method,
                "detail": remote_detail,
                "hint": "APK was transferred and SHA-256 verified to /sdcard/Download; grant Zygisk-Sui/Shizuku or pass adb_serial for unattended install.",
                "peer_id": resolved_peer.as_ref().map(|p| p.id.as_str()),
                "peer_name": resolved_peer.as_ref().map(|p| p.name.as_str()),
                "path": sent_path.display().to_string(),
                "filename": filename,
                "size_bytes": size_bytes,
                "sha256": sha256_hex,
                "transfer_ms": transfer_ms,
                "install_ms": install_ms,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn resolve_peer_info_matches_id_name_and_unique_substring() {
        let dir = std::env::temp_dir().join(format!("conduit-peer-resolve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("peers.tsv"),
            concat!(
                "peer_alpha_00000000000000000000000000000001\tOnePlus 12\tphone\tconnected\trelay\trelay.example:41113\t1\t1\t\n",
                "peer_beta_000000000000000000000000000000002\tRedmi Note 12 Turbo\tphone\tconnected\tlan\t\t1\t0\tlan\n",
            ),
        )
        .unwrap();

        // Exact ID
        let by_id = resolve_peer_info(&dir, "peer_alpha_00000000000000000000000000000001").unwrap();
        assert_eq!(by_id.name, "OnePlus 12");

        // Case-insensitive exact name
        let by_name = resolve_peer_info(&dir, "oneplus 12").unwrap();
        assert_eq!(by_name.id, "peer_alpha_00000000000000000000000000000001");

        // Unique substring
        let by_sub = resolve_peer_info(&dir, "redmi").unwrap();
        assert_eq!(by_sub.id, "peer_beta_000000000000000000000000000000002");

        // Ambiguous substring ('12' matches both OnePlus 12 and Redmi Note 12 Turbo)
        let amb = resolve_peer_info(&dir, "12").unwrap_err();
        assert!(amb.to_string().contains("ambiguous"));

        // Unknown target
        let unk = resolve_peer_info(&dir, "pixel").unwrap_err();
        assert!(unk.to_string().contains("unknown peer target"));

        let status = collect_status_json(&dir, true);
        assert_eq!(status["daemon_running"], true);
        assert_eq!(status["peers"].as_array().unwrap().len(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    #[test]
    fn trust_commands_round_trip_with_and_without_a_device_id() {
        assert_eq!(trust_action(PAIR_START_COMMAND), Some(PairAction::Start));
        assert_eq!(trust_action(PAIR_REKEY_COMMAND), Some(PairAction::Rekey));
        assert_eq!(trust_action(LINK_RESUME_COMMAND), Some(PairAction::Connect));
        assert_eq!(
            trust_action(PAIR_FORGET_COMMAND),
            Some(PairAction::Forget(None))
        );
        assert_eq!(
            trust_action(&format!("{PAIR_FORGET_COMMAND}studio")),
            Some(PairAction::Forget(Some("studio".into())))
        );
        for (command, want) in [
            (PEER_CONNECT_COMMAND, "connect"),
            (PEER_DISCONNECT_COMMAND, "disconnect"),
            (PEER_SELECT_COMMAND, "select"),
            (PEER_FORGET_COMMAND, "forget"),
        ] {
            let action = trust_action(&format!("{command}studio")).unwrap();
            let (name, id) = match action {
                PairAction::PeerConnect(id) => ("connect", id),
                PairAction::PeerDisconnect(id) => ("disconnect", id),
                PairAction::PeerSelect(id) => ("select", id),
                PairAction::PeerForget(id) => ("forget", id),
                other => panic!("unexpected {other:?}"),
            };
            assert_eq!((name, id.as_str()), (want, "studio"));
        }
        assert_eq!(
            trust_action(&format!("{PEER_NOTIFICATIONS_COMMAND}phone\t0")),
            Some(PairAction::PeerNotifications("phone".into(), false))
        );
        assert_eq!(
            trust_action(&format!("{PEER_NOTIFICATIONS_COMMAND}phone\t1")),
            Some(PairAction::PeerNotifications("phone".into(), true))
        );
        assert_eq!(
            trust_action(&format!("{PEER_NOTIFICATIONS_COMMAND}phone\tmaybe")),
            None
        );
        // A plain local path is still a legacy path-only send, never a command.
        assert_eq!(trust_action("C:\\Users\\me\\a.bin"), None);
        assert_eq!(trust_action(TRANSFER_CANCEL_COMMAND), None);
    }

    #[test]
    fn send_to_and_share_url_requests_are_parsed_from_their_command_bodies() {
        let body = format!("{SEND_TO_COMMAND}studio\0C:\\a.bin");
        let rest = body.strip_prefix(SEND_TO_COMMAND).unwrap();
        let (to, path) = rest.split_once('\0').unwrap();
        assert_eq!((to, path), ("studio", "C:\\a.bin"));
        let body = format!("{SHARE_URL_COMMAND}\t\thttps://example.com");
        let rest = body.strip_prefix(SHARE_URL_COMMAND).unwrap();
        let mut fields = rest.splitn(3, '\t');
        assert_eq!(fields.next(), Some(""));
        assert_eq!(fields.next(), Some(""));
        assert_eq!(fields.next(), Some("https://example.com"));
    }

    #[tokio::test]
    async fn pipe_sddl_grants_current_user_at_medium_integrity() {
        assert_eq!(
            build_pipe_sddl("S-1-5-21-1-2-3"),
            "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;S-1-5-21-1-2-3)S:(ML;;NW;;;ME)"
        );
        let test_pipe = format!(r"\\.\pipe\Conduit.Send.SddlTest.{}", std::process::id());
        let _server = create_pipe_server(&test_pipe).expect("pipe with explicit SDDL should bind");
    }
}

fn build_pipe_sddl(user_sid: &str) -> String {
    format!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;{user_sid})S:(ML;;NW;;;ME)")
}

fn current_user_sid_string() -> Option<String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            CloseHandle(token);
            return None;
        }
        let mut buffer = vec![0u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let user = &*(buffer.as_ptr().cast::<TOKEN_USER>());
        let mut sid_ptr: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut sid_ptr) == 0 || sid_ptr.is_null() {
            return None;
        }
        let mut len = 0usize;
        while *sid_ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(sid_ptr, len);
        let sid = OsString::from_wide(slice).to_string_lossy().into_owned();
        LocalFree(sid_ptr.cast());
        Some(sid)
    }
}

fn create_pipe_server(pipe_name: &str) -> io::Result<NamedPipeServer> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};

    if let Some(sid) = current_user_sid_string() {
        let sddl = build_pipe_sddl(&sid);
        let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 && !sd.is_null() {
            let mut sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: 0,
            };
            let result = unsafe {
                ServerOptions::new()
                    .reject_remote_clients(true)
                    .create_with_security_attributes_raw(
                        pipe_name,
                        (&mut sa as *mut SECURITY_ATTRIBUTES).cast(),
                    )
            };
            unsafe {
                LocalFree(sd.cast());
            }
            return result;
        }
    }
    ServerOptions::new()
        .reject_remote_clients(true)
        .create(pipe_name)
}
