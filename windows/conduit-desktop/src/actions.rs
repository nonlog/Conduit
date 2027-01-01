//! Action dispatcher wiring UI events to real conduit-daemon bridge calls on worker threads.

#![cfg(windows)]

use crate::bridge::{self, Settings, Snapshot};
use crate::i18n;
use crate::model::{Action, ConfirmKind, FieldId, Model, Page, StudioTab};
use crate::notices::{Kind as NoticeKind, Notice};
use crate::surfaces::PaletteAction;
use crate::ui;
use crate::window_chrome;
use crate::window_icon;
use crate::window_material;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_ACTION_RESULT: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 2;

pub enum WorkerMessage {
    Notice(Notice),
    Snapshot(Snapshot),
    ReceiveDirPicked(String),
}

pub trait IntoBridgeResult {
    fn into_bridge_result(self) -> Result<String, String>;
}

impl IntoBridgeResult for Result<String, String> {
    fn into_bridge_result(self) -> Result<String, String> {
        self
    }
}

impl IntoBridgeResult for Result<(), String> {
    fn into_bridge_result(self) -> Result<String, String> {
        self.map(|()| String::new())
    }
}

pub fn notify_ui(hwnd_raw: isize, tx: &Sender<WorkerMessage>, msg: WorkerMessage) {
    let _sent = tx.send(msg);
    unsafe {
        PostMessageW(hwnd_raw as HWND, WM_APP_ACTION_RESULT, 0, 0);
    }
}

fn spawn_bridge_task<F, R>(
    hwnd_raw: isize,
    tx: Sender<WorkerMessage>,
    ok_msg: Option<String>,
    task: F,
) where
    F: FnOnce() -> R + Send + 'static,
    R: IntoBridgeResult,
{
    std::thread::spawn(move || {
        let notice = match task().into_bridge_result() {
            Ok(_) => ok_msg.map(|text| Notice::new(text, NoticeKind::Success)),
            Err(err) => Some(Notice::error(err)),
        };
        if let Some(notice) = notice {
            notify_ui(hwnd_raw, &tx, WorkerMessage::Notice(notice));
        }
        let snap = bridge::snapshot();
        notify_ui(hwnd_raw, &tx, WorkerMessage::Snapshot(snap));
    });
}

pub fn spawn_send_paths(hwnd_raw: isize, tx: Sender<WorkerMessage>, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    for path in paths {
        let tx_c = tx.clone();
        let res = bridge::send_file_to_with_result(&path, None, move |outcome| {
            let notice = match outcome {
                Ok(msg) => Notice::new(
                    if msg.trim().is_empty() {
                        ui::t("Transfer queued")
                    } else {
                        msg
                    },
                    NoticeKind::Success,
                ),
                Err(err) => Notice::error(err),
            };
            notify_ui(hwnd_raw, &tx_c, WorkerMessage::Notice(notice));
            notify_ui(hwnd_raw, &tx_c, WorkerMessage::Snapshot(bridge::snapshot()));
        });
        if let Err(err) = res {
            notify_ui(hwnd_raw, &tx, WorkerMessage::Notice(Notice::error(err)));
        }
    }
}

pub struct DispatchOutcome {
    pub material_changed: bool,
    pub refresh_accent: bool,
}

pub fn dispatch(
    model: &mut Model,
    action: Action,
    hwnd_raw: isize,
    tx: &Sender<WorkerMessage>,
) -> DispatchOutcome {
    let mut outcome = DispatchOutcome {
        material_changed: false,
        refresh_accent: false,
    };
    match action {
        Action::Noop => {}
        Action::CaptionMinimize => window_chrome::minimize(),
        Action::CaptionMaximize => window_chrome::toggle_maximize(),
        Action::CaptionClose => window_chrome::close(),
        Action::ToggleSidebar => {
            model.toggle_sidebar(model.last_window_w);
        }
        Action::OpenPalette => {
            model.palette_open = true;
            model.palette_index = 0;
            model.palette_query.set_text("");
            model.focused = Some(FieldId::PaletteQuery);
        }
        Action::ClosePalette => {
            model.palette_open = false;
            if model.focused == Some(FieldId::PaletteQuery) {
                model.focused = None;
            }
        }
        Action::PaletteSelect(pa) => {
            model.palette_open = false;
            if model.focused == Some(FieldId::PaletteQuery) {
                model.focused = None;
            }
            dispatch_palette_action(model, pa, hwnd_raw, tx);
        }
        Action::Nav(page) => {
            if model.page != page {
                model.page = page;
                model.reset_scroll();
                model.focused = None;
            }
        }
        Action::SelectPeer(id) => {
            for peer in &mut model.snap.peers {
                peer.selected = peer.id == id;
            }
            spawn_bridge_task(hwnd_raw, tx.clone(), None, move || {
                bridge::daemon_command(&["peer", "select", &id])
            });
        }
        Action::RefreshSnapshot => {
            let tx_c = tx.clone();
            std::thread::spawn(move || {
                let snap = bridge::snapshot();
                notify_ui(hwnd_raw, &tx_c, WorkerMessage::Snapshot(snap));
            });
        }
        Action::DismissNotice => {
            model.notice = None;
        }
        Action::RequestConfirm(kind) => {
            model.confirm = Some(kind);
        }
        Action::ConfirmCancel => {
            model.confirm = None;
        }
        Action::ConfirmAccept => {
            if let Some(kind) = model.confirm.take() {
                match kind {
                    ConfirmKind::ClearTransfers => {
                        spawn_bridge_task(
                            hwnd_raw,
                            tx.clone(),
                            Some(ui::t("Transfer history cleared")),
                            || bridge::clear_history("transfers"),
                        );
                    }
                    ConfirmKind::ClearNotifications => {
                        model.can_undo_notifications = true;
                        spawn_bridge_task(
                            hwnd_raw,
                            tx.clone(),
                            Some(ui::t("Notifications cleared")),
                            || bridge::clear_history("notifications"),
                        );
                    }
                    ConfirmKind::ClearLinks => {
                        spawn_bridge_task(
                            hwnd_raw,
                            tx.clone(),
                            Some(ui::t("Shared links cleared")),
                            || bridge::clear_history("links"),
                        );
                    }
                    ConfirmKind::ClearClipboard => {
                        spawn_bridge_task(
                            hwnd_raw,
                            tx.clone(),
                            Some(ui::t("Clipboard history cleared")),
                            bridge::clear_clipboard_history,
                        );
                    }
                    ConfirmKind::UnpairPeer(id, _name) => {
                        spawn_bridge_task(
                            hwnd_raw,
                            tx.clone(),
                            Some(ui::t("Device unpaired")),
                            move || bridge::daemon_command(&["pair", "forget", &id]),
                        );
                    }
                    ConfirmKind::RekeyIdentity => {
                        spawn_bridge_task(
                            hwnd_raw,
                            tx.clone(),
                            Some(ui::t("PC identity reset")),
                            || bridge::daemon_command(&["pair", "rekey"]),
                        );
                    }
                }
            }
        }
        Action::SendFile => {
            let tx_c = tx.clone();
            std::thread::spawn(move || {
                if let Some(files) = rfd::FileDialog::new().pick_files() {
                    spawn_send_paths(hwnd_raw, tx_c, files);
                }
            });
        }
        Action::SendFolder => {
            let tx_c = tx.clone();
            std::thread::spawn(move || {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    spawn_send_paths(hwnd_raw, tx_c, vec![folder]);
                }
            });
        }
        Action::OpenReceivedFolder => {
            let _res = bridge::open_folder("received");
        }
        Action::OpenDataFolder => {
            let _res = bridge::open_folder("data");
        }
        Action::ToggleConnection => {
            let paused = model.snap.connection.paused;
            let arg = if paused { "connect" } else { "disconnect" };
            let msg = if paused {
                ui::t("Connection resumed")
            } else {
                ui::t("Connection paused")
            };
            spawn_bridge_task(hwnd_raw, tx.clone(), Some(msg), move || {
                bridge::daemon_command(&["link", arg])
            });
        }
        Action::ReconnectPeer(peer_id) => {
            let target_info = peer_id.as_deref().and_then(|id| {
                model
                    .snap
                    .peers
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| (p.id.clone(), p.name.clone(), p.kind == "desktop"))
            });
            if let Some((id, name, is_desktop)) = target_info {
                model.start_pending_reconnect(id, name.clone(), is_desktop);
                let msg = if is_desktop {
                    format!("{} · {}", name, ui::t("Reconnecting..."))
                } else {
                    format!("{} · {}", name, ui::t("Waiting for phone to reconnect..."))
                };
                model.set_notice_progress(msg);
            } else {
                model.pending_reconnect = None;
                model.set_notice_progress(ui::t("Reconnecting..."));
            }
            spawn_bridge_task(hwnd_raw, tx.clone(), None, move || match peer_id {
                Some(id) if !id.is_empty() => bridge::daemon_command(&["peer", "connect", &id]),
                _ => bridge::daemon_command(&["link", "connect"]),
            });
        }
        Action::RingPhone(peer_id, stop) => {
            let key = peer_id.clone().unwrap_or_else(|| "default".to_owned());
            if stop {
                model.ringing_peers.remove(&key);
            } else {
                model
                    .ringing_peers
                    .insert(key, Instant::now() + Duration::from_secs(15));
            }
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(if stop {
                    ui::t("Stopped ringing")
                } else {
                    ui::t("Ringing phone...")
                }),
                move || bridge::ring_phone(peer_id.as_deref(), stop, 15),
            );
        }
        Action::SetTransferFilter(f) => {
            model.transfer_filter = f;
            model.reset_scroll();
        }
        Action::PauseTransfer(id) => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Transfer paused")),
                move || bridge::pause_transfer(&id),
            );
        }
        Action::ResumeTransfer(id) => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Transfer resumed")),
                move || bridge::resume_transfer(&id),
            );
        }
        Action::CancelTransfer(id) => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Transfer canceled")),
                move || bridge::cancel_transfer(&id),
            );
        }
        Action::OpenReceivedFile(name) => {
            if let Err(err) = bridge::open_received_file(&name) {
                model.set_notice_error(err);
            }
        }
        Action::RevealReceivedFile(name) => {
            if let Err(err) = bridge::reveal_received_file(&name) {
                model.set_notice_error(err);
            }
        }
        Action::ClearOfflineQueue => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Offline queue cleared")),
                bridge::clear_offline_queue,
            );
        }
        Action::RemoveOfflineItem(id) => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Removed from offline queue")),
                move || bridge::remove_offline_item(&id),
            );
        }
        Action::SendLocalSendFile(target) => {
            let tx_c = tx.clone();
            std::thread::spawn(move || {
                if let Some(path) = rfd::FileDialog::new().pick_file() {
                    let res = bridge::send_localsend_file(&target, &path);
                    let notice = match res {
                        Ok(_out) => Notice::new(ui::t("Sent via LocalSend"), NoticeKind::Success),
                        Err(err) => Notice::error(err),
                    };
                    notify_ui(hwnd_raw, &tx_c, WorkerMessage::Notice(notice));
                    notify_ui(hwnd_raw, &tx_c, WorkerMessage::Snapshot(bridge::snapshot()));
                }
            });
        }
        Action::ToggleGroupNotifications => {
            model.group_notifications_by_app = !model.group_notifications_by_app;
        }
        Action::ToggleNotificationAppCollapse(app) => {
            if !model.collapsed_notification_apps.remove(&app) {
                model.collapsed_notification_apps.insert(app);
            }
        }
        Action::ToggleExpandNotification(key) => {
            if model.expanded_notification.as_deref() == Some(key.as_str()) {
                model.expanded_notification = None;
            } else {
                model.expanded_notification = Some(key);
            }
        }
        Action::CopyOtp(code) => match bridge::copy_to_clipboard(&code, true) {
            Ok(()) => model.set_notice_info(format!("{} {}", ui::t("Copied OTP:"), code)),
            Err(err) => model.set_notice_error(err),
        },
        Action::MuteNotificationApp(pkg, muted) => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(if muted {
                    ui::t("App notifications muted")
                } else {
                    ui::t("App notifications unmuted")
                }),
                move || bridge::mute_notification_app(&pkg, muted),
            );
        }
        Action::DismissNotification(key) => {
            model.can_undo_notifications = true;
            spawn_bridge_task(hwnd_raw, tx.clone(), None, move || {
                bridge::dismiss_notification(&key)
            });
        }
        Action::UndoNotifications => {
            model.can_undo_notifications = false;
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Notifications restored")),
                bridge::undo_notifications,
            );
        }
        Action::StartReplyNotification(key) => {
            if model.replying_notification.as_deref() == Some(key.as_str()) {
                model.replying_notification = None;
            } else {
                model.replying_notification = Some(key);
                model.notif_reply_input.set_text("");
                model.focused = Some(FieldId::NotifReply);
            }
        }
        Action::SendNotificationReply(key) => {
            let body = model.notif_reply_input.value.trim().to_owned();
            if !body.is_empty() {
                model.replying_notification = None;
                model.notif_reply_input.set_text("");
                let payload = format!("{key}\n{body}");
                spawn_bridge_task(hwnd_raw, tx.clone(), Some(ui::t("Reply sent")), move || {
                    bridge::plugin_invoke("telephony-sms", "reply_notif", &payload)
                });
            }
        }
        Action::SubmitShareLink => {
            let url = model.share_link.value.trim().to_owned();
            if !url.is_empty() {
                model.share_link.set_text("");
                spawn_bridge_task(
                    hwnd_raw,
                    tx.clone(),
                    Some(ui::t("Link sent to phone")),
                    move || bridge::share_url(&url, None),
                );
            }
        }
        Action::OpenExternal(url) => {
            let target = bridge::desktop_open_handoff(&url);
            if let Err(err) = bridge::open_external(&target) {
                model.set_notice_error(err);
            }
        }
        Action::CopyText(text) => match bridge::copy_to_clipboard(&text, false) {
            Ok(()) => model.set_notice_info(ui::t("Copied to clipboard")),
            Err(err) => model.set_notice_error(err),
        },
        Action::SetClipboardFilter(f) => {
            model.clipboard_filter = f;
            model.reset_scroll();
        }
        Action::RemoveClipboardItem(id) => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Removed clipboard entry")),
                move || bridge::remove_clipboard_item(&id),
            );
        }
        Action::TogglePlugin(id, enable) => {
            if let Some(plugin) = model.snap.plugins.iter_mut().find(|p| p.id == id) {
                plugin.enabled = enable;
            }
            let act = if enable { "enable" } else { "disable" };
            spawn_bridge_task(hwnd_raw, tx.clone(), None, move || {
                bridge::plugin_action(act, &id)
            });
        }
        Action::SetStudioTab(tab) => {
            model.studio_tab = tab;
        }
        Action::AudioStart => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Audio stream started")),
                || bridge::plugin_action("start", "audio-output"),
            );
        }
        Action::AudioStop => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Audio stream stopped")),
                || bridge::plugin_action("stop", "audio-output"),
            );
        }
        Action::MediaCommand(cmd) => {
            spawn_bridge_task(hwnd_raw, tx.clone(), None, move || match cmd {
                "vol_up" => bridge::plugin_invoke("remote-input", "volume", "up"),
                "vol_down" => bridge::plugin_invoke("remote-input", "volume", "down"),
                "mute" => bridge::plugin_invoke("remote-input", "volume", "mute"),
                other => bridge::plugin_invoke("remote-input", "media", other),
            });
        }
        Action::SnapPhoto => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Requested phone camera snap")),
                || bridge::plugin_invoke("virtual-webcam", "snap_photo", ""),
            );
        }
        Action::PhoneScreenshot => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Requested phone screenshot")),
                || bridge::plugin_invoke("remote-input", "phone_key", "screenshot"),
            );
        }
        Action::ToggleTorch => {
            spawn_bridge_task(hwnd_raw, tx.clone(), None, || {
                bridge::plugin_invoke("remote-input", "set_torch", "toggle")
            });
        }
        Action::SendPhoneType => {
            let text = model.phone_type_input.value.trim().to_owned();
            if !text.is_empty() {
                model.phone_type_input.set_text("");
                spawn_bridge_task(
                    hwnd_raw,
                    tx.clone(),
                    Some(ui::t("Sent text to phone")),
                    move || bridge::plugin_invoke("remote-input", "type_text", &text),
                );
            }
        }
        Action::DialPhone => {
            let num = model.dial_number.value.trim().to_owned();
            if !num.is_empty() {
                spawn_bridge_task(
                    hwnd_raw,
                    tx.clone(),
                    Some(ui::t("Dialing on phone...")),
                    move || bridge::plugin_invoke("telephony-sms", "dial", &num),
                );
            }
        }
        Action::SendSms => {
            let num = model.dial_number.value.trim().to_owned();
            let body = model.sms_body.value.trim().to_owned();
            if !num.is_empty() && !body.is_empty() {
                model.sms_body.set_text("");
                let payload = format!("{num}\n{body}");
                spawn_bridge_task(hwnd_raw, tx.clone(), Some(ui::t("SMS sent")), move || {
                    bridge::plugin_invoke("telephony-sms", "sms", &payload)
                });
            }
        }
        Action::StorageList(path) => {
            spawn_bridge_task(hwnd_raw, tx.clone(), None, move || {
                bridge::plugin_invoke("cloud-files", "list", &path)
            });
        }
        Action::StorageUp => {
            let cur = model.snap.remote_storage.current_path.trim_end_matches('/');
            let parent = match cur.rfind('/') {
                Some(idx) if idx > 0 => cur[..idx].to_owned(),
                _ => String::new(),
            };
            spawn_bridge_task(hwnd_raw, tx.clone(), None, move || {
                bridge::plugin_invoke("cloud-files", "list", &parent)
            });
        }
        Action::StoragePull(path) => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Downloading from phone...")),
                move || bridge::plugin_invoke("cloud-files", "pull", &path),
            );
        }
        Action::StorageCreateFolder => {
            let name = model.new_folder_input.value.trim().to_owned();
            if !name.is_empty() {
                let base = model.snap.remote_storage.current_path.trim_end_matches('/');
                let target = if base.is_empty() {
                    name
                } else {
                    format!("{}/{}", base, name)
                };
                model.new_folder_input.set_text("");
                spawn_bridge_task(
                    hwnd_raw,
                    tx.clone(),
                    Some(ui::t("Folder created")),
                    move || bridge::plugin_invoke("cloud-files", "mkdir", &target),
                );
            }
        }
        Action::GrantElevated => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Enhanced access grant finished")),
                bridge::elevated_grant,
            );
        }
        Action::ToggleWirelessAdb => {
            model.wireless_open = !model.wireless_open;
        }
        Action::WirelessAdbPair => {
            let ep = model.wireless_endpoint.value.trim().to_owned();
            let code = model.wireless_code.value.trim().to_owned();
            if !ep.is_empty() && !code.is_empty() {
                spawn_bridge_task(
                    hwnd_raw,
                    tx.clone(),
                    Some(ui::t("Wireless ADB paired")),
                    move || bridge::elevated_wireless_pair(&ep, &code),
                );
            }
        }
        Action::WirelessAdbConnect => {
            let ep = model.wireless_endpoint.value.trim().to_owned();
            if !ep.is_empty() {
                spawn_bridge_task(
                    hwnd_raw,
                    tx.clone(),
                    Some(ui::t("Wireless ADB connected")),
                    move || bridge::elevated_wireless_connect(&ep),
                );
            }
        }
        Action::StartPairing => {
            spawn_bridge_task(hwnd_raw, tx.clone(), Some(ui::t("Pairing started")), || {
                bridge::daemon_command(&["pair", "start"])
            });
        }
        Action::StopPairing => {
            spawn_bridge_task(hwnd_raw, tx.clone(), Some(ui::t("Pairing stopped")), || {
                bridge::daemon_command(&["pair", "cancel"])
            });
        }
        Action::StartRenamePeer(id, name) => {
            model.renaming_peer = Some(id);
            model.rename_input.set_text(name);
            model.focused = Some(FieldId::RenamePeer);
        }
        Action::CommitRenamePeer => {
            if let Some(id) = model.renaming_peer.take() {
                let name = model.rename_input.value.trim().to_owned();
                if !name.is_empty() {
                    spawn_bridge_task(
                        hwnd_raw,
                        tx.clone(),
                        Some(ui::t("Device renamed")),
                        move || bridge::rename_peer(&id, &name),
                    );
                }
            }
        }
        Action::CancelRenamePeer => {
            model.renaming_peer = None;
            if model.focused == Some(FieldId::RenamePeer) {
                model.focused = None;
            }
        }
        Action::UsbRefresh => {
            spawn_bridge_task(hwnd_raw, tx.clone(), None, bridge::usb_status);
        }
        Action::UsbSetup => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("USB tunnel enabled")),
                bridge::usb_setup,
            );
        }
        Action::UsbClear => {
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("USB tunnel cleared")),
                bridge::usb_clear,
            );
        }
        Action::SetTheme(theme) => {
            model.appearance = theme.clone();
            let _saved = bridge::save_theme_preference(&theme);
            let _icon = window_icon::update_appearance(&theme);
            outcome.material_changed = true;
            outcome.refresh_accent = true;
        }
        Action::SetMaterial(mat) => {
            model.material = mat;
            let _saved = bridge::save_material_preference(mat);
            outcome.material_changed = true;
        }
        Action::SetTransparency(val) => {
            let clamped = val.min(100);
            if model.transparency != clamped {
                model.transparency = clamped;
                let _saved = bridge::save_transparency_preference(clamped);
                outcome.material_changed = true;
            }
        }
        Action::SetLanguage(pref) => {
            model.language = pref.clone();
            model.lang = i18n::resolve_lang(&pref);
            i18n::set_active_lang(model.lang);
            let _saved = bridge::save_language_preference(&pref);
        }
        Action::ToggleAutostart => {
            model.autostart = !model.autostart;
            model.recompute_settings_dirty();
        }
        Action::ToggleExplorer => {
            model.explorer = !model.explorer;
            model.recompute_settings_dirty();
        }
        Action::ToggleTrayIcon => {
            model.tray_icon = !model.tray_icon;
            model.recompute_settings_dirty();
        }
        Action::ToggleAutoCopyOtp => {
            model.auto_copy_otp = !model.auto_copy_otp;
            model.recompute_settings_dirty();
        }
        Action::ToggleClipboardFiles => {
            model.clipboard_files = !model.clipboard_files;
            model.recompute_settings_dirty();
        }
        Action::ToggleImagePreviewToasts => {
            model.image_preview_toasts = !model.image_preview_toasts;
            model.recompute_settings_dirty();
        }
        Action::ToggleLocalSend => {
            model.localsend_enabled = !model.localsend_enabled;
            model.recompute_settings_dirty();
        }
        Action::BrowseReceiveDir => {
            let tx_c = tx.clone();
            std::thread::spawn(move || {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    notify_ui(
                        hwnd_raw,
                        &tx_c,
                        WorkerMessage::ReceiveDirPicked(dir.to_string_lossy().into_owned()),
                    );
                }
            });
        }
        Action::SetRelayMode(mode) => {
            model.relay_mode = mode;
            model.recompute_settings_dirty();
        }
        Action::SetProxyMode(mode) => {
            model.proxy_mode = mode;
            model.recompute_settings_dirty();
        }
        Action::SaveSettings => {
            let next: Settings = model.build_settings_draft();
            let prev_autostart = model.snap.settings.autostart;
            let prev_explorer = model.snap.settings.explorer;
            window_chrome::set_tray_resident(next.tray_icon);
            model.settings_dirty = false;
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Settings saved")),
                move || {
                    let want_autostart = next.autostart;
                    let want_explorer = next.explorer;
                    bridge::save_settings(next)?;
                    if want_autostart != prev_autostart {
                        let action = if want_autostart { "install" } else { "remove" };
                        bridge::daemon_command(&["autostart", action])?;
                    }
                    if want_explorer != prev_explorer {
                        let action = if want_explorer { "install" } else { "remove" };
                        bridge::daemon_command(&["explorer", action])?;
                    }
                    Ok(())
                },
            );
        }
        Action::ResetSettings => {
            model.sync_settings_from_snap();
            model.set_notice_info(ui::t("Reverted unsaved changes"));
        }
        Action::RunDoctor => {
            model.doctor_open = true;
            model.set_notice_progress(ui::t("Running diagnostics..."));
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Diagnostics complete")),
                bridge::run_doctor,
            );
        }
        Action::CheckUpdates => {
            model.set_notice_progress(ui::t("Checking for updates..."));
            spawn_bridge_task(
                hwnd_raw,
                tx.clone(),
                Some(ui::t("Update check complete")),
                bridge::check_updates,
            );
        }
        Action::FocusField(id) => {
            model.focused = Some(id);
        }
        Action::AnswerCall => {
            spawn_bridge_task(hwnd_raw, tx.clone(), Some(ui::t("Answered call")), || {
                bridge::plugin_invoke("telephony-sms", "answer_call", "")
            });
        }
        Action::RejectCall => {
            spawn_bridge_task(hwnd_raw, tx.clone(), Some(ui::t("Declined call")), || {
                bridge::plugin_invoke("telephony-sms", "decline_call", "")
            });
        }
    }
    if outcome.material_changed {
        model.backdrop_active =
            window_material::apply(model.material, &model.appearance, model.transparency);
    }
    outcome
}

fn dispatch_palette_action(
    model: &mut Model,
    pa: PaletteAction,
    hwnd_raw: isize,
    tx: &Sender<WorkerMessage>,
) {
    match pa {
        PaletteAction::Navigate(key) => {
            if let Some(p) = Page::from_key(key) {
                model.page = p;
                model.reset_scroll();
            }
        }
        PaletteAction::OpenStudio(key) => {
            model.page = Page::Extensions;
            if let Some(tab) = StudioTab::from_key(key) {
                model.studio_tab = tab;
            }
        }
        PaletteAction::StartAudioOutput => {
            dispatch(model, Action::AudioStart, hwnd_raw, tx);
        }
        PaletteAction::StopAudioOutput => {
            dispatch(model, Action::AudioStop, hwnd_raw, tx);
        }
        PaletteAction::SendFile => {
            dispatch(model, Action::SendFile, hwnd_raw, tx);
        }
        PaletteAction::SendFolder => {
            dispatch(model, Action::SendFolder, hwnd_raw, tx);
        }
        PaletteAction::RingPhone => {
            dispatch(model, Action::RingPhone(None, false), hwnd_raw, tx);
        }
        PaletteAction::StopRingPhone => {
            dispatch(model, Action::RingPhone(None, true), hwnd_raw, tx);
        }
        PaletteAction::GrantElevated => {
            model.page = Page::Extensions;
            model.studio_tab = StudioTab::Elevated;
            dispatch(model, Action::GrantElevated, hwnd_raw, tx);
        }
        PaletteAction::OpenReceivedFolder => {
            dispatch(model, Action::OpenReceivedFolder, hwnd_raw, tx);
        }
        PaletteAction::ToggleConnection => {
            dispatch(model, Action::ToggleConnection, hwnd_raw, tx);
        }
        PaletteAction::RunDoctor => {
            model.page = Page::Settings;
            dispatch(model, Action::RunDoctor, hwnd_raw, tx);
        }
        PaletteAction::CheckUpdates => {
            model.page = Page::About;
            dispatch(model, Action::CheckUpdates, hwnd_raw, tx);
        }
        PaletteAction::SnapPhoto => {
            dispatch(model, Action::SnapPhoto, hwnd_raw, tx);
        }
        PaletteAction::PhoneScreenshot => {
            dispatch(model, Action::PhoneScreenshot, hwnd_raw, tx);
        }
        PaletteAction::MediaCommand(cmd) => {
            dispatch(model, Action::MediaCommand(cmd), hwnd_raw, tx);
        }
        PaletteAction::OpenUrl(url) => {
            dispatch(model, Action::OpenExternal(url), hwnd_raw, tx);
        }
    }
}
