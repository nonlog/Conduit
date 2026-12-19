#![cfg_attr(windows, windows_subsystem = "windows")]

mod bridge;
mod i18n;
mod icons;
mod notices;
mod notification_time;
mod pairing_qr;
mod smooth_scroll;
mod surfaces;
mod window_chrome;
#[cfg(windows)]
mod window_icon;
mod window_material;

use notices::{Kind as NoticeKind, Notice};
use notify::{RecursiveMode, Watcher};
use rune::tok::{self, Theme, type_};
use rune::{
    App, AppHandle, AppSpec, Color, Cx, Edge, El, Icon, Image, ImageCache, Key, KeyEvent,
    ScrollSpec, Shadow, SurfaceFit, TextEdit, Transition, Tx, Waker, col, el, icon, row,
    text_input,
};

fn text(label: impl Into<String>) -> El {
    let raw = label.into();
    if i18n::active_lang() == i18n::Lang::En {
        rune::text(raw)
    } else {
        rune::text(i18n::translate_active(&raw).into_owned())
    }
}
#[cfg(test)]
use rune::{Env, Runtime};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::OnceLock;
use surfaces::{ClipboardFilter, PaletteAction};

const PREVIEW_TITLE: &str = "Conduit";
const STABLE_TITLE: &str = "Conduit";
const LAUNCH_NOTICE_PREFIX: &str = "rune-launch-error-";
static HANDLE: OnceLock<AppHandle<Ui>> = OnceLock::new();

fn stable_executable() -> bool {
    std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(|path| path.file_name())
        .is_some_and(|name| {
            name.to_string_lossy()
                .eq_ignore_ascii_case("conduit-rune.exe")
        })
}

fn window_title() -> &'static str {
    if stable_executable() {
        STABLE_TITLE
    } else {
        PREVIEW_TITLE
    }
}

fn send_error_from_args(args: &[String]) -> Option<String> {
    if args.len() != 3 || args[1] != "--send-error" {
        return None;
    }
    let message: String = args[2]
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .take(1024)
        .collect();
    let message = message.trim();
    (!message.is_empty()).then(|| message.to_owned())
}

fn launch_error() -> Option<String> {
    let args = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    send_error_from_args(&args)
}

fn write_launch_notice(message: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};
    let dir = bridge::data_dir();
    std::fs::create_dir_all(&dir)?;
    let unique = format!(
        "{}{}-{}",
        LAUNCH_NOTICE_PREFIX,
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let part = dir.join(format!("{unique}.part"));
    let destination = dir.join(format!("{unique}.txt"));
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&part)?;
        file.write_all(message.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&part, &destination)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(part);
    }
    result
}

fn take_launch_notices() -> Vec<String> {
    let mut notices = Vec::new();
    let Ok(files) = std::fs::read_dir(bridge::data_dir()) else {
        return notices;
    };
    for entry in files.flatten().take(64) {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.starts_with(LAUNCH_NOTICE_PREFIX) || !name.ends_with(".txt") {
            continue;
        }
        if entry
            .metadata()
            .is_ok_and(|metadata| metadata.len() <= 4096)
            && let Ok(message) = std::fs::read_to_string(entry.path())
            && let Some(safe) =
                send_error_from_args(&["Conduit".into(), "--send-error".into(), message])
        {
            notices.push(safe);
        }
        let _ = std::fs::remove_file(entry.path());
        if notices.len() >= 8 {
            break;
        }
    }
    notices
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Overview,
    Transfers,
    Notifications,
    Links,
    Clipboard,
    Extensions,
    Pairing,
    Settings,
    About,
}

impl Page {
    #[cfg(test)]
    const ALL: [Page; 9] = [
        Page::Overview,
        Page::Transfers,
        Page::Notifications,
        Page::Links,
        Page::Clipboard,
        Page::Extensions,
        Page::Pairing,
        Page::Settings,
        Page::About,
    ];

    fn name(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Transfers => "Transfers",
            Page::Notifications => "Notifications",
            Page::Links => "Shared links",
            Page::Clipboard => "Clipboard",
            Page::Extensions => "Extensions",
            Page::Pairing => "Pairing",
            Page::Settings => "Settings",
            Page::About => "About",
        }
    }

    fn glyph(self) -> &'static Icon {
        match self {
            Page::Overview => &icons::HOME,
            Page::Transfers => &icons::TRANSFER,
            Page::Notifications => &icons::BELL,
            Page::Links => &icons::LINK,
            Page::Clipboard => &icons::COPY,
            Page::Extensions => &icons::BLOCKS,
            Page::Pairing => &icons::QR_CODE,
            Page::Settings => &icons::SETTINGS,
            Page::About => &icons::INFO,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum StudioTab {
    #[default]
    AudioOutput,
    CameraSnap,
    InputMedia,
    MessagesCalls,
    PhoneStorage,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum TransferFilter {
    #[default]
    All,
    Active,
    Completed,
    Failed,
}
impl TransferFilter {
    fn accepts(self, transfer: &bridge::Transfer) -> bool {
        match self {
            Self::All => true,
            Self::Active => !transfer.terminal,
            Self::Completed => transfer.state == "completed",
            Self::Failed => transfer.state == "failed",
        }
    }
}

struct Ui {
    page: Page,
    /// `None` follows the window width; `Some` is the sidebar state the user chose.
    sidebar_collapsed: Option<bool>,
    snap: bridge::Snapshot,
    image_cache: Option<ImageCache>,
    wallpaper: Option<Image>,
    notification_icons: BTreeMap<String, (bridge::IconStamp, Image)>,
    expanded_notification: Option<String>,
    group_notifications_by_app: bool,
    collapsed_notification_apps: BTreeSet<String>,
    can_undo_notifications: bool,
    pairing_qr: Option<Image>,
    pairing_qr_code: String,
    search: TextEdit,
    transfer_filter: TransferFilter,
    appearance: String,
    language: String,
    lang: i18n::Lang,
    material: window_material::Material,
    backdrop_active: bool,
    transparency: u8,
    motion_allowed: bool,
    wheel_scroll: smooth_scroll::SmoothScroll,
    relays: TextEdit,
    relay_mode: String,
    notification_retention: TextEdit,
    manual_proxy: TextEdit,
    receive_dir: TextEdit,
    share_link: TextEdit,
    proxy_mode: String,
    tray_icon: bool,
    auto_copy_otp: bool,
    clipboard_files: bool,
    localsend_enabled: bool,
    settings_dirty: bool,
    confirm: Option<String>,
    notice: Option<Notice>,
    notice_generation: u64,
    busy: bool,
    link_busy: bool,
    drop_over: bool,
    palette_open: bool,
    palette_query: TextEdit,
    clipboard_filter: ClipboardFilter,
    renaming_peer: Option<String>,
    rename_input: TextEdit,
    last_peer_name_click: Option<(String, std::time::Instant)>,
    ringing_peers: BTreeMap<String, std::time::Instant>,
    doctor_open: bool,
    wireless_open: bool,
    wireless_endpoint: TextEdit,
    wireless_code: TextEdit,
    dial_number: TextEdit,
    sms_body: TextEdit,
    studio_tab: StudioTab,
    phone_type_input: TextEdit,
    notif_reply_input: TextEdit,
    new_folder_input: TextEdit,
}

impl Ui {
    fn init() -> Self {
        let snap = bridge::snapshot();
        window_chrome::set_tray_resident(snap.settings.tray_icon);
        let notice = launch_error().or_else(|| take_launch_notices().pop());
        #[cfg(test)]
        let (language, lang) = ("en".to_owned(), i18n::Lang::En);
        #[cfg(not(test))]
        let (language, lang) = {
            let pref = bridge::language_preference();
            let resolved = i18n::resolve_lang(&pref);
            (pref, resolved)
        };
        Ui {
            page: if notice.is_some() {
                Page::Transfers
            } else {
                Page::Overview
            },
            sidebar_collapsed: None,
            search: TextEdit::new(""),
            transfer_filter: TransferFilter::All,
            appearance: bridge::theme_preference(),
            language,
            lang,
            material: bridge::material_preference(),
            backdrop_active: false,
            transparency: bridge::transparency_preference(),
            motion_allowed: window_material::animations_enabled(),
            wheel_scroll: smooth_scroll::SmoothScroll::default(),
            image_cache: None,
            wallpaper: None,
            notification_icons: BTreeMap::new(),
            expanded_notification: None,
            group_notifications_by_app: false,
            collapsed_notification_apps: BTreeSet::new(),
            can_undo_notifications: false,
            pairing_qr: None,
            pairing_qr_code: String::new(),
            relays: TextEdit::new(snap.settings.relays.join("\n")),
            relay_mode: snap.settings.relay_mode.clone(),
            notification_retention: TextEdit::new(
                snap.settings.notification_retention_days.to_string(),
            ),
            manual_proxy: TextEdit::new(snap.settings.manual_proxy.clone()),
            receive_dir: TextEdit::new(snap.settings.receive_dir.clone()),
            share_link: TextEdit::new(""),
            proxy_mode: snap.settings.proxy_mode.clone(),
            tray_icon: snap.settings.tray_icon,
            auto_copy_otp: snap.settings.auto_copy_otp,
            clipboard_files: snap.settings.clipboard_files,
            localsend_enabled: snap.settings.localsend_enabled,
            snap,
            settings_dirty: false,
            confirm: None,
            notice: notice.map(Notice::error),
            notice_generation: 0,
            busy: false,
            link_busy: false,
            drop_over: false,
            palette_open: false,
            palette_query: TextEdit::new(""),
            clipboard_filter: ClipboardFilter::All,
            renaming_peer: None,
            rename_input: TextEdit::new(""),
            last_peer_name_click: None,
            ringing_peers: BTreeMap::new(),
            doctor_open: false,
            wireless_open: false,
            wireless_endpoint: TextEdit::new(""),
            wireless_code: TextEdit::new(""),
            dial_number: TextEdit::new(""),
            sms_body: TextEdit::new(""),
            studio_tab: StudioTab::AudioOutput,
            phone_type_input: TextEdit::new(""),
            notif_reply_input: TextEdit::new(""),
            new_folder_input: TextEdit::new(""),
        }
    }

    fn parsed_relays(&self) -> Vec<String> {
        self.relays
            .text
            .split([';', '\r', '\n', ','])
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect()
    }

    fn has_unsaved_settings(&self) -> bool {
        let saved = &self.snap.settings;
        self.relay_mode != saved.relay_mode
            || (self.relay_mode == "custom" && self.parsed_relays() != saved.relays)
            || self.notification_retention.text.trim().parse::<u32>().ok()
                != Some(saved.notification_retention_days)
            || self.proxy_mode != saved.proxy_mode
            || (self.proxy_mode == "manual"
                && self.manual_proxy.text.trim() != saved.manual_proxy.trim())
            || self.receive_dir.text.trim() != saved.receive_dir.trim()
            || self.tray_icon != saved.tray_icon
            || self.auto_copy_otp != saved.auto_copy_otp
            || self.clipboard_files != saved.clipboard_files
            || self.localsend_enabled != saved.localsend_enabled
    }

    fn discard_settings_changes(&mut self) {
        self.relays
            .replace_text(self.snap.settings.relays.join("\n"));
        self.relay_mode = self.snap.settings.relay_mode.clone();
        self.notification_retention
            .replace_text(self.snap.settings.notification_retention_days.to_string());
        self.manual_proxy
            .replace_text(self.snap.settings.manual_proxy.clone());
        self.receive_dir
            .replace_text(self.snap.settings.receive_dir.clone());
        self.proxy_mode = self.snap.settings.proxy_mode.clone();
        self.tray_icon = self.snap.settings.tray_icon;
        self.auto_copy_otp = self.snap.settings.auto_copy_otp;
        self.clipboard_files = self.snap.settings.clipboard_files;
        self.localsend_enabled = self.snap.settings.localsend_enabled;
        self.settings_dirty = false;
    }

    fn sync(&mut self, next: bridge::Snapshot) {
        let icons_changed = self.snap.notifications != next.notifications
            || self.snap.phone_apps != next.phone_apps;
        let pairing_finished = self.snap.pairing.active
            && !next.pairing.active
            && next.pairing.paired
            && next.connection.linked;
        if !self.settings_dirty && !self.has_unsaved_settings() {
            self.relays.replace_text(next.settings.relays.join("\n"));
            self.relay_mode = next.settings.relay_mode.clone();
            self.notification_retention
                .replace_text(next.settings.notification_retention_days.to_string());
            self.manual_proxy
                .replace_text(next.settings.manual_proxy.clone());
            self.receive_dir
                .replace_text(next.settings.receive_dir.clone());
            self.proxy_mode = next.settings.proxy_mode.clone();
            self.tray_icon = next.settings.tray_icon;
            self.auto_copy_otp = next.settings.auto_copy_otp;
            self.clipboard_files = next.settings.clipboard_files;
            self.localsend_enabled = next.settings.localsend_enabled;
            window_chrome::set_tray_resident(self.tray_icon);
        }
        self.snap = next;
        self.refresh_pairing_qr();
        if icons_changed {
            self.refresh_notification_icons();
        }
        if pairing_finished && self.notice.as_ref().is_some_and(|notice| notice.pairing) {
            self.show_notice("Phone paired", NoticeKind::Success);
            self.refresh_wallpaper();
        }
    }

    /// The code is short lived. Cache one bitmap per active code, never use a
    /// browser, web service or periodic background renderer.
    fn refresh_pairing_qr(&mut self) {
        let code = if self.snap.pairing.active {
            self.snap.pairing.code.clone()
        } else {
            String::new()
        };
        if !pairing_qr::needs_refresh(&self.pairing_qr_code, &code, self.pairing_qr.is_some()) {
            return;
        }
        self.pairing_qr_code = code.clone();
        self.pairing_qr = if code.is_empty() {
            None
        } else {
            self.image_cache.as_ref().and_then(|cache| {
                pairing_qr::png_for_code(&code)
                    .ok()
                    .map(|bytes| cache.load(bytes))
            })
        };
    }

    fn refresh_wallpaper(&mut self) {
        if let Some(cache) = &self.image_cache {
            self.wallpaper = bridge::wallpaper_bytes().map(|bytes| cache.load(bytes));
        }
    }

    fn refresh_notification_icons(&mut self) {
        let Some(cache) = &self.image_cache else {
            return;
        };
        let packages: BTreeSet<_> = self
            .snap
            .notifications
            .iter()
            .map(|notification| notification.package.clone())
            .chain(self.snap.phone_apps.iter().map(|app| app.package.clone()))
            .filter(|package| !package.is_empty())
            .collect();
        self.notification_icons
            .retain(|package, _| packages.contains(package));
        for package in packages {
            let Some(stamp) = bridge::notification_icon_stamp(&package) else {
                continue;
            };
            if self
                .notification_icons
                .get(&package)
                .is_some_and(|(old, _)| old == &stamp)
            {
                continue;
            }
            if let Some(bytes) = bridge::notification_icon_bytes(&package) {
                self.notification_icons
                    .insert(package, (stamp, cache.load(bytes)));
            }
        }
    }

    fn show_notice(&mut self, message: impl Into<String>, kind: NoticeKind) -> u64 {
        self.notice_generation = self.notice_generation.wrapping_add(1);
        self.notice = Some(Notice::new(message, kind));
        self.can_undo_notifications = false;
        self.notice_generation
    }

    fn dismiss_notice(&mut self) {
        self.notice_generation = self.notice_generation.wrapping_add(1);
        self.notice = None;
        self.can_undo_notifications = false;
    }

    fn complete_notice(&mut self, ticket: u64, result: Result<(), String>, success: &str) {
        if self.notice_generation != ticket {
            return;
        }
        match result {
            Ok(()) => {
                self.show_notice(success, NoticeKind::Success);
            }
            Err(error) => {
                self.show_notice(error, NoticeKind::Error);
            }
        }
    }

    fn set_transparency(&mut self, percent: u8, persist: bool) {
        self.transparency = percent.min(100);
        if self.material == window_material::Material::Acrylic {
            self.backdrop_active =
                window_material::apply(self.material, &self.appearance, self.transparency);
        }
        if persist && let Err(error) = bridge::save_transparency_preference(self.transparency) {
            self.show_notice(error, NoticeKind::Error);
        }
    }

    fn operation(
        &mut self,
        message: &'static str,
        task: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        self.operation_as(message, notices::completion_message(message), task);
    }

    fn operation_as(
        &mut self,
        message: &'static str,
        success: &'static str,
        task: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        // Avoid racing two destructive settings/pairing operations while the
        // daemon still owns the underlying state.
        if self.busy {
            return;
        }
        self.busy = true;
        let ticket = self.show_notice(format!("{message}…"), NoticeKind::Progress);
        if let Some(notice) = &mut self.notice {
            notice.pairing = message == "Starting pairing";
        }
        let handle = HANDLE.get().cloned();
        std::thread::spawn(move || {
            let result = task();
            let next = bridge::snapshot();
            if let Some(handle) = handle {
                handle.update(move |ui, _| {
                    ui.sync(next);
                    ui.busy = false;
                    if result.is_ok()
                        && message == "Opening file picker"
                        && ui.notice_generation == ticket
                    {
                        ui.dismiss_notice();
                    } else {
                        let succeeded = result.is_ok();
                        ui.complete_notice(ticket, result, success);
                        if succeeded
                            && matches!(
                                message,
                                "Clearing notifications" | "Dismissing notification"
                            )
                        {
                            ui.can_undo_notifications = true;
                        }
                        if message == "Starting pairing"
                            && let Some(notice) = &mut ui.notice
                        {
                            notice.pairing = true;
                        }
                    }
                });
            }
        });
    }

    fn operation_direct(
        &mut self,
        success: &'static str,
        task: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        let handle = HANDLE.get().cloned();
        std::thread::spawn(move || {
            let result = task();
            let next = bridge::snapshot();
            if let Some(handle) = handle {
                handle.update(move |ui, _| {
                    ui.sync(next);
                    ui.busy = false;
                    match result {
                        Ok(()) => {
                            ui.show_notice(success, NoticeKind::Success);
                        }
                        Err(error) => {
                            ui.show_notice(error, NoticeKind::Error);
                        }
                    }
                });
            }
        });
    }

    fn navigate(&mut self, page: Page) {
        if self.page != page {
            self.search.replace_text("");
            self.wheel_scroll.reset();
            self.dismiss_notice();
            self.expanded_notification = None;
        }
        self.page = page;
        self.confirm = None;
    }

    fn set_material(&mut self, material: window_material::Material) {
        match bridge::save_material_preference(material) {
            Ok(()) => {
                self.material = material;
                self.backdrop_active =
                    window_material::apply(material, &self.appearance, self.transparency);
            }
            Err(error) => {
                self.show_notice(error, NoticeKind::Error);
            }
        }
    }

    fn set_language(&mut self, pref: &str) {
        match bridge::save_language_preference(pref) {
            Ok(()) => {
                self.language = pref.to_owned();
                self.lang = i18n::resolve_lang(pref);
            }
            Err(error) => {
                self.show_notice(error, NoticeKind::Error);
            }
        }
    }

    fn save_settings(&mut self) {
        if self.busy {
            return;
        }
        let Ok(retention) = self.notification_retention.text.trim().parse::<u32>() else {
            self.show_notice(
                "Enter notification retention as a whole number of days (0 to 3650)",
                NoticeKind::Error,
            );
            return;
        };
        if retention > 3650 {
            self.show_notice(
                "Notification retention must be between 0 and 3650 days",
                NoticeKind::Error,
            );
            return;
        }
        let settings = bridge::Settings {
            relays: self.parsed_relays(),
            relay_mode: self.relay_mode.clone(),
            notification_retention_days: retention,
            proxy_mode: self.proxy_mode.clone(),
            manual_proxy: self.manual_proxy.text.clone(),
            receive_dir: self.receive_dir.text.clone(),
            tray_icon: self.tray_icon,
            auto_copy_otp: self.auto_copy_otp,
            clipboard_files: self.clipboard_files,
            localsend_enabled: self.localsend_enabled,
            ..self.snap.settings.clone()
        };
        self.busy = true;
        let ticket = self.show_notice("Saving settings…", NoticeKind::Progress);
        let handle = HANDLE.get().cloned();
        std::thread::spawn(move || {
            let result = bridge::save_settings(settings);
            let next = bridge::snapshot();
            if let Some(handle) = handle {
                handle.update(move |ui, _| {
                    // On failure the editor must retain unsaved values instead
                    // of snapping back to the daemon's old config on its next
                    // file notification.
                    ui.sync(next);
                    if result.is_ok() {
                        ui.discard_settings_changes();
                        window_chrome::set_tray_resident(ui.tray_icon);
                    }
                    ui.busy = false;
                    ui.complete_notice(ticket, result, "Settings saved");
                });
            }
        });
    }

    fn open_picker(&mut self) {
        self.open_picker_for(None);
    }

    fn open_folder_picker(&mut self) {
        self.open_folder_picker_for(None);
    }

    fn open_folder_picker_for(&mut self, peer_id: Option<&str>) {
        if let Some(id) = peer_id
            && self
                .snap
                .peers
                .iter()
                .find(|peer| peer.id == id)
                .is_some_and(|peer| peer.state != "connected")
        {
            self.show_notice(
                "Connect to this device before sending folders.",
                NoticeKind::Error,
            );
            return;
        }
        let peer_id = peer_id.map(str::to_owned);
        let handle = HANDLE.get().cloned();
        self.operation("Opening folder picker", move || {
            let Some(path) = rfd::FileDialog::new()
                .set_title("Send a folder")
                .pick_folder()
            else {
                return Ok(());
            };
            bridge::send_file_to_with_result(&path, peer_id.as_deref(), move |outcome| {
                let next = bridge::snapshot();
                if let Some(handle) = handle {
                    handle.update(move |ui, _| {
                        ui.sync(next);
                        match outcome {
                            Ok(message) => ui.show_notice(&message, NoticeKind::Success),
                            Err(error) => ui.show_notice(&error, NoticeKind::Error),
                        };
                    });
                }
            })
        });
    }

    /// Naming a computer is the only send path that bypasses the selected device.
    fn open_picker_for(&mut self, peer_id: Option<&str>) {
        if let Some(id) = peer_id
            && self
                .snap
                .peers
                .iter()
                .find(|peer| peer.id == id)
                .is_some_and(|peer| peer.state != "connected")
        {
            self.show_notice(
                "Connect to this device before sending files.",
                NoticeKind::Error,
            );
            return;
        }
        let peer_id = peer_id.map(str::to_owned);
        let handle = HANDLE.get().cloned();
        self.operation("Opening file picker", move || {
            let Some(path) = rfd::FileDialog::new().set_title("Send a file").pick_file() else {
                return Ok(());
            };
            bridge::send_file_to_with_result(&path, peer_id.as_deref(), move |outcome| {
                let next = bridge::snapshot();
                if let Some(handle) = handle {
                    handle.update(move |ui, _| {
                        ui.sync(next);
                        match outcome {
                            Ok(message) => ui.show_notice(&message, NoticeKind::Success),
                            Err(error) => ui.show_notice(&error, NoticeKind::Error),
                        };
                    });
                }
            })
        });
    }

    fn peer_command(&mut self, action: &'static str, id: String) {
        let success = match action {
            "select" => "Active device switched",
            "connect" => "Computer connection enabled",
            "notifications-on" => "Notifications enabled",
            "notifications-off" => "Notifications muted",
            _ => "Computer disconnected",
        };
        self.operation_direct(success, move || {
            bridge::daemon_command(&["peer", action, &id]).map(|_| ())
        });
    }

    fn send_shared_link(&mut self) {
        if self.busy {
            return;
        }
        let url = self.share_link.text.trim().to_owned();
        self.busy = true;
        let ticket = self.show_notice("Sharing link…", NoticeKind::Progress);
        let handle = HANDLE.get().cloned();
        std::thread::spawn(move || {
            let result = bridge::share_url(&url, None);
            let next = bridge::snapshot();
            if let Some(handle) = handle {
                handle.update(move |ui, _| {
                    ui.busy = false;
                    // A rejected address stays in the field so it can be fixed.
                    if result.is_ok() {
                        ui.share_link.replace_text("");
                    }
                    ui.sync(next);
                    ui.complete_notice(ticket, result, "Link sent");
                });
            }
        });
    }

    fn cancel_transfer(&mut self, id: String) {
        let ticket = self.show_notice("Cancelling transfer…", NoticeKind::Progress);
        let handle = HANDLE.get().cloned();
        std::thread::spawn(move || {
            let result = bridge::cancel_transfer(&id);
            let next = bridge::snapshot();
            if let Some(handle) = handle {
                handle.update(move |ui, _| {
                    ui.sync(next);
                    ui.complete_notice(ticket, result, "Transfer cancellation requested");
                });
            }
        });
    }

    fn pause_transfer(&mut self, id: String) {
        let ticket = self.show_notice("Pausing transfer…", NoticeKind::Progress);
        let handle = HANDLE.get().cloned();
        std::thread::spawn(move || {
            let result = bridge::pause_transfer(&id);
            let next = bridge::snapshot();
            if let Some(handle) = handle {
                handle.update(move |ui, _| {
                    ui.sync(next);
                    ui.complete_notice(ticket, result, "Transfer paused");
                });
            }
        });
    }

    fn resume_transfer(&mut self, id: String) {
        let ticket = self.show_notice("Resuming transfer…", NoticeKind::Progress);
        let handle = HANDLE.get().cloned();
        std::thread::spawn(move || {
            let result = bridge::resume_transfer(&id);
            let next = bridge::snapshot();
            if let Some(handle) = handle {
                handle.update(move |ui, _| {
                    ui.sync(next);
                    ui.complete_notice(ticket, result, "Transfer resumed");
                });
            }
        });
    }

    fn clear_offline_queue(&mut self) {
        self.operation_as(
            "Clearing offline queue",
            "Offline queue cleared",
            bridge::clear_offline_queue,
        );
    }

    fn remove_offline_item(&mut self, id: String) {
        self.operation_as("Removing queued item", "Queued item removed", move || {
            bridge::remove_offline_item(&id)
        });
    }

    fn send_localsend(&mut self, target: String) {
        self.operation_as(
            "Sending via LocalSend",
            "File sent via LocalSend",
            move || {
                let Some(path) = rfd::FileDialog::new()
                    .set_title("Send a file via LocalSend")
                    .pick_file()
                else {
                    return Ok(());
                };
                bridge::send_localsend_file(&target, &path)
            },
        );
    }

    fn run_doctor(&mut self) {
        self.doctor_open = true;
        self.operation_as(
            "Running Connection Doctor",
            "Connection Doctor finished",
            || bridge::run_doctor(),
        );
    }

    fn refresh_usb_adb(&mut self) {
        self.operation_as("Checking USB cable", "USB cable status refreshed", || {
            bridge::usb_status()
        });
    }

    fn setup_usb_tunnel(&mut self) {
        self.operation_as("Setting up USB cable link", "USB cable link ready", || {
            bridge::usb_setup()
        });
    }

    fn clear_usb_tunnel(&mut self) {
        self.operation_direct("USB cable link disconnected", || bridge::usb_clear());
    }

    fn check_updates(&mut self) {
        self.operation_as("Checking GitHub Releases", "Update check completed", || {
            bridge::check_updates()
        });
    }

    fn open_release_url(&mut self, url: String) {
        if !url.starts_with("https://github.com/nonlog/Conduit/releases/") {
            self.show_notice("Ignored untrusted release URL", NoticeKind::Error);
            return;
        }
        if let Err(err) = bridge::open_external(&url) {
            self.show_notice(err, NoticeKind::Error);
        }
    }

    fn toggle_connection(&mut self) {
        if self.link_busy {
            return;
        }
        let enable = self.snap.connection.paused;
        self.link_busy = true;
        let handle = HANDLE.get().cloned();
        std::thread::spawn(move || {
            let result =
                bridge::daemon_command(&["link", if enable { "connect" } else { "disconnect" }]);
            let next = bridge::snapshot();
            if let Some(handle) = handle {
                handle.update(move |ui, _| {
                    ui.link_busy = false;
                    ui.sync(next);
                    let success = if enable {
                        "Connection enabled; waiting for your phone"
                    } else {
                        "Disconnected. Pairing is preserved; connect to resume."
                    };
                    match result {
                        Ok(_) => {
                            ui.show_notice(success, NoticeKind::Success);
                        }
                        Err(error) => {
                            ui.show_notice(error, NoticeKind::Error);
                        }
                    }
                });
            }
        });
    }

    fn pick_receive_dir(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        let handle = HANDLE.get().cloned();
        std::thread::spawn(move || {
            let chosen = rfd::FileDialog::new()
                .set_title("Choose a folder for received files")
                .pick_folder();
            if let Some(handle) = handle {
                handle.update(move |ui, _| {
                    ui.busy = false;
                    if let Some(path) = chosen {
                        ui.receive_dir
                            .replace_text(path.to_string_lossy().into_owned());
                        ui.save_settings();
                    }
                });
            }
        });
    }

    fn send_dropped(&mut self, files: &[PathBuf]) {
        let files = files.to_vec();
        if files.is_empty() {
            return;
        }
        self.navigate(Page::Transfers);
        self.operation("Queueing files", move || {
            let mut failures = Vec::new();
            for path in files {
                let handle = HANDLE.get().cloned();
                if let Err(error) = bridge::send_file_to_with_result(&path, None, move |outcome| {
                    let next = bridge::snapshot();
                    if let Some(handle) = handle {
                        handle.update(move |ui, _| {
                            ui.sync(next);
                            match outcome {
                                Ok(message) => ui.show_notice(&message, NoticeKind::Success),
                                Err(error) => ui.show_notice(&error, NoticeKind::Error),
                            };
                        });
                    }
                }) {
                    failures.push(error);
                }
            }
            if failures.is_empty() {
                Ok(())
            } else {
                Err(failures.join("; "))
            }
        });
    }

    fn toggle_palette(&mut self) {
        self.palette_open = !self.palette_open;
        if self.palette_open {
            self.palette_query.replace_text("");
        }
    }

    fn selected_phone_id(&self) -> Option<String> {
        self.snap
            .peers
            .iter()
            .find(|p| p.kind == "phone" && p.selected)
            .or_else(|| self.snap.peers.iter().find(|p| p.kind == "phone"))
            .map(|p| p.id.clone())
    }

    fn is_peer_ringing(&self, id: &str) -> bool {
        self.ringing_peers
            .get(id)
            .is_some_and(|started| started.elapsed() < std::time::Duration::from_secs(16))
    }

    fn select_peer_from_card(&mut self, id: String, already_selected: bool) {
        self.last_peer_name_click = None;
        if self.renaming_peer.is_some() {
            self.renaming_peer = None;
        }
        if !already_selected {
            self.peer_command("select", id);
        }
    }

    fn handle_peer_name_click(&mut self, id: String, current_name: String) {
        let now = std::time::Instant::now();
        let is_double = self
            .last_peer_name_click
            .as_ref()
            .is_some_and(|(prev_id, at)| {
                prev_id == &id && now.duration_since(*at) <= std::time::Duration::from_millis(420)
            });
        if is_double {
            self.last_peer_name_click = None;
            self.renaming_peer = Some(id);
            self.rename_input.replace_text(current_name);
        } else {
            self.last_peer_name_click = Some((id, now));
        }
    }

    fn ring_phone(&mut self, to: Option<String>, stop: bool) {
        let now = std::time::Instant::now();
        self.ringing_peers
            .retain(|_, started| now.duration_since(*started) < std::time::Duration::from_secs(16));
        if let Some(ref target) = to {
            if stop {
                self.ringing_peers.remove(target);
            } else {
                self.ringing_peers.insert(target.clone(), now);
            }
        } else if stop {
            self.ringing_peers.clear();
        }
        let title = if stop {
            "Stopping phone ring"
        } else {
            "Ringing phone"
        };
        let done = if stop {
            "Stop ring signal sent"
        } else {
            "Ring signal sent"
        };
        self.operation_as(title, done, move || {
            bridge::ring_phone(to.as_deref(), stop, 15)
        });
    }

    fn rename_peer(&mut self, id: String, name: String) {
        let clean = name.trim().to_owned();
        if clean.is_empty() {
            self.show_notice("Device name cannot be empty", NoticeKind::Error);
            return;
        }
        self.renaming_peer = None;
        self.last_peer_name_click = None;
        self.operation_as("Renaming device", "Device renamed", move || {
            bridge::rename_peer(&id, &clean)
        });
    }

    fn refresh_elevated(&mut self) {
        self.operation_as(
            "Checking phone access",
            "Phone access status updated",
            bridge::elevated_status,
        );
    }

    fn grant_elevated(&mut self) {
        self.operation_as(
            "Unlocking enhanced phone access",
            "Enhanced phone access enabled",
            bridge::elevated_grant,
        );
    }

    fn pair_wireless_adb(&mut self) {
        let ep = self.wireless_endpoint.text.trim().to_owned();
        let code = self.wireless_code.text.trim().to_owned();
        self.operation_as(
            "Pairing Wireless Debugging",
            "Wireless Debugging paired",
            move || bridge::elevated_wireless_pair(&ep, &code),
        );
    }

    fn connect_wireless_adb(&mut self) {
        let ep = self.wireless_endpoint.text.trim().to_owned();
        self.operation_as(
            "Connecting Wireless Debugging",
            "Wireless Debugging connected",
            move || bridge::elevated_wireless_connect(&ep),
        );
    }

    fn run_plugin_action(&mut self, action: &'static str, id: String) {
        let (msg, done) = match action {
            "enable" => ("Turning on add-on", "Add-on turned on"),
            "disable" => ("Turning off add-on", "Add-on turned off"),
            "start" => ("Opening add-on", "Add-on started"),
            _ => ("Stopping add-on", "Add-on stopped"),
        };
        self.operation_as(msg, done, move || bridge::plugin_action(action, &id));
    }

    fn invoke_plugin(
        &mut self,
        id: &'static str,
        subaction: &'static str,
        payload: String,
        busy_msg: &'static str,
        done_msg: &'static str,
    ) {
        self.operation_as(busy_msg, done_msg, move || {
            bridge::plugin_invoke(id, subaction, &payload)
        });
    }

    fn execute_palette_action(&mut self, action: PaletteAction) {
        self.palette_open = false;
        match action {
            PaletteAction::Navigate("overview") => self.navigate(Page::Overview),
            PaletteAction::Navigate("transfers") => self.navigate(Page::Transfers),
            PaletteAction::Navigate("notifications") => self.navigate(Page::Notifications),
            PaletteAction::Navigate("links") => self.navigate(Page::Links),
            PaletteAction::Navigate("clipboard") => self.navigate(Page::Clipboard),
            PaletteAction::Navigate("extensions") => self.navigate(Page::Extensions),
            PaletteAction::Navigate("pairing") => self.navigate(Page::Pairing),
            PaletteAction::Navigate("settings") => self.navigate(Page::Settings),
            PaletteAction::Navigate("about") => self.navigate(Page::About),
            PaletteAction::Navigate(_) => self.navigate(Page::Overview),
            PaletteAction::OpenStudio(tab) => {
                self.navigate(Page::Extensions);
                self.studio_tab = match tab {
                    "camera" => StudioTab::CameraSnap,
                    "input" => StudioTab::InputMedia,
                    "messages" => StudioTab::MessagesCalls,
                    "storage" => {
                        if !self.snap.remote_storage.loaded {
                            self.invoke_plugin(
                                "cloud-files",
                                "list",
                                String::new(),
                                "Loading phone storage",
                                "Phone storage loaded",
                            );
                        }
                        StudioTab::PhoneStorage
                    }
                    _ => StudioTab::AudioOutput,
                };
            }
            PaletteAction::StartAudioOutput => {
                self.run_plugin_action("start", "audio-output".into());
            }
            PaletteAction::StopAudioOutput => {
                self.run_plugin_action("stop", "audio-output".into());
            }
            PaletteAction::SendFile => self.open_picker(),
            PaletteAction::SendFolder => self.open_folder_picker(),
            PaletteAction::RingPhone => {
                let t = self.selected_phone_id();
                self.ring_phone(t, false);
            }
            PaletteAction::StopRingPhone => {
                let t = self.selected_phone_id();
                self.ring_phone(t, true);
            }
            PaletteAction::GrantElevated => self.grant_elevated(),
            PaletteAction::OpenReceivedFolder => {
                self.operation("Opening downloads", || bridge::open_folder("received"))
            }
            PaletteAction::ToggleConnection => self.toggle_connection(),
            PaletteAction::RunDoctor => self.run_doctor(),
            PaletteAction::CheckUpdates => self.check_updates(),
            PaletteAction::SnapPhoto => {
                self.invoke_plugin(
                    "virtual-webcam",
                    "snap_photo",
                    String::new(),
                    "Opening phone camera",
                    "Take a photo on your phone — it syncs here automatically",
                );
            }
            PaletteAction::PhoneScreenshot => {
                self.invoke_plugin(
                    "remote-input",
                    "screenshot",
                    String::new(),
                    "Capturing phone screenshot",
                    "Phone screenshot triggered",
                );
            }
            PaletteAction::MediaCommand("vol_up") => {
                self.invoke_plugin(
                    "remote-input",
                    "volume",
                    "up".into(),
                    "Raising volume",
                    "Phone volume raised",
                );
            }
            PaletteAction::MediaCommand("vol_down") => {
                self.invoke_plugin(
                    "remote-input",
                    "volume",
                    "down".into(),
                    "Lowering volume",
                    "Phone volume lowered",
                );
            }
            PaletteAction::MediaCommand(cmd) => {
                self.invoke_plugin(
                    "remote-input",
                    "media",
                    cmd.into(),
                    "Sending media control",
                    "Phone media updated",
                );
            }
            PaletteAction::OpenUrl(url) => {
                self.operation("Opening link", move || bridge::open_external(&url))
            }
        }
    }

    fn confirm_action(&mut self, what: &str) -> bool {
        if self.confirm.as_deref() == Some(what) {
            self.confirm = None;
            true
        } else {
            self.confirm = Some(what.to_owned());
            false
        }
    }
}

#[derive(Clone, Copy)]
struct Paint {
    t: Theme,
    dark: bool,
    accent: Color,
    primary_fill: Color,
    surface: Color,
    sidebar: Color,
    card: Color,
    block: Color,
    inset: Color,
    line: Color,
    subdued: Color,
    faint: Color,
    green: Color,
    danger: Color,
    selected: Color,
    hover_wash: Color,
    press_wash: Color,
}

impl Paint {
    fn new(dark: bool) -> Self {
        let color = |hex| rune::color::hex(hex).expect("valid Conduit design token");
        let t = tok::theme(dark);
        // Calibrated Windows 11 Fluent neutral elevation (canvas -> card -> block -> inset)
        // so Solid mode feels refined and balanced instead of stark pure black/white.
        let (surface, card, block, inset, selected, line, subdued, faint) = if dark {
            (
                color("#1b1e24"),
                color("#242830"),
                color("#2c313b"),
                color("#333946"),
                color("#404859"),
                Color::WHITE.alpha(0.085),
                color("#a8b2c2"),
                color("#7d8799"),
            )
        } else {
            (
                color("#edf0f5"),
                color("#f7f9fc"),
                color("#eef2f8"),
                color("#e3e8f1"),
                color("#fbfcfe"),
                color("#0f172a").alpha(0.09),
                color("#4b5568"),
                color("#6b768a"),
            )
        };
        Paint {
            t,
            dark,
            accent: if dark {
                color("#7aa7ff")
            } else {
                color("#2563eb")
            },
            primary_fill: if dark {
                color("#2f66d0")
            } else {
                color("#2563eb")
            },
            surface,
            sidebar: surface,
            card,
            block,
            inset,
            line,
            subdued,
            faint,
            green: if dark {
                color("#66cfa9")
            } else {
                color("#137b55")
            },
            danger: if dark {
                color("#f38b8b")
            } else {
                color("#c43d4b")
            },
            selected,
            // El::hover is an OVERLAY, not a replacement fill. Passing the
            // opaque theme hover tint (or giving it 65% opacity) bleaches
            // dark notification cards and destroys text contrast.
            hover_wash: if dark {
                Color::WHITE.alpha(0.055)
            } else {
                color("#0f172a").alpha(0.040)
            },
            press_wash: if dark {
                Color::WHITE.alpha(0.11)
            } else {
                color("#0f172a").alpha(0.09)
            },
        }
    }
}

impl Paint {
    fn with_backdrop(mut self, active: bool, transparency: u8) -> Self {
        if active {
            let t_norm = f32::from(transparency.min(100)) / 100.0;
            // Paint the shell ONCE at the root. Its title bar, navigation and
            // content are transparent children, not differently tinted layers.
            self.surface = self.surface.alpha(1.0 - t_norm);
            if self.dark {
                // Translucent frosted cards paired with additive white-glass nested
                // surfaces so inner rows and sidebar pills stay luminous over Acrylic/Mica
                // instead of compounding into opaque black bricks.
                let card_a = (0.48 - 0.16 * t_norm).clamp(0.32, 0.48);
                self.card = rune::color::hex("#232732")
                    .expect("valid Conduit design token")
                    .alpha(card_a);
                self.block = Color::WHITE.alpha(0.055);
                self.inset = Color::WHITE.alpha(0.085);
                self.selected = Color::WHITE.alpha(0.155);
                self.line = Color::WHITE.alpha(0.105);
            } else {
                // Match Dark mode's frosted Acrylic/Mica depth: keep cards gently
                // translucent over bright DWM glass and tint nested rows with a
                // cool recessed wash instead of stacking opaque white slabs.
                let card_a = (0.42 - 0.12 * t_norm).clamp(0.30, 0.42);
                self.card = rune::color::hex("#f6f8fc")
                    .expect("valid Conduit design token")
                    .alpha(card_a);
                self.block = rune::color::hex("#0f172a")
                    .expect("valid Conduit design token")
                    .alpha(0.036);
                self.inset = rune::color::hex("#0f172a")
                    .expect("valid Conduit design token")
                    .alpha(0.068);
                self.selected = Color::WHITE.alpha(0.48);
                self.line = rune::color::hex("#0f172a")
                    .expect("valid Conduit design token")
                    .alpha(0.10);
            }
        }
        self.sidebar = self.surface;
        self
    }
}

fn button(
    key: impl Into<String>,
    label: impl Into<String>,
    paint: Paint,
    primary: bool,
    f: impl Fn(&mut Ui) + 'static,
) -> El {
    action_button(key, label, None, paint, primary, f)
}

fn action_button(
    key: impl Into<String>,
    label: impl Into<String>,
    glyph: Option<&'static Icon>,
    paint: Paint,
    primary: bool,
    f: impl Fn(&mut Ui) + 'static,
) -> El {
    let title = label.into();
    let mut content = row()
        .key(key.into())
        .role("button")
        .label(title.clone())
        .h(34.0)
        .px(12.0)
        .gap(7.0)
        .center()
        .radius(10.0)
        .continuous_corners()
        .fill(if primary {
            paint.primary_fill
        } else {
            paint.inset
        })
        .hover(if primary {
            Color::WHITE.alpha(0.08)
        } else {
            paint.hover_wash
        })
        .press(if primary {
            Color::WHITE.alpha(0.15)
        } else {
            paint.press_wash
        })
        .on_press(f);
    if !primary {
        content = content.border(1.0, paint.line);
    }
    if let Some(glyph) = glyph {
        content = content.child(icon(glyph, 15.0).color(if primary {
            Color::WHITE
        } else {
            paint.subdued
        }));
    }
    content.child(
        text(title)
            .font(rune::TextStyle::new(12.0, 580.0))
            .color(if primary { Color::WHITE } else { paint.t.text }),
    )
}

fn compact_button(
    key: impl Into<String>,
    label: impl Into<String>,
    glyph: Option<&'static Icon>,
    paint: Paint,
    primary: bool,
    f: impl Fn(&mut Ui) + 'static,
) -> El {
    let title = label.into();
    let mut content = row()
        .key(key.into())
        .role("button")
        .label(title.clone())
        .h(32.0)
        .px(10.0)
        .gap(6.0)
        .center()
        .radius(9.0)
        .continuous_corners()
        .fill(if primary {
            paint.primary_fill
        } else {
            paint.inset
        })
        .hover(if primary {
            Color::WHITE.alpha(0.08)
        } else {
            paint.hover_wash
        })
        .press(if primary {
            Color::WHITE.alpha(0.15)
        } else {
            paint.press_wash
        })
        .on_press(f);
    if !primary {
        content = content.border(1.0, paint.line);
    }
    if let Some(glyph) = glyph {
        content = content.child(icon(glyph, 14.0).color(if primary {
            Color::WHITE
        } else {
            paint.subdued
        }));
    }
    content.child(
        text(title)
            .font(rune::TextStyle::new(11.5, 580.0))
            .color(if primary { Color::WHITE } else { paint.t.text }),
    )
}

fn icon_button(
    key: impl Into<String>,
    label: impl Into<String>,
    glyph: &'static Icon,
    paint: Paint,
    primary: bool,
    f: impl Fn(&mut Ui) + 'static,
) -> El {
    let mut content = row()
        .key(key.into())
        .role("button")
        .label(label.into())
        .size(32.0, 32.0)
        .center()
        .radius(9.0)
        .continuous_corners()
        .fill(if primary {
            paint.primary_fill
        } else {
            paint.inset
        })
        .hover(if primary {
            Color::WHITE.alpha(0.08)
        } else {
            paint.hover_wash
        })
        .press(if primary {
            Color::WHITE.alpha(0.15)
        } else {
            paint.press_wash
        })
        .on_press(f);
    if !primary {
        content = content.border(1.0, paint.line);
    }
    content.child(icon(glyph, 15.0).color(if primary { Color::WHITE } else { paint.t.text }))
}

fn segment(
    key: impl Into<String>,
    label: &'static str,
    selected: bool,
    paint: Paint,
    action: impl Fn(&mut Ui) + 'static,
) -> El {
    let mut item = row()
        .key(key.into())
        .role("button")
        .label(label)
        .h(32.0)
        .px(13.0)
        .center()
        .radius(8.0)
        .continuous_corners()
        .fill(if selected {
            paint.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(paint.hover_wash)
        .on_press(action);
    if selected {
        item = item.border(1.0, paint.line);
    }
    item.child(
        text(label)
            .font(rune::TextStyle::new(
                12.0,
                if selected { 630.0 } else { 480.0 },
            ))
            .color(if selected {
                paint.t.text
            } else {
                paint.subdued
            }),
    )
}

fn preference_toggle(
    key: impl Into<String>,
    label: &'static str,
    enabled: bool,
    paint: Paint,
    action: impl Fn(&mut Ui) + 'static,
) -> El {
    let mut track = row()
        .size(40.0, 22.0)
        .px(3.0)
        .center_y()
        .radius(11.0)
        .fill(if enabled {
            paint.primary_fill
        } else {
            paint.inset
        });
    if !enabled {
        track = track.border(1.0, paint.line);
    }
    let thumb =
        el().size(14.0, 14.0)
            .radius(7.0)
            .fill(if enabled { Color::WHITE } else { paint.subdued });
    track = if enabled {
        track.child(el().grow(1.0)).child(thumb)
    } else {
        track.child(thumb).child(el().grow(1.0))
    };
    row()
        .key(key.into())
        .role("button")
        .label(label)
        .h(32.0)
        .px(6.0)
        .gap(9.0)
        .center_y()
        .radius(9.0)
        .continuous_corners()
        .hover(paint.hover_wash)
        .press(paint.press_wash)
        .on_press(action)
        .child(
            text(if enabled { "On" } else { "Off" })
                .font(rune::TextStyle::new(
                    12.0,
                    if enabled { 580.0 } else { 480.0 },
                ))
                .color(if enabled { paint.t.text } else { paint.subdued }),
        )
        .child(track)
}

fn settings_group(
    key: impl Into<String>,
    title: Option<&str>,
    subtitle: Option<&str>,
    paint: Paint,
    rows: Vec<El>,
) -> El {
    let mut list = col()
        .key(key.into())
        .w_full()
        .radius(14.0)
        .continuous_corners()
        .fill(paint.card)
        .border(1.0, paint.line);
    for (idx, item) in rows.into_iter().enumerate() {
        if idx > 0 {
            list = list.child(el().w_full().px(16.0).child(divider(paint)));
        }
        list = list.child(col().w_full().px(16.0).py(13.0).child(item));
    }
    if title.is_none() && subtitle.is_none() {
        return list;
    }
    let mut header = col().w_full().gap(3.0).px(2.0);
    if let Some(t) = title {
        header = header.child(
            text(t)
                .font(rune::TextStyle::new(13.0, 630.0))
                .color(paint.t.text),
        );
    }
    if let Some(sub) = subtitle {
        header = header.child(
            text(sub)
                .font(rune::TextStyle::new(11.5, 450.0))
                .color(paint.faint)
                .max_lines(2),
        );
    }
    col().w_full().gap(8.0).child(header).child(list)
}

fn tag(label: impl Into<String>, paint: Paint, good: bool) -> El {
    row()
        .radius(10.0)
        .continuous_corners()
        .px(12.0)
        .gap(8.0)
        .h(28.0)
        .center()
        .fill(if good {
            paint.green.alpha(0.14)
        } else {
            paint.inset
        })
        .child(
            el().size(7.0, 7.0)
                .radius(4.0)
                .fill(if good { paint.green } else { paint.subdued }),
        )
        .child(text(label.into()).font(type_::LABEL).color(if good {
            paint.green
        } else {
            paint.subdued
        }))
}

fn card(key: impl Into<String>, paint: Paint, child: El) -> El {
    col()
        .key(key.into())
        .w_full()
        .padding(18.0)
        .gap(14.0)
        .radius(16.0)
        .continuous_corners()
        .fill(paint.card)
        .border(1.0, paint.line)
        .child(child)
}

fn tonal_block(paint: Paint, child: El) -> El {
    col()
        .w_full()
        .padding(14.0)
        .gap(10.0)
        .radius(12.0)
        .continuous_corners()
        .fill(paint.block)
        .border(1.0, paint.line)
        .child(child)
}

fn heading(label: &str, paint: Paint) -> El {
    text(label)
        .font(rune::TextStyle::new(14.0, 650.0))
        .color(paint.t.text)
}

fn page_title(label: &str, paint: Paint) -> El {
    text(label)
        .font(rune::TextStyle::new(24.0, 650.0))
        .color(paint.t.text)
}

fn muted(label: impl Into<String>, paint: Paint) -> El {
    text(label.into()).font(type_::BODY).color(paint.subdued)
}

fn eyebrow(label: impl Into<String>, paint: Paint) -> El {
    text(label.into())
        .font(rune::TextStyle::new(11.0, 650.0))
        .color(paint.faint)
}

fn section_heading(glyph: &'static Icon, label: &str, subtitle: &str, paint: Paint) -> El {
    row()
        .gap(10.0)
        .center_y()
        .child(icon(glyph, 18.0).color(paint.subdued))
        .child(
            col()
                .gap(3.0)
                .child(heading(label, paint))
                .child(text(subtitle).font(type_::LABEL).color(paint.faint)),
        )
}

fn nav(page: Page, selected: bool, collapsed: bool, compact: bool, paint: Paint) -> El {
    let item_h = if collapsed || compact { 32.0 } else { 34.0 };
    let mut item = row()
        .key(format!("nav-{}", page.name()))
        .role("button")
        .label(page.name())
        .w_full()
        .h(item_h)
        .center_y()
        .radius(10.0)
        .continuous_corners()
        .fill(if selected {
            paint.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(paint.hover_wash)
        .on_press(move |ui: &mut Ui| ui.navigate(page))
        .child(
            icon(page.glyph(), 17.0)
                .key(format!("nav-icon-{}", page.name()))
                .color(if selected { paint.accent } else { paint.faint }),
        );
    if selected {
        item = item.border(1.0, paint.line);
    }
    if collapsed {
        // The rail keeps the icon, its key and its accessible name.
        item.justify_center()
    } else {
        item.px(11.0).gap(10.0).child(
            text(page.name())
                .font(rune::TextStyle::new(
                    13.0,
                    if selected { 610.0 } else { 460.0 },
                ))
                .color(if selected {
                    paint.t.text
                } else {
                    paint.subdued
                }),
        )
    }
}

fn sidebar_brand(collapsed: bool, paint: Paint) -> El {
    // The link mark is the sidebar's toggle, so the rail needs no second control.
    let toggle = row()
        .key("sidebar-toggle")
        .role("button")
        .label(if collapsed {
            "Expand sidebar"
        } else {
            "Collapse sidebar"
        })
        .size(32.0, 32.0)
        .center()
        .radius(8.0)
        .continuous_corners()
        .hover(paint.hover_wash)
        .press(paint.press_wash)
        .on_press(move |ui: &mut Ui| ui.sidebar_collapsed = Some(!collapsed))
        .child(icon(&icons::CONDUIT, 24.0).color(paint.t.text));
    if collapsed {
        return col().key("brand").w_full().items_center().child(toggle);
    }
    row()
        .key("brand")
        .h(44.0)
        .gap(9.0)
        .px(7.0)
        .center_y()
        .child(toggle)
        .child(
            text("Conduit")
                .font(rune::TextStyle::new(16.0, 680.0))
                .color(paint.t.text),
        )
        .child(el().grow(1.0))
}

fn sidebar_device(ui: &Ui, paint: Paint, collapsed: bool) -> El {
    let devices = ui.snap.peers.len();
    let online = ui
        .snap
        .peers
        .iter()
        .filter(|peer| peer.state == "connected")
        .count();
    let status = el()
        .size(6.0, 6.0)
        .radius(3.0)
        .fill(if ui.snap.connection.linked || online > 0 {
            paint.green
        } else {
            paint.faint
        });
    let mut device = row()
        .key("sidebar-device")
        .role("button")
        .label("Manage device pairing")
        .w_full()
        .h(44.0)
        .center_y()
        .radius(11.0)
        .continuous_corners()
        .fill(paint.inset)
        .border(1.0, paint.line)
        .hover(paint.hover_wash)
        .on_press(|ui: &mut Ui| ui.navigate(Page::Pairing));
    if collapsed {
        return device.justify_center().child(status);
    }
    let desktops = ui
        .snap
        .peers
        .iter()
        .filter(|peer| peer.kind == "desktop")
        .count();
    device = device
        .px(10.0)
        .gap(9.0)
        .child(
            icon(
                if desktops > 0 {
                    &icons::MONITOR
                } else {
                    &icons::SMARTPHONE
                },
                17.0,
            )
            .color(paint.subdued),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(if devices > 1 {
                        format!("{devices} paired devices")
                    } else if ui.snap.connection.linked {
                        "Phone connected".into()
                    } else if ui.snap.connection.paused {
                        "Connection paused".into()
                    } else {
                        "Connect a phone".into()
                    })
                    .font(rune::TextStyle::new(11.0, 580.0))
                    .color(paint.t.text)
                    .truncate(),
                )
                .child(
                    text(if online > 1 {
                        format!("{online} online")
                    } else if ui.snap.connection.linked {
                        if !ui.snap.connection.device.is_empty() {
                            ui.snap.connection.device.clone()
                        } else if ui
                            .snap
                            .connection
                            .route
                            .to_ascii_lowercase()
                            .contains("usb")
                        {
                            "USB".into()
                        } else if ui
                            .snap
                            .connection
                            .route
                            .to_ascii_lowercase()
                            .contains("lan")
                        {
                            "LAN".into()
                        } else if ui
                            .snap
                            .connection
                            .route
                            .to_ascii_lowercase()
                            .contains("tailscale")
                        {
                            "Tailscale".into()
                        } else {
                            "Connected".into()
                        }
                    } else {
                        "Ready when you are".into()
                    })
                    .font(rune::TextStyle::new(10.0, 450.0))
                    .color(paint.faint)
                    .truncate(),
                ),
        );
    device.child(status)
}

fn sidebar(ui: &Ui, paint: Paint, compact: bool) -> El {
    // A narrow window folds to the rail; a manual toggle overrides that guess.
    let collapsed = ui.sidebar_collapsed.unwrap_or(compact);
    let mut menu = col().key("side-navigation").w_full().gap(3.0);
    for page in [
        Page::Overview,
        Page::Transfers,
        Page::Notifications,
        Page::Links,
        Page::Clipboard,
        Page::Extensions,
    ] {
        menu = menu.child(nav(page, ui.page == page, collapsed, compact, paint));
    }
    menu = menu.child(el().h(8.0));
    for page in [Page::Pairing, Page::Settings, Page::About] {
        menu = menu.child(nav(page, ui.page == page, collapsed, compact, paint));
    }
    col()
        .key("sidebar")
        .w(if collapsed {
            64.0
        } else if compact {
            176.0
        } else {
            192.0
        })
        .h_full()
        .padding(10.0)
        .gap(12.0)
        .fill(Color::TRANSPARENT)
        .child(sidebar_brand(collapsed, paint))
        .child(menu)
        .child(el().grow(1.0))
        .child(sidebar_device(ui, paint, collapsed))
}

fn summary_connection(ui: &Ui, paint: Paint, compact: bool) -> El {
    let conn = &ui.snap.connection;
    let device = if !conn.device.is_empty() {
        conn.device.as_str()
    } else if !ui.snap.pairing.device.is_empty() {
        ui.snap.pairing.device.as_str()
    } else {
        "Your Android phone"
    };
    let route = if conn.paused {
        "Paused"
    } else if !conn.linked {
        "Offline"
    } else if conn.route.to_ascii_lowercase().contains("usb") {
        "USB"
    } else if conn.route.to_ascii_lowercase().contains("lan") {
        "LAN"
    } else if conn.route.to_ascii_lowercase().contains("tailscale") {
        "Tailscale"
    } else if conn.route.to_ascii_lowercase().contains("relay") {
        "Relay"
    } else {
        "Connected"
    };
    let phone = if let Some(image) = &ui.wallpaper {
        el().key("phone-wallpaper")
            .size(44.0, 96.0)
            .radius(9.0)
            .continuous_corners()
            .outline(1.0, 0.0, paint.line)
            .pixels_fit(image.pixels(), SurfaceFit::Fill)
    } else {
        el().key("phone-placeholder")
            .size(44.0, 96.0)
            .radius(9.0)
            .continuous_corners()
            .fill(paint.inset)
            .border(1.0, paint.line)
            .center()
            .role("button")
            .label("Wallpaper unavailable: enable Device wallpaper preview in the phone's Settings")
            .focusable(true)
            .child(icon(&icons::SMARTPHONE, 22.0).color(paint.faint))
            .on_press(|ui: &mut Ui| { ui.show_notice(
                "To show the real wallpaper, open Conduit Settings on your phone and enable Device wallpaper preview. Android requires explicit permission.",
                NoticeKind::Error,
            ); })
    };
    let endpoint = if conn.paused {
        "Pairing kept; reconnect when ready".into()
    } else if conn.linked && !conn.relay.is_empty() {
        conn.relay.clone()
    } else if conn.linked {
        String::new()
    } else {
        "Pair a phone or reconnect your device".into()
    };
    let battery_pill = surfaces::battery_badge_text(&ui.snap.battery).map(|label| {
        let low = surfaces::battery_is_low(&ui.snap.battery);
        let tint = if low {
            paint.danger
        } else if ui.snap.battery.charging || ui.snap.battery.level >= 100 {
            paint.green
        } else {
            paint.subdued
        };
        row()
            .key("phone-battery")
            .h(24.0)
            .px(9.0)
            .radius(8.0)
            .continuous_corners()
            .fill(if low || ui.snap.battery.charging {
                tint.alpha(0.14)
            } else {
                paint.inset
            })
            .center_y()
            .child(
                text(label)
                    .font(rune::TextStyle::new(11.0, 600.0))
                    .color(tint),
            )
    });
    let mut route_row =
        row()
            .key("connection-route")
            .w_full()
            .min_w(0.0)
            .center_y()
            .gap(8.0)
            .child(
                row()
                    .h(24.0)
                    .px(9.0)
                    .gap(6.0)
                    .radius(8.0)
                    .continuous_corners()
                    .fill(if conn.linked {
                        paint.green.alpha(0.14)
                    } else {
                        paint.inset
                    })
                    .center_y()
                    .child(el().size(6.0, 6.0).radius(3.0).fill(if conn.linked {
                        paint.green
                    } else {
                        paint.faint
                    }))
                    .child(text(route).font(rune::TextStyle::new(11.0, 600.0)).color(
                        if conn.linked {
                            paint.green
                        } else {
                            paint.subdued
                        },
                    )),
            );
    if let Some(pill) = battery_pill {
        route_row = route_row.child(pill);
    }
    if !endpoint.is_empty() {
        route_row = route_row.child(
            text(endpoint)
                .grow(1.0)
                .min_w(0.0)
                .font(rune::TextStyle::new(11.0, 450.0))
                .color(paint.faint)
                .truncate_middle(),
        );
    }
    card(
        "connection",
        paint,
        row()
            .w_full()
            .center_y()
            .gap(if compact { 14.0 } else { 18.0 })
            .child(phone)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(8.0)
                    .child(
                        text(device)
                            .font(rune::TextStyle::new(21.0, 650.0))
                            .color(paint.t.text)
                            .truncate(),
                    )
                    .child(route_row),
            )
            .child(
                col()
                    .gap(8.0)
                    .child(action_button(
                        "connection-send",
                        "Send file",
                        Some(&icons::SEND),
                        paint,
                        true,
                        |ui| ui.open_picker(),
                    ))
                    .child({
                        let hero_ringing = ui
                            .selected_phone_id()
                            .as_deref()
                            .is_some_and(|id| ui.is_peer_ringing(id));
                        let mut secondary = row().gap(6.0).child(action_button(
                            "connection-ring",
                            if hero_ringing {
                                "Stop ringing"
                            } else {
                                "Ring phone"
                            },
                            Some(if hero_ringing {
                                &icons::SQUARE
                            } else {
                                &icons::BELL
                            }),
                            paint,
                            hero_ringing,
                            move |ui| {
                                let t = ui.selected_phone_id();
                                ui.ring_phone(t, hero_ringing);
                            },
                        ));
                        if !ui.snap.pairing.paired && !conn.linked {
                            secondary = secondary.child(action_button(
                                "connection-pair",
                                "Pair phone",
                                Some(&icons::QR_CODE),
                                paint,
                                false,
                                |ui| ui.navigate(Page::Pairing),
                            ));
                        }
                        secondary.child(action_button(
                            "connection-toggle",
                            if ui.link_busy {
                                "Working..."
                            } else if conn.paused {
                                "Connect"
                            } else {
                                "Disconnect"
                            },
                            Some(&icons::POWER),
                            paint,
                            conn.paused,
                            |ui| ui.toggle_connection(),
                        ))
                    }),
            ),
    )
}

fn byte_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn transfer_row(transfer: &bridge::Transfer, paint: Paint) -> El {
    let tr = transfer.clone();
    let progress = if tr.total == 0 {
        0
    } else {
        ((tr.bytes as f64 / tr.total as f64) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u32
    };
    let direction = if tr.direction == "outbound" {
        "To phone"
    } else {
        "From phone"
    };
    let detail = if tr.terminal {
        if tr.state == "failed" && !tr.detail.is_empty() {
            format!("{} / {}", direction, tr.detail)
        } else {
            format!("{} / {}", direction, byte_size(tr.total))
        }
    } else if tr.state == "paused" {
        format!(
            "Paused  /  {} of {}  /  {}%",
            byte_size(tr.bytes),
            byte_size(tr.total),
            progress
        )
    } else {
        format!(
            "{} of {}  /  {}%",
            byte_size(tr.bytes),
            byte_size(tr.total),
            progress
        )
    };
    let mut details = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(5.0)
        .child(
            text(&tr.name)
                .font(rune::TextStyle::new(13.0, 580.0))
                .color(paint.t.text)
                .truncate_middle(),
        )
        .child(
            text(detail)
                .font(rune::TextStyle::new(11.0, 450.0))
                .color(paint.faint)
                .truncate(),
        );
    if !tr.terminal {
        details = details.child(
            row()
                .key(format!("progress-{}", tr.id))
                .w(170.0)
                .h(4.0)
                .radius(2.0)
                .fill(paint.inset)
                .child(
                    el().w(progress as f32 * 1.7)
                        .h(4.0)
                        .radius(2.0)
                        .fill(paint.accent),
                ),
        );
    }
    let mut body = row()
        .key(format!("transfer-{}", tr.id))
        .w_full()
        .center_y()
        .gap(12.0)
        .h(if tr.terminal { 58.0 } else { 68.0 })
        .px(12.0)
        .radius(12.0)
        .continuous_corners()
        .fill(paint.block)
        .border(1.0, paint.line)
        .hover(paint.hover_wash)
        .child(
            el().size(36.0, 36.0)
                .radius(10.0)
                .continuous_corners()
                .fill(paint.inset)
                .center()
                .child(icon(file_glyph(&tr.name), 18.0).color(paint.subdued)),
        )
        .child(details);
    if !tr.terminal {
        let pause_id = tr.id.clone();
        let is_paused = tr.state == "paused";
        let id = tr.id.clone();
        body = body.child(
            row()
                .gap(6.0)
                .center_y()
                .child(icon_button(
                    format!("pause-{}", tr.id),
                    if is_paused {
                        "Resume transfer"
                    } else {
                        "Pause transfer"
                    },
                    if is_paused {
                        &icons::PLAY
                    } else {
                        &icons::PAUSE
                    },
                    paint,
                    is_paused,
                    move |ui| {
                        let id = pause_id.clone();
                        if is_paused {
                            ui.resume_transfer(id);
                        } else {
                            ui.pause_transfer(id);
                        }
                    },
                ))
                .child(icon_button(
                    format!("cancel-{}", tr.id),
                    "Cancel transfer",
                    &icons::CLOSE,
                    paint,
                    false,
                    move |ui| {
                        let id = id.clone();
                        ui.cancel_transfer(id);
                    },
                )),
        );
    } else {
        let status_color = match tr.state.as_str() {
            "completed" => paint.green,
            "failed" => paint.danger,
            _ => paint.faint,
        };
        let mut status = row()
            .h(26.0)
            .px(10.0)
            .radius(8.0)
            .continuous_corners()
            .fill(status_color.alpha(0.12))
            .center_y()
            .gap(6.0);
        if tr.state == "completed" || tr.state == "failed" {
            status = status.child(
                icon(
                    if tr.state == "completed" {
                        &icons::CHECK
                    } else {
                        &icons::CLOSE
                    },
                    13.0,
                )
                .color(status_color),
            );
        }
        if tr.state == "completed" && tr.direction == "inbound" {
            let open_name = tr.name.clone();
            let reveal_name = tr.name.clone();
            body = body.child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(icon_button(
                        format!("open-{}", tr.id),
                        "Open file",
                        &icons::EXTERNAL_LINK,
                        paint,
                        false,
                        move |ui| {
                            let name = open_name.clone();
                            ui.operation("Opening file", move || bridge::open_received_file(&name));
                        },
                    ))
                    .child(icon_button(
                        format!("reveal-{}", tr.id),
                        "Show in folder",
                        &icons::FOLDER,
                        paint,
                        false,
                        move |ui| {
                            let name = reveal_name.clone();
                            ui.operation("Showing in folder", move || {
                                bridge::reveal_received_file(&name)
                            });
                        },
                    )),
            );
        }
        body = body.child(
            status.child(
                text(match tr.state.as_str() {
                    "completed" => "Completed",
                    "failed" => "Failed",
                    "cancelled" => "Cancelled",
                    _ => "Finished",
                })
                .font(rune::TextStyle::new(11.0, 560.0))
                .color(status_color),
            ),
        );
    }
    body
}

fn empty_state(title: &str, detail: &str, glyph: &'static Icon, paint: Paint) -> El {
    col()
        .w_full()
        .h(160.0)
        .gap(10.0)
        .radius(14.0)
        .continuous_corners()
        .fill(paint.block)
        .center()
        .child(
            el().size(40.0, 40.0)
                .radius(11.0)
                .continuous_corners()
                .fill(paint.inset)
                .center()
                .child(icon(glyph, 19.0).color(paint.subdued)),
        )
        .child(heading(title, paint))
        .child(muted(detail, paint))
}

fn transfer_list(ui: &Ui, paint: Paint, limit: usize) -> El {
    let mut list = col().key("transfer-list").w_full().gap(8.0);
    let query = ui.search.text.trim().to_lowercase();
    let records = ui
        .snap
        .transfers
        .iter()
        .filter(|transfer| ui.page != Page::Transfers || ui.transfer_filter.accepts(transfer))
        .filter(|transfer| {
            ui.page != Page::Transfers
                || query.is_empty()
                || [
                    transfer.name.as_str(),
                    transfer.state.as_str(),
                    transfer.direction.as_str(),
                ]
                .iter()
                .any(|field| field.to_lowercase().contains(&query))
        })
        .take(limit)
        .collect::<Vec<_>>();
    if records.is_empty() {
        list = list.child(empty_state(
            if query.is_empty() && ui.transfer_filter == TransferFilter::All {
                "No transfers yet"
            } else {
                "No matching transfers"
            },
            if query.is_empty() && ui.transfer_filter == TransferFilter::All {
                "Send a file or drag it into Conduit."
            } else {
                "Choose another filter or search term."
            },
            &icons::TRANSFER,
            paint,
        ));
    } else {
        for tr in records {
            list = list.child(transfer_row(tr, paint));
        }
    }
    list
}

fn overview(ui: &Ui, paint: Paint) -> El {
    card(
        "overview-summary",
        paint,
        col()
            .w_full()
            .gap(12.0)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .justify_between()
                    .child(heading("Recent transfers", paint))
                    .child(compact_button(
                        "show-transfers",
                        "View all",
                        Some(&icons::CHEVRON_RIGHT),
                        paint,
                        false,
                        |ui| ui.navigate(Page::Transfers),
                    )),
            )
            .child(transfer_list(ui, paint, 4))
            .child(
                row()
                    .key("drop-hint")
                    .w_full()
                    .h(38.0)
                    .px(12.0)
                    .radius(10.0)
                    .continuous_corners()
                    .fill(paint.inset)
                    .center_y()
                    .gap(8.0)
                    .child(icon(&icons::SEND, 14.0).color(paint.subdued))
                    .child(
                        text("Drop files or folders anywhere to send to your phone")
                            .font(rune::TextStyle::new(11.0, 480.0))
                            .color(paint.subdued),
                    ),
            ),
    )
}

fn transfer_filters(ui: &Ui, paint: Paint) -> El {
    let mut filters = row()
        .key("transfer-filters")
        .gap(3.0)
        .padding(3.0)
        .radius(11.0)
        .continuous_corners()
        .fill(paint.inset);
    for (key, label, value) in [
        ("all", "All", TransferFilter::All),
        ("active", "Active", TransferFilter::Active),
        ("completed", "Completed", TransferFilter::Completed),
        ("failed", "Failed", TransferFilter::Failed),
    ] {
        filters = filters.child(segment(
            format!("filter-{key}"),
            label,
            ui.transfer_filter == value,
            paint,
            move |ui| ui.transfer_filter = value,
        ));
    }
    filters
}

fn transfers(ui: &Ui, paint: Paint) -> El {
    let has_terminal = ui.snap.transfers.iter().any(|t| t.terminal);
    let mut actions = row().gap(6.0).center_y();
    actions = actions.child(icon_button(
        "transfers-open-folder",
        "Open downloads folder",
        &icons::FOLDER,
        paint,
        false,
        |ui| ui.operation("Opening downloads", || bridge::open_folder("received")),
    ));
    if has_terminal {
        let confirming = ui.confirm.as_deref() == Some("transfers");
        actions = actions.child(icon_button(
            "clear-transfers",
            if confirming {
                "Confirm clear history"
            } else {
                "Clear transfer history"
            },
            if confirming {
                &icons::CHECK
            } else {
                &icons::TRASH
            },
            paint,
            confirming,
            |ui| {
                if ui.confirm.as_deref() != Some("transfers") {
                    ui.confirm = Some("transfers".into());
                } else {
                    ui.confirm = None;
                    ui.operation("Clearing transfers", || bridge::clear_history("transfers"));
                }
            },
        ));
    }
    actions = actions.child(icon_button(
        "send-new-folder",
        "Send folder",
        &icons::FOLDER_PLUS,
        paint,
        false,
        |ui| ui.open_folder_picker(),
    ));
    actions = actions.child(action_button(
        "send-new-file",
        "Send file",
        Some(&icons::SEND),
        paint,
        true,
        |ui| ui.open_picker(),
    ));
    let mut body = col().w_full().gap(14.0);
    if ui.snap.peers.len() > 1 {
        body = body.child(target_device_bar(ui, paint));
    }
    body = body.child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .child(transfer_filters(ui, paint))
            .child(actions),
    );
    if !ui.snap.offline_queue.is_empty() {
        let mut queue_col = col().w_full().gap(8.0).child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(heading(
                    &format!("Waiting to send ({})", ui.snap.offline_queue.len()),
                    paint,
                ))
                .child(icon_button(
                    "clear-offline-queue",
                    "Clear queued items",
                    &icons::TRASH,
                    paint,
                    false,
                    |ui| ui.clear_offline_queue(),
                )),
        );
        for item in &ui.snap.offline_queue {
            let item_id = item.id.clone();
            let kind_label = match item.kind.as_str() {
                "file" => "File",
                "url" => "Link",
                "clipboard" => "Clipboard",
                other => other,
            };
            queue_col = queue_col.child(
                row()
                    .key(format!("offline-{}", item.id))
                    .w_full()
                    .center_y()
                    .gap(10.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(10.0)
                    .continuous_corners()
                    .fill(paint.block)
                    .child(
                        text(kind_label)
                            .font(rune::TextStyle::new(10.0, 600.0))
                            .color(paint.accent),
                    )
                    .child(
                        text(&item.label)
                            .grow(1.0)
                            .min_w(0.0)
                            .font(rune::TextStyle::new(12.0, 500.0))
                            .color(paint.t.text)
                            .truncate(),
                    )
                    .child(icon_button(
                        format!("remove-offline-{}", item.id),
                        "Remove queued item",
                        &icons::TRASH,
                        paint,
                        false,
                        move |ui| ui.remove_offline_item(item_id.clone()),
                    )),
            );
        }
        body = body.child(tonal_block(paint, queue_col));
    }
    body = body.child(transfer_list(ui, paint, usize::MAX));
    card("transfers", paint, body)
}

fn file_glyph(name: &str) -> &'static Icon {
    match name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "heic" => &icons::FILE_IMAGE,
        "zip" | "7z" | "rar" | "tar" | "gz" => &icons::FILE_ARCHIVE,
        "mp4" | "mkv" | "mov" | "webm" => &icons::FILE_VIDEO,
        "mp3" | "wav" | "flac" | "m4a" | "ogg" => &icons::FILE_AUDIO,
        _ => &icons::FILE_TEXT,
    }
}

fn notification_toolbar(ui: &Ui, paint: Paint) -> El {
    let days = ui.snap.settings.notification_retention_days;
    let retention = if days == 0 {
        "No age limit".to_owned()
    } else {
        format!("Keep {days} days")
    };
    row()
        .key("notification-toolbar")
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            row()
                .h(28.0)
                .px(11.0)
                .radius(9.0)
                .continuous_corners()
                .fill(paint.inset)
                .center_y()
                .child(
                    text(format!("{} notifications", ui.snap.notifications.len()))
                        .font(rune::TextStyle::new(11.0, 560.0))
                        .color(paint.subdued),
                ),
        )
        .child(el().grow(1.0))
        .child(icon_button(
            "notification-group-toggle",
            if ui.group_notifications_by_app {
                "Show chronological"
            } else {
                "Group by app"
            },
            &icons::LAYERS,
            paint,
            ui.group_notifications_by_app,
            |ui| {
                ui.group_notifications_by_app = !ui.group_notifications_by_app;
            },
        ))
        .child(compact_button(
            "notification-retention",
            retention,
            Some(&icons::SETTINGS),
            paint,
            false,
            |ui| ui.navigate(Page::Settings),
        ))
        .child(icon_button(
            "clear-notifications",
            if ui.confirm.as_deref() == Some("notifications") {
                "Confirm clear notifications"
            } else {
                "Clear notification history"
            },
            if ui.confirm.as_deref() == Some("notifications") {
                &icons::CHECK
            } else {
                &icons::TRASH
            },
            paint,
            ui.confirm.as_deref() == Some("notifications"),
            |ui| {
                if ui.confirm_action("notifications") {
                    ui.operation("Clearing notifications", || {
                        bridge::clear_history("notifications")
                    });
                }
            },
        ))
}

fn notification_app_icon(ui: &Ui, notification: &bridge::Notification, paint: Paint) -> El {
    let container = el()
        .key(format!("notification-icon-{}", notification.id))
        .size(38.0, 38.0)
        .min_w(38.0)
        .radius(11.0)
        .continuous_corners()
        .role("image")
        .label(format!("{} app icon", notification.app))
        .center();
    if let Some((_, image)) = ui.notification_icons.get(&notification.package) {
        return container.pixels_fit(image.pixels(), SurfaceFit::Fit);
    }
    // A missing cache entry has an honest app initial, never an unrelated logo.
    let initial = notification
        .app
        .chars()
        .find(|c| !c.is_whitespace())
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    container.fill(paint.accent.alpha(0.12)).child(
        text(initial)
            .font(rune::TextStyle::new(15.0, 620.0))
            .color(paint.accent),
    )
}

fn notifications(ui: &Ui, paint: Paint) -> El {
    let query = ui.search.text.trim().to_lowercase();
    let records: Vec<_> = ui
        .snap
        .notifications
        .iter()
        .filter(|record| {
            query.is_empty()
                || [&record.app, &record.title, &record.body]
                    .iter()
                    .any(|field| field.to_lowercase().contains(&query))
        })
        .collect();
    let mut list = col().key("notification-timeline").w_full().gap(10.0);
    if records.is_empty() {
        return list.child(empty_state(
            if query.is_empty() {
                "No notifications yet"
            } else {
                "No matching notifications"
            },
            if query.is_empty() {
                "Your phone's notifications will appear here, with their app icons and time."
            } else {
                "Try another app, sender or keyword."
            },
            &icons::BELL,
            paint,
        ));
    }
    if ui.group_notifications_by_app {
        let mut groups: Vec<(String, Vec<&bridge::Notification>)> = Vec::new();
        for notification in records {
            let group_id = if notification.package.is_empty() {
                notification.app.clone()
            } else {
                notification.package.clone()
            };
            if let Some((_, items)) = groups.iter_mut().find(|(id, _)| *id == group_id) {
                items.push(notification);
            } else {
                groups.push((group_id, vec![notification]));
            }
        }
        for (group_id, items) in groups {
            let first = items[0];
            let collapsed = ui.collapsed_notification_apps.contains(&group_id);
            let toggle_id = group_id.clone();
            list = list.child(
                row()
                    .key(format!("notification-group-{group_id}"))
                    .w_full()
                    .px(12.0)
                    .py(8.0)
                    .gap(10.0)
                    .center_y()
                    .radius(11.0)
                    .continuous_corners()
                    .fill(paint.inset)
                    .hover(paint.hover_wash)
                    .focusable(true)
                    .role("button")
                    .label(format!("{} ({} notifications)", first.app, items.len()))
                    .child(
                        text(if collapsed { "▸" } else { "▾" })
                            .font(rune::TextStyle::new(12.0, 600.0))
                            .color(paint.subdued),
                    )
                    .child(
                        text(first.app.clone())
                            .grow(1.0)
                            .min_w(0.0)
                            .font(rune::TextStyle::new(12.0, 620.0))
                            .color(paint.t.text)
                            .truncate(),
                    )
                    .child(
                        text(format!("{}", items.len()))
                            .font(rune::TextStyle::new(11.0, 580.0))
                            .color(paint.subdued),
                    )
                    .on_press(move |ui: &mut Ui| {
                        if !ui.collapsed_notification_apps.remove(&toggle_id) {
                            ui.collapsed_notification_apps.insert(toggle_id.clone());
                        }
                    }),
            );
            if !collapsed {
                for notification in items {
                    list = list.child(notification_card(ui, notification, paint));
                }
            }
        }
        return list;
    }
    let mut day = String::new();
    let mut day_counts = std::collections::BTreeMap::<String, usize>::new();
    for notification in records {
        let stamp = notification_time::format(notification.timestamp_ms);
        if day != stamp.day_key {
            day = stamp.day_key.clone();
            let occurrence = {
                let count = day_counts.entry(day.clone()).or_insert(0);
                *count += 1;
                *count
            };
            let header_key = if occurrence == 1 {
                format!("notification-day-{day}")
            } else {
                format!("notification-day-{day}-{occurrence}")
            };
            list = list.child(
                row().key(header_key).w_full().h(26.0).center_y().child(
                    row()
                        .h(22.0)
                        .px(10.0)
                        .radius(7.0)
                        .continuous_corners()
                        .fill(paint.inset)
                        .center()
                        .child(
                            text(stamp.day.clone())
                                .font(rune::TextStyle::new(11.0, 580.0))
                                .color(paint.subdued),
                        ),
                ),
            );
        }
        list = list.child(notification_card(ui, notification, paint));
    }
    list
}

fn notification_card(ui: &Ui, notification: &bridge::Notification, paint: Paint) -> El {
    let stamp = notification_time::format(notification.timestamp_ms);
    let expanded = ui.expanded_notification.as_deref() == Some(notification.id.as_str());
    let mut message = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(5.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.0)
                .child(
                    text(notification.app.clone())
                        .grow(1.0)
                        .min_w(0.0)
                        .font(rune::TextStyle::new(11.0, 580.0))
                        .color(paint.subdued)
                        .truncate(),
                )
                .child(
                    text(stamp.time.clone())
                        .key(format!("notification-time-{}", notification.id))
                        .font(rune::TextStyle::new(11.0, 480.0))
                        .color(paint.faint)
                        .label(stamp.full.clone()),
                ),
        )
        .child(
            text(notification.title.clone())
                .w_full()
                .font(rune::TextStyle::new(13.0, 610.0))
                .color(paint.t.text)
                .max_lines(if expanded { 4 } else { 2 }),
        );
    if !notification.body.is_empty() {
        message = message.child(
            text(notification.body.clone())
                .w_full()
                .font(rune::TextStyle::new(12.0, 450.0))
                .color(paint.subdued)
                .max_lines(if expanded { 20 } else { 2 }),
        );
    }
    let otp_code = bridge::extract_otp_code(&notification.title, &notification.body);
    if expanded {
        message = message.child(
            text(stamp.full)
                .font(rune::TextStyle::new(10.0, 450.0))
                .color(paint.faint),
        );
    }
    if otp_code.is_some() || expanded {
        let mut actions = row().gap(8.0).center_y();
        if let Some(code) = otp_code {
            let copy_code = code.clone();
            actions = actions.child(compact_button(
                format!("copy-otp-{}", notification.id),
                format!("Copy {code}"),
                Some(&icons::COPY),
                paint,
                true,
                move |ui| {
                    let value = copy_code.clone();
                    match bridge::copy_to_clipboard(&value, true) {
                        Ok(()) => ui.show_notice("Copied verification code", NoticeKind::Success),
                        Err(e) => ui.show_notice(e, NoticeKind::Error),
                    };
                },
            ));
        }
        if expanded {
            let copy_text = if notification.body.is_empty() {
                notification.title.clone()
            } else {
                format!("{}\n{}", notification.title, notification.body)
            };
            actions = actions.child(icon_button(
                format!("copy-notif-{}", notification.id),
                "Copy notification text",
                &icons::COPY,
                paint,
                false,
                move |ui| {
                    match bridge::copy_to_clipboard(&copy_text, false) {
                        Ok(()) => ui.show_notice("Copied notification text", NoticeKind::Success),
                        Err(e) => ui.show_notice(e, NoticeKind::Error),
                    };
                },
            ));
            if !notification.key.is_empty() {
                let dismiss_key = notification.key.clone();
                actions = actions.child(icon_button(
                    format!("dismiss-notif-{}", notification.id),
                    "Dismiss notification",
                    &icons::CLOSE,
                    paint,
                    false,
                    move |ui| {
                        let key = dismiss_key.clone();
                        ui.operation_as(
                            "Dismissing notification",
                            "Notification dismissed",
                            move || bridge::dismiss_notification(&key),
                        );
                    },
                ));
            }
            if !notification.package.is_empty() {
                let mute_pkg = notification.package.clone();
                actions = actions.child(icon_button(
                    format!("mute-notif-{}", notification.id),
                    "Mute app",
                    &icons::BELL_OFF,
                    paint,
                    false,
                    move |ui| {
                        let pkg = mute_pkg.clone();
                        ui.operation_as("Muting app", "Muted app on phone", move || {
                            bridge::mute_notification_app(&pkg, true)
                        });
                    },
                ));
            }
        }
        message = message.child(actions);
        if expanded {
            let reply_target = if !notification.key.is_empty() {
                notification.key.clone()
            } else {
                notification.package.clone()
            };
            if !reply_target.is_empty() {
                message = message.child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .child(
                            row()
                                .role("textbox")
                                .grow(1.0)
                                .min_w(0.0)
                                .h(32.0)
                                .px(10.0)
                                .center_y()
                                .radius(8.0)
                                .continuous_corners()
                                .fill(paint.inset)
                                .child(
                                    text_input(&ui.notif_reply_input, type_::BODY)
                                        .key(format!("notif-reply-input-{}", notification.id))
                                        .w_full()
                                        .single_line()
                                        .placeholder("Write a reply...", paint.subdued)
                                        .color(paint.t.text)
                                        .caret(paint.accent, paint.accent.alpha(0.22))
                                        .on_edit(|ui: &mut Ui| &mut ui.notif_reply_input),
                                ),
                        )
                        .child(icon_button(
                            format!("reply-notif-{}", notification.id),
                            "Send reply",
                            &icons::SEND,
                            paint,
                            true,
                            move |ui| {
                                let txt = ui.notif_reply_input.text.trim().to_owned();
                                if txt.is_empty() {
                                    ui.show_notice("Enter a reply message", NoticeKind::Error);
                                } else {
                                    ui.notif_reply_input.replace_text("");
                                    ui.invoke_plugin(
                                        "telephony-sms",
                                        "reply_notif",
                                        format!("{reply_target}\n{txt}"),
                                        "Sending reply",
                                        "Reply sent through your phone",
                                    );
                                }
                            },
                        )),
                );
            }
        }
    }
    let id = notification.id.clone();
    row()
        .key(format!("notification-{}", notification.id))
        .w_full()
        .padding(15.0)
        .gap(14.0)
        .radius(15.0)
        .continuous_corners()
        .fill(if expanded { paint.selected } else { paint.card })
        .border(1.0, paint.line)
        .hover(paint.hover_wash)
        .press(paint.press_wash)
        .focusable(true)
        .role("button")
        .label(format!(
            "{}, {}, {}",
            notification.app, notification.title, stamp.time
        ))
        .child(notification_app_icon(ui, notification, paint))
        .child(message)
        .on_press(move |ui: &mut Ui| {
            ui.expanded_notification = if ui.expanded_notification.as_deref() == Some(id.as_str()) {
                None
            } else {
                Some(id.clone())
            };
        })
}

fn links(ui: &Ui, paint: Paint) -> El {
    let mut list = col().gap(8.0);
    let query = ui.search.text.trim().to_lowercase();
    let records = ui
        .snap
        .links
        .iter()
        .filter(|item| {
            query.is_empty()
                || [item.title.as_str(), item.url.as_str(), item.source.as_str()]
                    .iter()
                    .any(|field| field.to_lowercase().contains(&query))
        })
        .collect::<Vec<_>>();
    if records.is_empty() {
        list = list.child(empty_state(
            if query.is_empty() {
                "No shared links yet"
            } else {
                "No matching links"
            },
            if query.is_empty() {
                "Links sent from your phone appear here."
            } else {
                "Try a different title or address."
            },
            &icons::LINK,
            paint,
        ));
    } else {
        for item in records {
            let url = item.url.clone();
            let title = if item.title.chars().count() > 58 {
                format!("{}…", item.title.chars().take(57).collect::<String>())
            } else {
                item.title.clone()
            };
            let preview = if item.url.chars().count() > 70 {
                format!("{}…", item.url.chars().take(69).collect::<String>())
            } else {
                item.url.clone()
            };
            list = list.child(
                row()
                    .key(format!("link-{}", item.id))
                    .w_full()
                    .padding(13.0)
                    .gap(13.0)
                    .center_y()
                    .radius(12.0)
                    .continuous_corners()
                    .fill(paint.block)
                    .hover(paint.hover_wash)
                    .child(
                        el().size(36.0, 36.0)
                            .radius(10.0)
                            .continuous_corners()
                            .fill(paint.inset)
                            .center()
                            .child(icon(&icons::LINK, 18.0).color(paint.subdued)),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(5.0)
                            .child(
                                text(title)
                                    .font(rune::TextStyle::new(13.0, 590.0))
                                    .color(paint.t.text)
                                    .truncate(),
                            )
                            .child(
                                muted(format!("{} · {}", item.source, preview), paint)
                                    .truncate_middle(),
                            ),
                    )
                    .child(
                        row()
                            .gap(6.0)
                            .center_y()
                            .child(icon_button(
                                format!("copy-link-{}", item.id),
                                "Copy link",
                                &icons::COPY,
                                paint,
                                false,
                                {
                                    let copy_url = item.url.clone();
                                    move |ui| {
                                        match bridge::copy_to_clipboard(&copy_url, false) {
                                            Ok(()) => {
                                                ui.show_notice("Link copied", NoticeKind::Success)
                                            }
                                            Err(e) => ui.show_notice(e, NoticeKind::Error),
                                        };
                                    }
                                },
                            ))
                            .child(icon_button(
                                format!("open-{}", item.id),
                                "Open link",
                                &icons::ARROW_UP_RIGHT,
                                paint,
                                false,
                                move |ui| {
                                    let url = url.clone();
                                    ui.operation("Opening link", move || {
                                        bridge::open_external(&url)
                                    });
                                },
                            )),
                    ),
            );
        }
    }
    card(
        "links",
        paint,
        col()
            .gap(14.0)
            .child(share_link_block(ui, paint))
            .child(
                row()
                    .justify_between()
                    .center_y()
                    .child(section_heading(
                        &icons::LINK,
                        "Shared links",
                        "Links received from your phone",
                        paint,
                    ))
                    .child(if ui.snap.links.is_empty() {
                        el()
                    } else {
                        let confirming = ui.confirm.as_deref() == Some("links");
                        icon_button(
                            "clear-links",
                            if confirming {
                                "Confirm clear links"
                            } else {
                                "Clear links"
                            },
                            if confirming {
                                &icons::CHECK
                            } else {
                                &icons::TRASH
                            },
                            paint,
                            confirming,
                            |ui| {
                                if ui.confirm_action("links") {
                                    ui.operation("Clearing links", || {
                                        bridge::clear_history("links")
                                    });
                                }
                            },
                        )
                    }),
            )
            .child(list),
    )
}

fn share_link_block(ui: &Ui, paint: Paint) -> El {
    tonal_block(
        paint,
        col()
            .key("share-link")
            .w_full()
            .gap(10.0)
            .child(heading("Send a link", paint))
            .child(muted("Share a web address with the selected device.", paint).max_lines(2))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(10.0)
                    .child(
                        row()
                            .role("textbox")
                            .grow(1.0)
                            .min_w(0.0)
                            .h(34.0)
                            .px(12.0)
                            .center_y()
                            .fill(paint.inset)
                            .radius(10.0)
                            .continuous_corners()
                            .child(
                                text_input(&ui.share_link, type_::BODY)
                                    .key("share-link-input")
                                    .w_full()
                                    .single_line()
                                    .placeholder("https://example.org", paint.t.text_secondary)
                                    .label("Web address to share")
                                    .color(paint.t.text)
                                    .caret(paint.accent, paint.accent.alpha(0.22))
                                    .on_edit(|ui: &mut Ui| &mut ui.share_link),
                            ),
                    )
                    .child(action_button(
                        "share-link-submit",
                        "Send link",
                        Some(&icons::SEND),
                        paint,
                        true,
                        |ui| ui.send_shared_link(),
                    )),
            ),
    )
}

fn pairing(ui: &Ui, paint: Paint) -> El {
    let p = &ui.snap.pairing;
    let mut content = col().w_full().gap(16.0).child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .child(heading(
                if p.active {
                    "Scan to pair"
                } else {
                    "Phone connection"
                },
                paint,
            ))
            .child(tag(
                if p.paired { "Paired" } else { "Not paired" },
                paint,
                p.paired,
            )),
    );
    if p.active {
        let qr = el()
            .key("pairing-qr")
            .label("Temporary pairing QR code")
            .size(212.0, 212.0)
            .radius(12.0)
            .continuous_corners()
            .fill(Color::WHITE);
        let qr = if let Some(image) = &ui.pairing_qr {
            qr.pixels_fit(image.pixels(), SurfaceFit::Fit)
        } else {
            qr.center()
                .child(icon(&icons::QR_CODE, 40.0).color(paint.faint))
        };
        content = content.child(
            row().w_full().gap(18.0).center_y().child(qr).child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(12.0)
                    .child(
                        muted(
                            "Open Conduit on your phone, then choose Pair desktop > Scan QR code.",
                            paint,
                        )
                        .w_full()
                        .max_lines(3),
                    )
                    .child(
                        text("Or enter this code")
                            .font(rune::TextStyle::new(11.0, 470.0))
                            .color(paint.faint),
                    )
                    .child(
                        text(&p.code)
                            .font(rune::TextStyle::new(28.0, 650.0))
                            .color(paint.t.text),
                    )
                    .child(
                        text("Valid for two minutes")
                            .font(rune::TextStyle::new(11.0, 450.0))
                            .color(paint.faint),
                    )
                    .child(row().child(button(
                        "cancel-pair",
                        "Cancel pairing",
                        paint,
                        false,
                        |ui| {
                            ui.operation("Cancelling pairing", || {
                                bridge::daemon_command(&["pair", "cancel"]).map(|_| ())
                            })
                        },
                    ))),
            ),
        );
    } else {
        let phones = ui.snap.peers.iter().filter(|peer| peer.kind == "phone");
        if phones.clone().next().is_none() {
            content = content.child(
                muted(
                    "Connect your Android phone using a QR code or six-digit code.",
                    paint,
                )
                .max_lines(2),
            );
        }
        let phone_list: Vec<_> = phones.collect();
        let multi_phone = phone_list.len() > 1;
        let multi_peer = ui.snap.peers.len() > 1;
        let mut devices = col().key("paired-devices").w_full().gap(10.0);
        for peer in phone_list {
            let id = peer.id.clone();
            let (state, reachable) = peer_route_label(peer);
            let confirm_key = if multi_phone {
                format!("forget-peer-{id}")
            } else {
                "forget-pair".to_owned()
            };
            let confirming = ui.confirm.as_deref() == Some(confirm_key.as_str());
            let toggle_target = id.clone();
            let forget_target = id.clone();
            let send_target = id.clone();
            let click_id = id.clone();
            let click_name = peer.name.clone();
            let already_selected = peer.selected;
            let enabled = peer.enabled;
            let is_renaming = ui.renaming_peer.as_deref() == Some(id.as_str());
            let title_row = if is_renaming {
                let save_id = id.clone();
                row()
                    .gap(6.0)
                    .center_y()
                    .child(
                        row()
                            .w(170.0)
                            .h(30.0)
                            .px(8.0)
                            .center_y()
                            .radius(8.0)
                            .continuous_corners()
                            .fill(paint.inset)
                            .border(1.0, paint.accent.alpha(0.6))
                            .child(
                                text_input(&ui.rename_input, type_::BODY)
                                    .key(format!("pair-rename-input-{id}"))
                                    .w_full()
                                    .single_line()
                                    .placeholder("Device name", paint.subdued)
                                    .color(paint.t.text)
                                    .caret(paint.accent, paint.accent.alpha(0.22))
                                    .on_edit(|ui: &mut Ui| &mut ui.rename_input),
                            ),
                    )
                    .child(icon_button(
                        format!("pair-rename-save-{id}"),
                        "Save device name",
                        &icons::CHECK,
                        paint,
                        true,
                        move |ui| {
                            let next = ui.rename_input.text.clone();
                            ui.rename_peer(save_id.clone(), next);
                        },
                    ))
                    .child(icon_button(
                        format!("pair-rename-cancel-{id}"),
                        "Cancel rename",
                        &icons::CLOSE,
                        paint,
                        false,
                        |ui| {
                            ui.renaming_peer = None;
                        },
                    ))
            } else {
                let name_id = id.clone();
                let name_value = peer.name.clone();
                row().w_full().center_y().child(
                    row()
                        .key(format!("pair-name-{id}"))
                        .px(4.0)
                        .py(1.0)
                        .radius(6.0)
                        .continuous_corners()
                        .hover(paint.hover_wash)
                        .child(
                            text(peer.name.clone())
                                .font(rune::TextStyle::new(16.0, 620.0))
                                .color(paint.t.text)
                                .truncate(),
                        )
                        .on_press(move |ui: &mut Ui| {
                            ui.handle_peer_name_click(name_id.clone(), name_value.clone());
                        }),
                )
            };
            let mut peer_actions = row().gap(6.0).center_y();
            if multi_phone && reachable {
                peer_actions = peer_actions.child(icon_button(
                    format!("pair-send-{id}"),
                    "Send file",
                    &icons::SEND,
                    paint,
                    false,
                    move |ui| ui.open_picker_for(Some(&send_target)),
                ));
            }
            peer_actions = peer_actions
                .child(icon_button(
                    format!("pair-toggle-{id}"),
                    if enabled { "Disconnect" } else { "Connect" },
                    &icons::POWER,
                    paint,
                    !enabled,
                    move |ui| {
                        ui.peer_command(
                            if enabled { "disconnect" } else { "connect" },
                            toggle_target.clone(),
                        )
                    },
                ))
                .child(icon_button(
                    confirm_key.clone(),
                    if confirming {
                        "Confirm unpair"
                    } else {
                        "Forget device"
                    },
                    if confirming {
                        &icons::CHECK
                    } else {
                        &icons::TRASH
                    },
                    paint,
                    confirming,
                    move |ui| {
                        if !ui.confirm_action(&confirm_key) {
                            return;
                        }
                        if multi_phone {
                            ui.peer_command("forget", forget_target.clone());
                        } else {
                            ui.operation("Forgetting device", || {
                                bridge::daemon_command(&["pair", "forget"]).map(|_| ())
                            });
                        }
                    },
                ));
            let mut identity = col().grow(1.0).min_w(0.0).gap(5.0).child(title_row).child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(muted("Trusted phone", paint))
                    .child(tag(state, paint, reachable)),
            );
            let _ = click_name;
            if !is_renaming {
                identity = identity.on_press(move |ui: &mut Ui| {
                    ui.select_peer_from_card(click_id.clone(), already_selected);
                });
            }
            let focused = multi_peer && peer.selected;
            devices = devices.child(
                col()
                    .w_full()
                    .padding(14.0)
                    .radius(12.0)
                    .continuous_corners()
                    .fill(if focused { paint.selected } else { paint.block })
                    .border(
                        if focused { 1.5 } else { 1.0 },
                        if focused {
                            paint.accent.alpha(0.55)
                        } else {
                            paint.line
                        },
                    )
                    .child(
                        row()
                            .key(format!("paired-{id}"))
                            .w_full()
                            .center_y()
                            .gap(12.0)
                            .child(icon(&icons::SMARTPHONE, 25.0).color(if focused {
                                paint.accent
                            } else {
                                paint.subdued
                            }))
                            .child(identity)
                            .child(peer_actions),
                    ),
            );
        }
        content = content.child(devices).child(row().child(action_button(
            "start-pair",
            "Start pairing",
            Some(&icons::QR_CODE),
            paint,
            true,
            |ui| {
                ui.operation("Starting pairing", || {
                    bridge::daemon_command(&["pair", "start"]).map(|_| ())
                })
            },
        )));
    }
    content = content.child(
        muted(
            "Other computers paired with your phone appear automatically on Overview — no PC-to-PC pairing needed.",
            paint,
        )
        .w_full()
        .max_lines(2),
    );
    card("pairing", paint, content)
}

fn field(label: &str, edit: &TextEdit, paint: Paint, editable: fn(&mut Ui) -> &mut TextEdit) -> El {
    col()
        .gap(6.0)
        .w_full()
        .child(text(label).font(type_::LABEL).color(paint.subdued))
        .child(
            row()
                .role("textbox")
                .w_full()
                .min_h(36.0)
                .px(11.0)
                .center_y()
                .fill(paint.inset)
                .border(1.0, paint.line)
                .radius(9.0)
                .continuous_corners()
                .child(
                    text_input(edit, type_::BODY)
                        .w_full()
                        .single_line()
                        .color(paint.t.text)
                        .caret(paint.accent, paint.accent.alpha(0.22))
                        .on_edit(editable),
                ),
        )
}

fn transparency_at(x: f32, width: f32) -> u8 {
    if !x.is_finite() || !width.is_finite() || width <= 16.0 {
        return 0;
    }
    (((x - 8.0) / (width - 16.0)).clamp(0.0, 1.0) * 100.0).round() as u8
}

fn transparency_control(ui: &Ui, paint: Paint) -> El {
    let slider_width = 200.0;
    let slider = row()
        .key("transparency-slider")
        .size(slider_width, 28.0)
        .center_y()
        .role("slider")
        .label(format!(
            "Background transparency, {} percent",
            ui.transparency
        ))
        .focusable(true)
        .child(
            el().w((slider_width - 16.0) * f32::from(ui.transparency) / 100.0)
                .h(4.0)
                .radius(2.0)
                .fill(paint.accent),
        )
        .child(
            el().size(16.0, 16.0)
                .radius(8.0)
                .fill(paint.accent)
                .border(2.0, paint.card),
        )
        .child(
            el().grow(1.0)
                .min_w(0.0)
                .h(4.0)
                .radius(2.0)
                .fill(paint.line),
        )
        .on_drag(|s: &mut Ui, drag, tx| {
            if drag.phase == rune::Phase::Down {
                drag.data = f32::from(s.transparency);
            }
            let percent = if drag.cancelled() {
                drag.data as u8
            } else {
                transparency_at(drag.x, drag.w)
            };
            s.set_transparency(percent, drag.phase == rune::Phase::Up && !drag.cancelled());
            tx.instant();
        })
        .on_step(|s: &mut Ui, delta, tx| {
            s.set_transparency(
                (i32::from(s.transparency) + delta).clamp(0, 100) as u8,
                true,
            );
            tx.instant();
        })
        .on_step_limit(|s: &mut Ui, maximum, tx| {
            s.set_transparency(if maximum { 100 } else { 0 }, true);
            tx.instant();
        });
    row()
        .w_full()
        .center_y()
        .justify_between()
        .gap(16.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(heading("Background transparency", paint))
                .child(muted("Adjust backdrop opacity", paint)),
        )
        .child(
            row().center_y().gap(12.0).child(slider).child(
                text(format!("{}%", ui.transparency))
                    .key("transparency-value")
                    .w(36.0)
                    .align(rune::Align::End)
                    .font(rune::TextStyle::new(12.5, 600.0))
                    .color(paint.t.text),
            ),
        )
}

fn notification_history_settings(ui: &Ui, paint: Paint) -> El {
    let mut presets = row()
        .gap(3.0)
        .padding(3.0)
        .radius(10.0)
        .continuous_corners()
        .fill(paint.inset);
    for (days, label) in [("7", "7d"), ("30", "30d"), ("90", "90d"), ("0", "Off")] {
        presets = presets.child(segment(
            format!("retention-{days}"),
            label,
            ui.notification_retention.text.trim() == days,
            paint,
            move |s| {
                s.notification_retention.replace_text(days);
                s.save_settings();
            },
        ));
    }
    let retention_row = col().w_full().gap(8.0).child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .gap(12.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(heading("Keep desktop history", paint))
                    .child(
                        muted(
                            "Automatically remove older desktop records (0 disables cleanup)",
                            paint,
                        )
                        .max_lines(2),
                    ),
            )
            .child(
                row()
                    .center_y()
                    .gap(8.0)
                    .child(
                        row()
                            .role("textbox")
                            .w(60.0)
                            .h(34.0)
                            .px(10.0)
                            .center_y()
                            .fill(paint.inset)
                            .border(1.0, paint.line)
                            .radius(9.0)
                            .continuous_corners()
                            .child(
                                text_input(&ui.notification_retention, type_::BODY)
                                    .key("notification-retention-days")
                                    .w_full()
                                    .single_line()
                                    .color(paint.t.text)
                                    .caret(paint.accent, paint.accent.alpha(0.22))
                                    .label("Notification history retention in days")
                                    .on_edit(|s: &mut Ui| &mut s.notification_retention),
                            ),
                    )
                    .child(text("days").font(type_::BODY).color(paint.subdued))
                    .child(presets),
            ),
    );
    let otp_row = row()
        .w_full()
        .center_y()
        .justify_between()
        .gap(12.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(heading("Auto-copy verification codes", paint))
                .child(
                    muted(
                        "Copy one-time codes privately without saving to Windows clipboard history",
                        paint,
                    )
                    .max_lines(2),
                ),
        )
        .child(preference_toggle(
            "toggle-auto-copy-otp",
            "Toggle auto-copy verification codes",
            ui.auto_copy_otp,
            paint,
            |s| {
                s.auto_copy_otp = !s.auto_copy_otp;
                s.save_settings();
            },
        ));
    settings_group(
        "settings-notification-history",
        Some("Notifications"),
        None,
        paint,
        vec![retention_row, otp_row],
    )
}

fn settings(ui: &Ui, paint: Paint) -> El {
    let mut proxy_modes = row()
        .gap(3.0)
        .padding(3.0)
        .radius(10.0)
        .continuous_corners()
        .fill(paint.inset);
    for (mode, label) in [
        ("direct", "No proxy"),
        ("system", "System proxy"),
        ("manual", "SOCKS5"),
    ] {
        let selected = ui.proxy_mode == mode;
        proxy_modes = proxy_modes.child(segment(
            format!("proxy-{mode}"),
            label,
            selected,
            paint,
            move |ui| {
                ui.proxy_mode = mode.to_owned();
                if mode != "manual" || !ui.manual_proxy.text.trim().is_empty() {
                    ui.save_settings();
                }
            },
        ));
    }
    let mut appearance = row()
        .gap(3.0)
        .padding(3.0)
        .radius(10.0)
        .continuous_corners()
        .fill(paint.inset);
    for (mode, label) in [("system", "System"), ("light", "Light"), ("dark", "Dark")] {
        appearance = appearance.child(segment(
            format!("appearance-{mode}"),
            label,
            ui.appearance == mode,
            paint,
            move |ui| match bridge::save_theme_preference(mode) {
                Ok(()) => {
                    ui.appearance = mode.into();
                    ui.backdrop_active = window_material::apply(ui.material, mode, ui.transparency);
                    #[cfg(windows)]
                    if let Err(error) = window_icon::update_appearance(mode) {
                        ui.show_notice(
                            format!("Could not update window appearance: {error}"),
                            NoticeKind::Error,
                        );
                    }
                }
                Err(error) => {
                    ui.show_notice(error, NoticeKind::Error);
                }
            },
        ));
    }
    let mut materials = row()
        .gap(3.0)
        .padding(3.0)
        .radius(10.0)
        .continuous_corners()
        .fill(paint.inset);
    for (material, label) in [
        (window_material::Material::Acrylic, "Acrylic"),
        (window_material::Material::Mica, "Mica"),
        (window_material::Material::Solid, "Solid"),
    ] {
        materials = materials.child(segment(
            format!("material-{}", material.name()),
            label,
            ui.material == material,
            paint,
            move |ui| ui.set_material(material),
        ));
    }
    let mut languages = row()
        .gap(3.0)
        .padding(3.0)
        .radius(10.0)
        .continuous_corners()
        .fill(paint.inset);
    for (pref, label) in [("system", "System"), ("en", "English"), ("zh", "简体中文")] {
        languages = languages.child(segment(
            format!("language-{pref}"),
            label,
            ui.language == pref,
            paint,
            move |ui| ui.set_language(pref),
        ));
    }
    let appearance_card = settings_group(
        "settings-appearance",
        Some("Appearance"),
        None,
        paint,
        vec![
            row()
                .w_full()
                .center_y()
                .justify_between()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(heading("Theme", paint))
                        .child(muted("Follow Windows or pick light/dark", paint)),
                )
                .child(appearance),
            row()
                .w_full()
                .center_y()
                .justify_between()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(heading("Language", paint))
                        .child(muted("Follow Windows language or choose manually", paint)),
                )
                .child(languages),
            row()
                .w_full()
                .center_y()
                .justify_between()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(heading("Window material", paint))
                        .child(muted(
                            if ui.backdrop_active {
                                "Native Windows backdrop"
                            } else {
                                "Solid fallback when transparency is unavailable"
                            },
                            paint,
                        )),
                )
                .child(materials),
            transparency_control(ui, paint),
        ],
    );

    let mut relay_modes = row()
        .gap(3.0)
        .padding(3.0)
        .radius(10.0)
        .continuous_corners()
        .fill(paint.inset);
    for (mode, label) in [("default", "Auto"), ("custom", "Custom"), ("off", "Off")] {
        relay_modes = relay_modes.child(segment(
            format!("relay-{mode}"),
            label,
            ui.relay_mode == mode,
            paint,
            move |ui| {
                ui.relay_mode = mode.to_owned();
                if mode != "custom" || !ui.parsed_relays().is_empty() {
                    ui.save_settings();
                }
            },
        ));
    }
    let relay_subtitle = if ui.relay_mode == "off" {
        "Relay parking disabled (LAN / Tailscale / iroh only)"
    } else {
        "Self-hosted relays sync automatically to paired Android phones"
    };
    let mut connection_rows = vec![
        row()
            .w_full()
            .center_y()
            .justify_between()
            .gap(12.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(heading("Relay servers", paint))
                    .child(muted(relay_subtitle, paint).max_lines(2)),
            )
            .child(relay_modes),
    ];
    if ui.relay_mode == "custom" {
        connection_rows.push(
            col()
                .w_full()
                .gap(6.0)
                .child(field("Custom relays (host:port)", &ui.relays, paint, |s| {
                    &mut s.relays
                }))
                .child(
                    muted(
                        "Separate multiple servers with commas or semicolons, e.g. relay.example.com:41113",
                        paint,
                    )
                    .max_lines(2),
                ),
        );
    }
    connection_rows.push(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .gap(12.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(heading("Proxy route", paint))
                    .child(
                        muted(
                            "LAN on the same network; off-LAN uses Tailscale or relay",
                            paint,
                        )
                        .max_lines(2),
                    ),
            )
            .child(proxy_modes),
    );
    if ui.proxy_mode == "manual" {
        connection_rows.push(field("SOCKS5 URL", &ui.manual_proxy, paint, |s| {
            &mut s.manual_proxy
        }));
    }
    let connection_card = settings_group(
        "settings",
        Some("Connection & network"),
        None,
        paint,
        connection_rows,
    );

    let mut file_rows = vec![
        col()
            .w_full()
            .gap(10.0)
            .child(field("Receive folder", &ui.receive_dir, paint, |s| {
                &mut s.receive_dir
            }))
            .child(
                row()
                    .gap(8.0)
                    .child(action_button(
                        "browse-receive-folder",
                        "Choose folder",
                        Some(&icons::FOLDER),
                        paint,
                        false,
                        |ui| ui.pick_receive_dir(),
                    ))
                    .child(action_button(
                        "folder-received",
                        "Open downloads",
                        Some(&icons::EXTERNAL_LINK),
                        paint,
                        false,
                        |ui| ui.operation("Opening downloads", || bridge::open_folder("received")),
                    )),
            ),
        row()
            .w_full()
            .center_y()
            .justify_between()
            .gap(12.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(heading("System tray icon", paint))
                    .child(muted("Keep Conduit available in the background", paint)),
            )
            .child(preference_toggle(
                "toggle-tray",
                "Toggle system tray icon",
                ui.tray_icon,
                paint,
                |s| {
                    s.tray_icon = !s.tray_icon;
                    s.save_settings();
                },
            )),
        row()
            .w_full()
            .center_y()
            .justify_between()
            .gap(12.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(heading("Clipboard file bridge (Ctrl+C)", paint))
                    .child(
                        muted(
                            "Send copied Explorer files automatically to your connected phone",
                            paint,
                        )
                        .max_lines(2),
                    ),
            )
            .child(preference_toggle(
                "toggle-clipboard-files",
                "Toggle clipboard file bridge",
                ui.clipboard_files,
                paint,
                |s| {
                    s.clipboard_files = !s.clipboard_files;
                    s.save_settings();
                },
            )),
        row()
            .w_full()
            .center_y()
            .justify_between()
            .gap(12.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(heading("LocalSend nearby sharing", paint))
                    .child(
                        muted(
                            "Discover and share files with nearby LocalSend devices on local Wi-Fi",
                            paint,
                        )
                        .max_lines(2),
                    ),
            )
            .child(preference_toggle(
                "toggle-localsend",
                "Toggle LocalSend v2.1 LAN interop",
                ui.localsend_enabled,
                paint,
                |s| {
                    s.localsend_enabled = !s.localsend_enabled;
                    s.save_settings();
                },
            )),
    ];
    if ui.snap.settings.localsend_enabled {
        let mut ls_col = col().w_full().gap(8.0).child(heading(
            &format!("LocalSend peers ({})", ui.snap.localsend_peers.len()),
            paint,
        ));
        if ui.snap.localsend_peers.is_empty() {
            ls_col = ls_col.child(muted(
                "Ready on local Wi-Fi — no nearby LocalSend devices found yet",
                paint,
            ));
        } else {
            for peer in &ui.snap.localsend_peers {
                let target = format!("{}:{}", peer.ip, peer.port);
                let sub = if peer.device_model.is_empty() {
                    target.clone()
                } else {
                    format!("{}  /  {}", peer.device_model, target)
                };
                ls_col = ls_col.child(
                    row()
                        .key(format!("ls-peer-{}", peer.fingerprint))
                        .w_full()
                        .center_y()
                        .gap(10.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(10.0)
                        .continuous_corners()
                        .fill(paint.block)
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(&peer.alias)
                                        .font(rune::TextStyle::new(12.0, 600.0))
                                        .color(paint.t.text)
                                        .truncate(),
                                )
                                .child(
                                    text(sub)
                                        .font(rune::TextStyle::new(10.0, 450.0))
                                        .color(paint.faint)
                                        .truncate(),
                                ),
                        )
                        .child(icon_button(
                            format!("ls-send-{}", peer.fingerprint),
                            "Send file",
                            &icons::SEND,
                            paint,
                            false,
                            move |ui| ui.send_localsend(target.clone()),
                        )),
                );
            }
        }
        file_rows.push(ls_col);
    }
    let files_card = settings_group(
        "settings-files",
        Some("Files & background"),
        None,
        paint,
        file_rows,
    );

    let dirty = ui.has_unsaved_settings();
    let mut footer_actions = row().gap(8.0).center_y();
    if dirty {
        footer_actions =
            footer_actions.child(button("discard-settings", "Discard", paint, false, |ui| {
                ui.discard_settings_changes()
            }));
    }
    footer_actions = footer_actions.child(action_button(
        "save-settings",
        "Save settings",
        Some(&icons::CHECK),
        paint,
        dirty,
        |ui| ui.save_settings(),
    ));
    let footer = row()
        .key("settings-footer")
        .w_full()
        .pt(4.0)
        .center_y()
        .justify_between()
        .child(
            row()
                .gap(7.0)
                .center_y()
                .child(el().size(6.0, 6.0).radius(3.0).fill(if dirty {
                    paint.accent
                } else {
                    paint.green
                }))
                .child(
                    text(if dirty {
                        "You have unsaved changes"
                    } else {
                        "All changes saved"
                    })
                    .font(type_::LABEL)
                    .color(if dirty { paint.t.text } else { paint.faint }),
                ),
        )
        .child(footer_actions);

    col()
        .w_full()
        .gap(18.0)
        .child(appearance_card)
        .child(notification_history_settings(ui, paint))
        .child(connection_card)
        .child(files_card)
        .child(diagnostics_and_updates_card(ui, paint))
        .child(windows_integration(ui, paint))
        .child(footer)
}

fn diagnostics_and_updates_card(ui: &Ui, paint: Paint) -> El {
    let has_checks = !ui.snap.doctor_checks.is_empty();
    let mut doctor_btns = row().gap(6.0).center_y();
    if has_checks {
        doctor_btns = doctor_btns.child(button(
            "toggle-doctor",
            if ui.doctor_open { "Hide" } else { "Show" },
            paint,
            false,
            |ui| ui.doctor_open = !ui.doctor_open,
        ));
    }
    doctor_btns = doctor_btns.child(button("run-doctor", "Run check", paint, false, |ui| {
        ui.run_doctor()
    }));
    let mut doctor_col = col().w_full().gap(8.0).child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .gap(12.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(heading("Connection Doctor", paint))
                    .child(muted(
                        "Check Wi-Fi, Windows Firewall, VPN, and USB cable status",
                        paint,
                    )),
            )
            .child(doctor_btns),
    );
    if !has_checks {
        doctor_col = doctor_col.child(
            text("No diagnostics run yet.")
                .font(rune::TextStyle::new(11.0, 450.0))
                .color(paint.faint),
        );
    } else if !ui.doctor_open {
        let ok_count = ui
            .snap
            .doctor_checks
            .iter()
            .filter(|c| c.severity == "ok")
            .count();
        let total = ui.snap.doctor_checks.len();
        doctor_col = doctor_col.child(
            text(format!("{ok_count}/{total} checks passed"))
                .font(rune::TextStyle::new(11.0, 520.0))
                .color(paint.faint),
        );
    } else {
        for check in &ui.snap.doctor_checks {
            let dot = match check.severity.as_str() {
                "ok" => paint.green,
                "warn" => paint.accent,
                _ => paint.danger,
            };
            let mut item_col = col()
                .w_full()
                .gap(3.0)
                .px(12.0)
                .py(8.0)
                .radius(10.0)
                .continuous_corners()
                .fill(paint.block)
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(el().size(7.0, 7.0).radius(4.0).fill(dot))
                        .child(
                            text(format!("{} · {}", check.title, check.detail))
                                .font(rune::TextStyle::new(12.0, 550.0))
                                .color(paint.t.text),
                        ),
                );
            if !check.hint.is_empty() {
                item_col = item_col.child(
                    text(&check.hint)
                        .font(rune::TextStyle::new(10.5, 450.0))
                        .color(paint.faint),
                );
            }
            doctor_col = doctor_col.child(item_col);
        }
    }

    let usb = &ui.snap.usb_adb;
    let usb_summary = if usb.summary.is_empty() {
        "Sync directly over a USB cable when Wi-Fi is unavailable"
    } else {
        usb.summary.as_str()
    };
    let usb_row = row()
        .w_full()
        .center_y()
        .justify_between()
        .gap(12.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(heading("USB cable connection", paint))
                .child(muted(usb_summary, paint)),
        )
        .child(
            row()
                .gap(6.0)
                .child(button("usb-refresh", "Detect", paint, false, |ui| {
                    ui.refresh_usb_adb()
                }))
                .child(if usb.reverse_active {
                    button("usb-clear", "Disconnect USB", paint, false, |ui| {
                        ui.clear_usb_tunnel()
                    })
                } else {
                    button("usb-setup", "Set up USB link", paint, true, |ui| {
                        ui.setup_usb_tunnel()
                    })
                }),
        );

    let upd = &ui.snap.update_status;
    let upd_headline = if !upd.error.is_empty() {
        format!("v{} — Check failed: {}", upd.current_version, upd.error)
    } else if upd.update_available && !upd.latest_version.is_empty() {
        let via = if upd.source.starts_with("peer") {
            " (peer hint)"
        } else {
            ""
        };
        format!(
            "Update available: v{} (current v{}){via}",
            upd.latest_version, upd.current_version
        )
    } else if !upd.latest_version.is_empty() {
        format!("Up to date on v{}", upd.current_version)
    } else {
        format!("Current version: v{}", upd.current_version)
    };
    let mut upd_col = col().w_full().gap(6.0).child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .gap(12.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(heading("Updates", paint))
                    .child(muted(&upd_headline, paint)),
            )
            .child(
                row()
                    .gap(6.0)
                    .child(button(
                        "check-updates",
                        "Check for updates",
                        paint,
                        false,
                        |ui| ui.check_updates(),
                    ))
                    .child(if upd.update_available && !upd.release_url.is_empty() {
                        let url = upd.release_url.clone();
                        button("open-release", "Open release", paint, true, move |ui| {
                            ui.open_release_url(url.clone())
                        })
                    } else {
                        el()
                    }),
            ),
    );
    if !upd.sha256.is_empty() {
        upd_col = upd_col.child(
            text(format!("SHA-256: {}", upd.sha256))
                .font(rune::TextStyle::new(10.0, 450.0))
                .color(paint.faint)
                .truncate(),
        );
    }
    if !upd.notes.is_empty() && upd.update_available {
        upd_col = upd_col.child(muted(&upd.notes, paint));
    }

    settings_group(
        "diagnostics-updates",
        Some("Diagnostics & updates"),
        None,
        paint,
        vec![doctor_col, usb_row, upd_col],
    )
}

fn windows_integration(ui: &Ui, paint: Paint) -> El {
    settings_group(
        "windows-integration",
        Some("Windows integration"),
        None,
        paint,
        vec![
            row()
                .w_full()
                .center_y()
                .justify_between()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(heading("Start with Windows", paint))
                        .child(muted(
                            "Run the Conduit background service on sign-in",
                            paint,
                        )),
                )
                .child(preference_toggle(
                    "autostart",
                    "Toggle Windows autostart",
                    ui.snap.settings.autostart,
                    paint,
                    |ui| {
                        let cmd = if ui.snap.settings.autostart {
                            "remove"
                        } else {
                            "install"
                        };
                        ui.operation("Updating startup", move || {
                            bridge::daemon_command(&["autostart", cmd]).map(|_| ())
                        });
                    },
                )),
            row()
                .w_full()
                .center_y()
                .justify_between()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(heading("Explorer Send to phone", paint))
                        .child(muted("Add Conduit to the Windows context menu", paint)),
                )
                .child(preference_toggle(
                    "explorer",
                    "Toggle Explorer Send to phone",
                    ui.snap.settings.explorer,
                    paint,
                    |ui| {
                        let cmd = if ui.snap.settings.explorer {
                            "remove"
                        } else {
                            "install"
                        };
                        ui.operation("Updating Explorer", move || {
                            bridge::daemon_command(&["explorer", cmd]).map(|_| ())
                        });
                    },
                )),
            row()
                .w_full()
                .center_y()
                .justify_between()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(heading("Local data", paint))
                        .child(muted("Open Conduit configuration and log files", paint)),
                )
                .child(button(
                    "data-folder",
                    "Open data folder",
                    paint,
                    false,
                    |ui| ui.operation("Opening data folder", || bridge::open_folder("data")),
                )),
        ],
    )
}

fn about(ui: &Ui, paint: Paint) -> El {
    card(
        "about",
        paint,
        col()
            .gap(14.0)
            .child(tonal_block(
                paint,
                row()
                    .center_y()
                    .gap(14.0)
                    .child(
                        el().size(54.0, 54.0)
                            .radius(14.0)
                            .continuous_corners()
                            .fill(paint.selected)
                            .center()
                            .child(icon(&icons::CONDUIT, 27.0).color(paint.accent)),
                    )
                    .child(
                        col()
                            .gap(5.0)
                            .child(
                                text("Conduit for Windows")
                                    .font(rune::TextStyle::new(19.0, 660.0))
                                    .color(paint.t.text),
                            )
                            .child(muted(
                                format!("Version {}", env!("CARGO_PKG_VERSION")),
                                paint,
                            )),
                    ),
            ))
            .child(tonal_block(
                paint,
                col()
                    .w_full()
                    .gap(10.0)
                    .child(
                        muted(
                            "Securely transfer files, notifications and links between Windows and Android.",
                            paint,
                        )
                        .max_lines(2),
                    )
                    .child(row().child(tag(
                        if ui.snap.daemon_available {
                            "Background service available"
                        } else {
                            "Background service unavailable"
                        },
                        paint,
                        ui.snap.daemon_available,
                    )))
                    .child(
                        muted(
                            format!("Data directory: {}", bridge::data_dir().display()),
                            paint,
                        )
                        .truncate_middle(),
                    ),
            ))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .justify_between()
                    .child(eyebrow("PROJECT", paint))
                    .child(action_button(
                        "about-github",
                        "GitHub",
                        Some(&icons::ARROW_UP_RIGHT),
                        paint,
                        false,
                        |ui| {
                            ui.operation("Opening GitHub", || {
                                bridge::open_external("https://github.com/nonlog/Conduit")
                            })
                        },
                    )),
            ),
    )
}

fn peer_route_label(peer: &bridge::PeerDevice) -> (&'static str, bool) {
    if !peer.enabled || peer.state == "paused" {
        return ("Paused", false);
    }
    let route = peer.route.to_ascii_lowercase();
    match peer.state.as_str() {
        "connected" if route.contains("usb") => ("USB", true),
        "connected" if route.contains("lan") => ("LAN", true),
        "connected" if route.contains("tailscale") => ("Tailscale", true),
        "connected" if route.contains("relay") => ("Relay", true),
        "connected" => ("Connected", true),
        _ if matches!(peer.phone_route.as_str(), "lan" | "relay" | "online") => {
            ("Online via phone", true)
        }
        "connecting" => ("Connecting", false),
        _ => ("Offline", false),
    }
}

fn target_device_bar(ui: &Ui, paint: Paint) -> El {
    let mut chips = row().key("target-device-chips").gap(6.0).center_y();
    for peer in &ui.snap.peers {
        let id = peer.id.clone();
        let (state, reachable) = peer_route_label(peer);
        let label = if reachable {
            format!("{} - {}", peer.name, state)
        } else {
            format!("{} - Offline", peer.name)
        };
        chips = chips.child(button(
            format!("transfer-target-{id}"),
            label,
            paint,
            peer.selected,
            move |ui| ui.peer_command("select", id.clone()),
        ));
    }
    tonal_block(
        paint,
        row()
            .key("target-device-bar")
            .w_full()
            .center_y()
            .gap(10.0)
            .child(icon(&icons::SMARTPHONE, 15.0).color(paint.subdued))
            .child(chips),
    )
}

fn other_computers(ui: &Ui, paint: Paint) -> El {
    let multi_phone = ui
        .snap
        .peers
        .iter()
        .filter(|peer| peer.kind == "phone")
        .count()
        > 1;
    let show_all = multi_phone;
    let peers: Vec<_> = if show_all {
        ui.snap.peers.iter().collect()
    } else {
        ui.snap
            .peers
            .iter()
            .filter(|peer| peer.kind == "desktop")
            .collect()
    };
    let online = peers.iter().filter(|peer| peer_route_label(peer).1).count();
    let mut rows = col().key("other-computer-rows").w_full().gap(10.0);
    for peer in peers {
        let (state, reachable) = peer_route_label(peer);
        let id = peer.id.clone();
        let is_phone = peer.kind == "phone";
        let is_renaming = ui.renaming_peer.as_deref() == Some(id.as_str());
        let name_row = if is_renaming {
            let save_id = id.clone();
            row()
                .gap(6.0)
                .center_y()
                .child(
                    row()
                        .w(170.0)
                        .h(30.0)
                        .px(8.0)
                        .center_y()
                        .radius(8.0)
                        .continuous_corners()
                        .fill(paint.inset)
                        .border(1.0, paint.accent.alpha(0.6))
                        .child(
                            text_input(&ui.rename_input, type_::BODY)
                                .key(format!("rename-input-{id}"))
                                .w_full()
                                .single_line()
                                .placeholder("Device name", paint.subdued)
                                .color(paint.t.text)
                                .caret(paint.accent, paint.accent.alpha(0.22))
                                .on_edit(|ui: &mut Ui| &mut ui.rename_input),
                        ),
                )
                .child(icon_button(
                    format!("rename-save-{id}"),
                    "Save device name",
                    &icons::CHECK,
                    paint,
                    true,
                    move |ui| {
                        let next = ui.rename_input.text.clone();
                        ui.rename_peer(save_id.clone(), next);
                    },
                ))
                .child(icon_button(
                    format!("rename-cancel-{id}"),
                    "Cancel rename",
                    &icons::CLOSE,
                    paint,
                    false,
                    |ui| {
                        ui.renaming_peer = None;
                    },
                ))
        } else {
            let name_id = id.clone();
            let name_value = peer.name.clone();
            row().w_full().center_y().child(
                row()
                    .key(format!("peer-name-{id}"))
                    .px(4.0)
                    .py(1.0)
                    .radius(6.0)
                    .continuous_corners()
                    .hover(paint.hover_wash)
                    .child(
                        text(peer.name.clone())
                            .font(rune::TextStyle::new(14.0, 600.0))
                            .color(paint.t.text)
                            .truncate(),
                    )
                    .on_press(move |ui: &mut Ui| {
                        ui.handle_peer_name_click(name_id.clone(), name_value.clone());
                    }),
            )
        };
        let mut detail = row()
            .gap(8.0)
            .center_y()
            .child(tag(state, paint, reachable));
        if !is_phone
            && state != "Online via phone"
            && matches!(peer.phone_route.as_str(), "lan" | "relay" | "online")
        {
            detail = detail.child(muted("Online via phone", paint));
        }
        if is_phone && peer.notifications_muted {
            detail = detail.child(muted("Notifications off", paint));
        }
        let identity = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(6.0)
            .child(name_row)
            .child(detail);
        let mut actions = row().gap(6.0).center_y();
        if !is_renaming && is_phone {
            let notif_id = id.clone();
            let muted = peer.notifications_muted;
            let (notif_label, notif_icon, notif_action) = if muted {
                ("Sync notifications", &icons::BELL_OFF, "notifications-on")
            } else {
                ("Mute notifications", &icons::BELL, "notifications-off")
            };
            actions = actions.child(icon_button(
                format!("notif-peer-{id}"),
                notif_label,
                notif_icon,
                paint,
                muted,
                move |ui| ui.peer_command(notif_action, notif_id.clone()),
            ));
        }
        if !is_renaming && is_phone && reachable {
            let ring_id = id.clone();
            let ringing = ui.is_peer_ringing(&id);
            actions = actions.child(icon_button(
                format!("ring-peer-{id}"),
                if ringing {
                    "Stop ringing"
                } else {
                    "Ring phone"
                },
                if ringing {
                    &icons::SQUARE
                } else {
                    &icons::VOLUME_2
                },
                paint,
                ringing,
                move |ui| ui.ring_phone(Some(ring_id.clone()), ringing),
            ));
        }
        let target_file = id.clone();
        actions = actions.child(icon_button(
            format!("send-peer-{id}"),
            "Send file",
            &icons::SEND,
            paint,
            false,
            move |ui| ui.open_picker_for(Some(&target_file)),
        ));
        let target = id.clone();
        let (toggle, action) = if peer.enabled {
            ("Disconnect", "disconnect")
        } else {
            ("Connect", "connect")
        };
        actions = actions.child(icon_button(
            format!("toggle-peer-{id}"),
            toggle,
            &icons::POWER,
            paint,
            !peer.enabled,
            move |ui| ui.peer_command(action, target.clone()),
        ));
        let mut main_area = row()
            .grow(1.0)
            .min_w(0.0)
            .center_y()
            .gap(12.0)
            .child(
                el().size(36.0, 36.0)
                    .radius(10.0)
                    .continuous_corners()
                    .fill(if peer.selected {
                        paint.accent.alpha(0.14)
                    } else {
                        paint.inset
                    })
                    .center()
                    .child(
                        icon(
                            if is_phone {
                                &icons::SMARTPHONE
                            } else {
                                &icons::MONITOR
                            },
                            18.0,
                        )
                        .color(if peer.selected {
                            paint.accent
                        } else {
                            paint.subdued
                        }),
                    ),
            )
            .child(identity);
        if !is_renaming {
            let click_id = id.clone();
            let already_selected = peer.selected;
            main_area = main_area
                .key(format!("peer-main-{id}"))
                .on_press(move |ui: &mut Ui| {
                    ui.select_peer_from_card(click_id.clone(), already_selected);
                });
        }
        let mut card_row = col()
            .w_full()
            .padding(12.0)
            .radius(12.0)
            .continuous_corners()
            .fill(if peer.selected {
                paint.selected
            } else {
                paint.block
            })
            .border(
                if peer.selected { 1.5 } else { 1.0 },
                if peer.selected {
                    paint.accent.alpha(0.55)
                } else {
                    paint.line
                },
            );
        if !peer.selected {
            card_row = card_row.hover(paint.hover_wash);
        }
        rows = rows.child(
            card_row.child(
                row()
                    .key(format!("peer-row-{id}"))
                    .w_full()
                    .center_y()
                    .gap(10.0)
                    .child(main_area)
                    .child(actions),
            ),
        );
    }
    let (heading_icon, title, subtitle) = if show_all {
        (
            &icons::SMARTPHONE,
            "Paired devices",
            "Click a device to focus · double-click name to rename",
        )
    } else {
        (
            &icons::MONITOR,
            "Other computers",
            "Synced from your phone · direct encrypted transfer",
        )
    };
    card(
        "other-computers",
        paint,
        col()
            .w_full()
            .gap(12.0)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .justify_between()
                    .child(section_heading(heading_icon, title, subtitle, paint))
                    .child(tag(format!("{online} online"), paint, online > 0)),
            )
            .child(rows),
    )
}

fn clipboard_page(ui: &Ui, paint: Paint) -> El {
    let mut filter_segments = row()
        .key("clipboard-filters")
        .gap(3.0)
        .padding(3.0)
        .radius(11.0)
        .continuous_corners()
        .fill(paint.inset);
    for filter in ClipboardFilter::ALL {
        let active = ui.clipboard_filter == filter;
        filter_segments = filter_segments.child(segment(
            filter.key(),
            filter.label(),
            active,
            paint,
            move |ui| {
                ui.clipboard_filter = filter;
            },
        ));
    }
    let mut filter_bar = row().gap(8.0).center_y().child(filter_segments);
    if !ui.snap.clipboard.is_empty() {
        let confirming = ui.confirm.as_deref() == Some("clipboard");
        filter_bar = filter_bar.child(icon_button(
            "clear-clipboard",
            if confirming {
                "Confirm clear clipboard history"
            } else {
                "Clear clipboard history"
            },
            if confirming {
                &icons::CHECK
            } else {
                &icons::TRASH
            },
            paint,
            confirming,
            |ui| {
                if ui.confirm.as_deref() == Some("clipboard") {
                    ui.confirm = None;
                    ui.operation_as(
                        "Clearing clipboard history",
                        "Clipboard history cleared",
                        bridge::clear_clipboard_history,
                    );
                } else {
                    ui.confirm = Some("clipboard".into());
                }
            },
        ));
    }
    let entries = surfaces::clipboard_entries(&ui.snap, ui.clipboard_filter, &ui.search.text);
    let mut list = col().gap(8.0);
    if entries.is_empty() {
        list = list.child(empty_state(
            if ui.search.text.trim().is_empty() {
                "Clipboard history is empty"
            } else {
                "No matching clipboard items"
            },
            if ui.search.text.trim().is_empty() {
                "Synced clipboard text and images between your devices will appear here."
            } else {
                "Try another search term or switch the filter."
            },
            &icons::COPY,
            paint,
        ));
    } else {
        for entry in entries.into_iter().take(100) {
            let is_image = entry.kind == "image";
            let glyph = if is_image {
                &icons::FILE_IMAGE
            } else {
                &icons::FILE_TEXT
            };
            let dir_label = if entry.direction == "out" {
                format!("Sent to {}", entry.peer_name)
            } else {
                format!("From {}", entry.peer_name)
            };
            let stamp = if entry.timestamp_ms > 0 {
                notification_time::format(entry.timestamp_ms).full
            } else {
                String::new()
            };
            let meta = if stamp.is_empty() {
                dir_label
            } else {
                format!("{} · {}", dir_label, stamp)
            };
            let mut item_actions = row().gap(6.0).center_y();
            if !is_image && !entry.text.is_empty() {
                let copy_val = entry.text.clone();
                item_actions = item_actions.child(icon_button(
                    format!("clip-copy-{}", entry.id),
                    "Copy to clipboard",
                    &icons::COPY,
                    paint,
                    false,
                    move |ui| match bridge::copy_to_clipboard(&copy_val, false) {
                        Ok(()) => {
                            ui.show_notice("Copied to clipboard", NoticeKind::Success);
                        }
                        Err(e) => {
                            ui.show_notice(e, NoticeKind::Error);
                        }
                    },
                ));
            }
            let del_id = entry.id.clone();
            item_actions = item_actions.child(icon_button(
                format!("clip-del-{}", entry.id),
                "Remove clipboard item",
                &icons::TRASH,
                paint,
                false,
                move |ui| {
                    let id = del_id.clone();
                    ui.operation_as(
                        "Removing clipboard item",
                        "Clipboard item removed",
                        move || bridge::remove_clipboard_item(&id),
                    );
                },
            ));
            let item_row = row()
                .key(format!("clip-item-{}", entry.id))
                .w_full()
                .gap(12.0)
                .center_y()
                .padding(12.0)
                .radius(12.0)
                .continuous_corners()
                .fill(paint.block)
                .border(1.0, paint.line)
                .hover(paint.hover_wash)
                .child(
                    el().size(34.0, 34.0)
                        .radius(10.0)
                        .continuous_corners()
                        .fill(paint.inset)
                        .center()
                        .child(icon(glyph, 17.0).color(paint.subdued)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text(entry.preview.clone())
                                .font(rune::TextStyle::new(13.0, 560.0))
                                .color(paint.t.text)
                                .truncate(),
                        )
                        .child(
                            text(meta)
                                .font(rune::TextStyle::new(11.0, 500.0))
                                .color(paint.faint)
                                .truncate(),
                        ),
                )
                .child(item_actions);
            list = list.child(item_row);
        }
    }
    card(
        "clipboard",
        paint,
        col()
            .w_full()
            .gap(14.0)
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .center_y()
                    .child(section_heading(
                        &icons::COPY,
                        "Clipboard history",
                        "Synced text and image clipboard records across devices",
                        paint,
                    ))
                    .child(filter_bar),
            )
            .child(list),
    )
}

fn command_palette_panel(ui: &Ui, paint: Paint) -> El {
    let commands = surfaces::palette_items(&ui.palette_query.text, &ui.snap);
    let mut list = col().w_full().gap(4.0);
    if commands.is_empty() {
        list = list.child(muted("No matching commands or links.", paint));
    } else {
        for item in commands {
            let action = item.action.clone();
            let mut entry = row()
                .key(item.id)
                .role("button")
                .label(item.title.clone())
                .focusable(true)
                .w_full()
                .px(12.0)
                .py(9.0)
                .gap(10.0)
                .center_y()
                .radius(10.0)
                .continuous_corners()
                .fill(paint.block)
                .hover(paint.hover_wash)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(item.title)
                                .font(rune::TextStyle::new(13.0, 590.0))
                                .color(paint.t.text)
                                .truncate(),
                        )
                        .child(muted(item.subtitle, paint).truncate()),
                )
                .on_press(move |ui: &mut Ui| ui.execute_palette_action(action.clone()));
            if !item.shortcut.is_empty() {
                entry = entry.child(
                    row()
                        .h(22.0)
                        .px(8.0)
                        .radius(6.0)
                        .fill(paint.inset)
                        .center_y()
                        .child(
                            text(item.shortcut)
                                .font(rune::TextStyle::new(10.5, 560.0))
                                .color(paint.subdued),
                        ),
                );
            }
            list = list.child(entry);
        }
    }
    card(
        "command-palette",
        paint,
        col()
            .w_full()
            .gap(10.0)
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .center_y()
                    .child(
                        row()
                            .key("palette-input-box")
                            .role("textbox")
                            .grow(1.0)
                            .h(36.0)
                            .px(12.0)
                            .center_y()
                            .radius(10.0)
                            .continuous_corners()
                            .fill(paint.inset)
                            .child(
                                text_input(&ui.palette_query, type_::BODY)
                                    .key("palette-input")
                                    .w_full()
                                    .single_line()
                                    .placeholder(
                                        "Type a command, page, or link (Ctrl+Alt+Space)...",
                                        paint.t.text_secondary,
                                    )
                                    .color(paint.t.text)
                                    .caret(paint.accent, paint.accent.alpha(0.22))
                                    .on_edit(|ui: &mut Ui| &mut ui.palette_query),
                            ),
                    )
                    .child(icon_button(
                        "palette-close",
                        "Close palette",
                        &icons::CLOSE,
                        paint,
                        false,
                        |ui| ui.palette_open = false,
                    )),
            )
            .child(list),
    )
}

fn scrollbar_style(paint: Paint) -> smooth_scroll::ScrollbarStyle {
    smooth_scroll::ScrollbarStyle {
        thumb: if paint.dark {
            Color::WHITE.alpha(0.34)
        } else {
            Color::BLACK.alpha(0.28)
        },
        thumb_hover: if paint.dark {
            Color::WHITE.alpha(0.24)
        } else {
            Color::BLACK.alpha(0.20)
        },
        thumb_press: paint.accent.alpha(0.65),
        track_hover: if paint.dark {
            Color::WHITE.alpha(0.05)
        } else {
            Color::BLACK.alpha(0.04)
        },
    }
}

fn plugin_glyph(id: &str) -> &'static Icon {
    match id {
        "audio-output" => &icons::VOLUME_2,
        "virtual-webcam" => &icons::CAMERA,
        "telephony-sms" => &icons::MESSAGE_SQUARE,
        "remote-input" => &icons::MOUSE_POINTER,
        "cloud-files" => &icons::FOLDER,
        _ => &icons::BLOCKS,
    }
}

fn clean_elevated_copy<'a>(elev: &'a bridge::ElevatedStatus) -> &'a str {
    let raw = elev.summary.trim();
    if raw.is_empty() || raw.contains("OTP=") || raw.contains("AppOp") || raw.contains("Doze=") {
        if elev.is_active() {
            "Verification codes, background clipboard, and battery sync are unlocked on your phone."
        } else {
            "Connect your phone once over USB or Wi-Fi to copy verification codes and sync clipboard in the background — no root needed."
        }
    } else {
        raw
    }
}

fn divider(paint: Paint) -> El {
    el().w_full().h(1.0).fill(paint.line)
}

fn studio_tab_button(
    key: &'static str,
    glyph: &'static Icon,
    label: &'static str,
    selected: bool,
    paint: Paint,
    action: impl Fn(&mut Ui) + 'static,
) -> El {
    let mut item = row()
        .key(key)
        .role("button")
        .label(label)
        .h(32.0)
        .px(11.0)
        .gap(6.0)
        .center()
        .radius(8.0)
        .continuous_corners()
        .fill(if selected {
            paint.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(paint.hover_wash)
        .on_press(action);
    if selected {
        item = item.border(1.0, paint.line);
    }
    item.child(icon(glyph, 14.0).color(if selected { paint.accent } else { paint.faint }))
        .child(
            text(label)
                .font(rune::TextStyle::new(
                    12.0,
                    if selected { 630.0 } else { 480.0 },
                ))
                .color(if selected {
                    paint.t.text
                } else {
                    paint.subdued
                }),
        )
}

fn extensions(ui: &Ui, paint: Paint, compact: bool) -> El {
    let elev = &ui.snap.elevated;
    let elev_summary = if elev.is_active() {
        let mut items = Vec::new();
        if elev.sensitive_notifications {
            items.push("OTP codes");
        }
        if elev.background_clipboard {
            items.push("Background clipboard");
        }
        if elev.doze_whitelisted {
            items.push("Battery sync");
        }
        if elev.shizuku_installed {
            items.push("Shizuku");
        }
        if items.is_empty() {
            clean_elevated_copy(elev).to_string()
        } else {
            items.join(" · ")
        }
    } else {
        clean_elevated_copy(elev).to_string()
    };

    let wireless_panel = if !ui.wireless_open {
        el()
    } else {
        col()
            .w_full()
            .gap(10.0)
            .child(divider(paint))
            .child(if compact {
                col()
                    .w_full()
                    .gap(8.0)
                    .child(
                        row()
                            .role("textbox")
                            .w_full()
                            .h(34.0)
                            .px(11.0)
                            .center_y()
                            .radius(9.0)
                            .continuous_corners()
                            .fill(paint.inset)
                            .border(1.0, paint.line)
                            .child(
                                text_input(&ui.wireless_endpoint, type_::BODY)
                                    .key("wireless-endpoint-input")
                                    .w_full()
                                    .single_line()
                                    .placeholder(
                                        "Phone IP & port (192.168.1.25:38945)",
                                        paint.subdued,
                                    )
                                    .color(paint.t.text)
                                    .caret(paint.accent, paint.accent.alpha(0.22))
                                    .on_edit(|ui: &mut Ui| &mut ui.wireless_endpoint),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .child(
                                row()
                                    .role("textbox")
                                    .grow(1.0)
                                    .h(34.0)
                                    .px(11.0)
                                    .center_y()
                                    .radius(9.0)
                                    .continuous_corners()
                                    .fill(paint.inset)
                                    .border(1.0, paint.line)
                                    .child(
                                        text_input(&ui.wireless_code, type_::BODY)
                                            .key("wireless-code-input")
                                            .w_full()
                                            .single_line()
                                            .placeholder("6-digit pairing code", paint.subdued)
                                            .color(paint.t.text)
                                            .caret(paint.accent, paint.accent.alpha(0.22))
                                            .on_edit(|ui: &mut Ui| &mut ui.wireless_code),
                                    ),
                            )
                            .child(action_button(
                                "elevated-wireless-pair",
                                "Pair",
                                Some(&icons::QR_CODE),
                                paint,
                                false,
                                |ui| ui.pair_wireless_adb(),
                            ))
                            .child(action_button(
                                "elevated-wireless-connect",
                                "Connect",
                                Some(&icons::LINK),
                                paint,
                                false,
                                |ui| ui.connect_wireless_adb(),
                            )),
                    )
            } else {
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        row()
                            .role("textbox")
                            .grow(1.2)
                            .min_w(0.0)
                            .h(34.0)
                            .px(11.0)
                            .center_y()
                            .radius(9.0)
                            .continuous_corners()
                            .fill(paint.inset)
                            .border(1.0, paint.line)
                            .child(
                                text_input(&ui.wireless_endpoint, type_::BODY)
                                    .key("wireless-endpoint-input")
                                    .w_full()
                                    .single_line()
                                    .placeholder(
                                        "Phone IP & port (192.168.1.25:38945)",
                                        paint.subdued,
                                    )
                                    .color(paint.t.text)
                                    .caret(paint.accent, paint.accent.alpha(0.22))
                                    .on_edit(|ui: &mut Ui| &mut ui.wireless_endpoint),
                            ),
                    )
                    .child(
                        row()
                            .role("textbox")
                            .w(150.0)
                            .h(34.0)
                            .px(11.0)
                            .center_y()
                            .radius(9.0)
                            .continuous_corners()
                            .fill(paint.inset)
                            .border(1.0, paint.line)
                            .child(
                                text_input(&ui.wireless_code, type_::BODY)
                                    .key("wireless-code-input")
                                    .w_full()
                                    .single_line()
                                    .placeholder("6-digit code", paint.subdued)
                                    .color(paint.t.text)
                                    .caret(paint.accent, paint.accent.alpha(0.22))
                                    .on_edit(|ui: &mut Ui| &mut ui.wireless_code),
                            ),
                    )
                    .child(action_button(
                        "elevated-wireless-pair",
                        "Pair",
                        Some(&icons::QR_CODE),
                        paint,
                        false,
                        |ui| ui.pair_wireless_adb(),
                    ))
                    .child(action_button(
                        "elevated-wireless-connect",
                        "Connect",
                        Some(&icons::LINK),
                        paint,
                        false,
                        |ui| ui.connect_wireless_adb(),
                    ))
            })
    };

    let elevated_actions = row()
        .gap(6.0)
        .center_y()
        .child(action_button(
            "elevated-grant",
            if elev.is_active() {
                "Re-apply"
            } else {
                "Unlock"
            },
            Some(&icons::SHIELD),
            paint,
            !elev.is_active(),
            |ui| ui.grant_elevated(),
        ))
        .child(icon_button(
            "elevated-refresh",
            "Refresh status",
            &icons::REFRESH,
            paint,
            false,
            |ui| ui.refresh_elevated(),
        ))
        .child(icon_button(
            "elevated-wireless-toggle",
            if ui.wireless_open {
                "Hide Wi-Fi setup"
            } else {
                "Wi-Fi setup"
            },
            &icons::WIFI,
            paint,
            ui.wireless_open,
            |ui| ui.wireless_open = !ui.wireless_open,
        ));

    let elevated_card = col()
        .key("extensions-elevated")
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .radius(14.0)
        .continuous_corners()
        .fill(paint.card)
        .border(1.0, paint.line)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(12.0)
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(10.0)
                        .center_y()
                        .child(
                            el().size(32.0, 32.0)
                                .min_w(32.0)
                                .radius(9.0)
                                .continuous_corners()
                                .fill(if elev.is_active() {
                                    paint.green.alpha(0.14)
                                } else {
                                    paint.inset
                                })
                                .center()
                                .child(icon(&icons::SHIELD, 16.0).color(if elev.is_active() {
                                    paint.green
                                } else {
                                    paint.subdued
                                })),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(3.0)
                                .child(
                                    row()
                                        .gap(8.0)
                                        .center_y()
                                        .child(heading("Phone access", paint))
                                        .child(tag(elev.mode_label(), paint, elev.is_active())),
                                )
                                .child(
                                    text(elev_summary)
                                        .font(rune::TextStyle::new(11.0, 450.0))
                                        .color(paint.faint)
                                        .truncate(),
                                ),
                        ),
                )
                .child(elevated_actions),
        )
        .child(wireless_panel);

    let studio_panel = companion_studio_panel(ui, paint, compact);
    let active_plugin_id = match ui.studio_tab {
        StudioTab::AudioOutput => "audio-output",
        StudioTab::CameraSnap => "virtual-webcam",
        StudioTab::InputMedia => "remote-input",
        StudioTab::MessagesCalls => "telephony-sms",
        StudioTab::PhoneStorage => "cloud-files",
    };
    let active_plugin_bar =
        if let Some(slot) = ui.snap.plugins.iter().find(|p| p.id == active_plugin_id) {
            let toggle_id = slot.id.clone();
            let stop_id = slot.id.clone();
            let enabled = slot.enabled;
            let running = slot.running;
            let status_copy = if running {
                "Running now"
            } else if enabled && slot.peer_ready {
                "Enabled · Ready on phone"
            } else if enabled {
                "Enabled"
            } else {
                "Turned off — enable to advertise this feature to your phone"
            };
            let mut controls = row().gap(8.0).center_y();
            if running {
                controls = controls.child(icon_button(
                    format!("studio-plugin-stop-{}", slot.id),
                    "Stop extension",
                    &icons::SQUARE,
                    paint,
                    false,
                    move |ui| ui.run_plugin_action("stop", stop_id.clone()),
                ));
            }
            controls = controls.child(preference_toggle(
                format!("studio-plugin-toggle-{}", slot.id),
                "Toggle active extension",
                enabled,
                paint,
                move |ui| {
                    let action = if enabled { "disable" } else { "enable" };
                    ui.run_plugin_action(action, toggle_id.clone());
                },
            ));
            row()
                .key(format!("studio-plugin-bar-{}", slot.id))
                .w_full()
                .px(12.0)
                .py(9.0)
                .center_y()
                .justify_between()
                .gap(12.0)
                .radius(10.0)
                .continuous_corners()
                .fill(paint.block)
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(9.0)
                        .center_y()
                        .child(icon(plugin_glyph(&slot.id), 15.0).color(if running {
                            paint.accent
                        } else if enabled {
                            paint.green
                        } else {
                            paint.faint
                        }))
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(&slot.name)
                                        .font(rune::TextStyle::new(12.5, 600.0))
                                        .color(paint.t.text)
                                        .truncate(),
                                )
                                .child(
                                    text(status_copy)
                                        .font(rune::TextStyle::new(11.0, 450.0))
                                        .color(paint.faint)
                                        .truncate(),
                                ),
                        ),
                )
                .child(controls)
        } else {
            el()
        };

    let mut addon_rows = col().key("plugin-list").w_full();
    for (idx, slot) in ui.snap.plugins.iter().enumerate() {
        if idx > 0 {
            addon_rows = addon_rows.child(divider(paint));
        }
        let toggle_id = slot.id.clone();
        let stop_id = slot.id.clone();
        let enabled = slot.enabled;
        let running = slot.running;
        let target_tab = match slot.id.as_str() {
            "audio-output" => StudioTab::AudioOutput,
            "virtual-webcam" => StudioTab::CameraSnap,
            "remote-input" => StudioTab::InputMedia,
            "telephony-sms" => StudioTab::MessagesCalls,
            _ => StudioTab::PhoneStorage,
        };
        let active_tab = ui.studio_tab == target_tab;
        let glyph = plugin_glyph(&slot.id);
        let mut right_controls = row().gap(8.0).center_y();
        if running {
            right_controls = right_controls.child(icon_button(
                format!("plugin-stop-{}", slot.id),
                "Stop extension",
                &icons::SQUARE,
                paint,
                false,
                move |ui| ui.run_plugin_action("stop", stop_id.clone()),
            ));
        }
        right_controls = right_controls.child(preference_toggle(
            format!("plugin-toggle-{}", slot.id),
            "Toggle extension",
            enabled,
            paint,
            move |ui| {
                let action = if enabled { "disable" } else { "enable" };
                ui.run_plugin_action(action, toggle_id.clone());
            },
        ));
        let item = row()
            .key(format!("plugin-row-{}", slot.id))
            .w_full()
            .py(10.0)
            .px(4.0)
            .gap(12.0)
            .center_y()
            .justify_between()
            .child(
                row()
                    .role("button")
                    .label(slot.name.clone())
                    .grow(1.0)
                    .min_w(0.0)
                    .px(8.0)
                    .py(6.0)
                    .gap(10.0)
                    .center_y()
                    .radius(9.0)
                    .continuous_corners()
                    .fill(if active_tab {
                        paint.block
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(paint.hover_wash)
                    .on_press(move |ui: &mut Ui| {
                        ui.studio_tab = target_tab;
                    })
                    .child(
                        el().size(28.0, 28.0)
                            .min_w(28.0)
                            .radius(8.0)
                            .continuous_corners()
                            .fill(if running {
                                paint.accent.alpha(0.16)
                            } else if enabled {
                                paint.green.alpha(0.14)
                            } else {
                                paint.inset
                            })
                            .center()
                            .child(icon(glyph, 14.0).color(if running {
                                paint.accent
                            } else if enabled {
                                paint.green
                            } else {
                                paint.faint
                            })),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                row()
                                    .gap(7.0)
                                    .center_y()
                                    .child(
                                        text(&slot.name)
                                            .font(rune::TextStyle::new(12.5, 580.0))
                                            .color(paint.t.text)
                                            .truncate(),
                                    )
                                    .child(if running {
                                        text("Running")
                                            .font(rune::TextStyle::new(10.5, 600.0))
                                            .color(paint.accent)
                                    } else if enabled && slot.peer_ready {
                                        text("Ready")
                                            .font(rune::TextStyle::new(10.5, 560.0))
                                            .color(paint.green)
                                    } else {
                                        el()
                                    }),
                            )
                            .child(
                                text(&slot.summary)
                                    .font(rune::TextStyle::new(11.0, 450.0))
                                    .color(paint.faint)
                                    .truncate(),
                            ),
                    ),
            )
            .child(right_controls);
        addon_rows = addon_rows.child(item);
    }

    let studio_tabs = row()
        .key("studio-tabs")
        .gap(3.0)
        .padding(3.0)
        .radius(10.0)
        .continuous_corners()
        .fill(paint.inset)
        .child(studio_tab_button(
            "studio-tab-audio",
            &icons::VOLUME_2,
            "Audio Output",
            ui.studio_tab == StudioTab::AudioOutput,
            paint,
            |ui| ui.studio_tab = StudioTab::AudioOutput,
        ))
        .child(studio_tab_button(
            "studio-tab-camera",
            &icons::CAMERA,
            "Camera",
            ui.studio_tab == StudioTab::CameraSnap,
            paint,
            |ui| ui.studio_tab = StudioTab::CameraSnap,
        ))
        .child(studio_tab_button(
            "studio-tab-input",
            &icons::MOUSE_POINTER,
            "Input & Media",
            ui.studio_tab == StudioTab::InputMedia,
            paint,
            |ui| ui.studio_tab = StudioTab::InputMedia,
        ))
        .child(studio_tab_button(
            "studio-tab-messages",
            &icons::MESSAGE_SQUARE,
            "Calls & SMS",
            ui.studio_tab == StudioTab::MessagesCalls,
            paint,
            |ui| ui.studio_tab = StudioTab::MessagesCalls,
        ))
        .child(studio_tab_button(
            "studio-tab-storage",
            &icons::FOLDER,
            "Storage",
            ui.studio_tab == StudioTab::PhoneStorage,
            paint,
            |ui| {
                ui.studio_tab = StudioTab::PhoneStorage;
                if !ui.snap.remote_storage.loaded {
                    ui.invoke_plugin(
                        "cloud-files",
                        "list",
                        String::new(),
                        "Loading phone storage",
                        "Phone storage loaded",
                    );
                }
            },
        ));

    let plugins_card = card(
        "extensions-plugins",
        paint,
        col()
            .w_full()
            .gap(12.0)
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .center_y()
                    .gap(10.0)
                    .child(
                        row()
                            .gap(9.0)
                            .center_y()
                            .child(icon(&icons::BLOCKS, 18.0).color(paint.accent))
                            .child(heading("Companion studio", paint)),
                    )
                    .child(icon_button(
                        "plugins-open-folder",
                        "Open downloads folder",
                        &icons::FOLDER,
                        paint,
                        false,
                        |ui| {
                            ui.operation_as(
                                "Opening downloads folder",
                                "Downloads folder opened",
                                || bridge::open_folder("received"),
                            );
                        },
                    )),
            )
            .child(studio_tabs)
            .child(active_plugin_bar)
            .child(studio_panel)
            .child(divider(paint))
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .center_y()
                    .child(heading("Manage extensions", paint))
                    .child(
                        text("Turn extensions on or off anytime")
                            .font(rune::TextStyle::new(11.0, 450.0))
                            .color(paint.faint),
                    ),
            )
            .child(addon_rows),
    );

    let has_cap = |prefix: &str| {
        ui.snap
            .capabilities
            .iter()
            .any(|c| c.id.starts_with(prefix) && c.local_ready && c.peer_ready)
    };
    let pillars: [(&str, &Icon, &str, bool); 6] = [
        (
            "pillar-clipboard",
            &icons::FILE_TEXT,
            "Clipboard & images",
            has_cap("clipboard."),
        ),
        (
            "pillar-files",
            &icons::TRANSFER,
            "Files & folders",
            has_cap("files."),
        ),
        (
            "pillar-notifications",
            &icons::BELL,
            "Notifications & OTP",
            has_cap("notifications."),
        ),
        (
            "pillar-links",
            &icons::LINK,
            "Links & handoff",
            has_cap("handoff."),
        ),
        (
            "pillar-device",
            &icons::SMARTPHONE,
            "Battery & ring",
            has_cap("device."),
        ),
        (
            "pillar-transport",
            &icons::WIFI,
            "LAN, Relay & USB",
            has_cap("transport."),
        ),
    ];
    let ready_pillars = pillars.iter().filter(|p| p.3).count();
    let mut pillar_rows = col().key("capability-list").w_full().gap(6.0);
    let pillar_cols = if compact { 2 } else { 3 };
    for chunk in pillars.chunks(pillar_cols) {
        let mut line = row().w_full().gap(6.0);
        for &(key, glyph, title, ready) in chunk {
            let status_color = if ready { paint.green } else { paint.faint };
            line = line.child(
                row()
                    .key(key)
                    .grow(1.0)
                    .min_w(0.0)
                    .h(36.0)
                    .px(11.0)
                    .gap(8.0)
                    .center_y()
                    .radius(9.0)
                    .continuous_corners()
                    .fill(paint.block)
                    .child(icon(glyph, 14.0).color(status_color))
                    .child(
                        text(title)
                            .grow(1.0)
                            .min_w(0.0)
                            .font(rune::TextStyle::new(12.0, 540.0))
                            .color(paint.t.text)
                            .truncate(),
                    )
                    .child(el().size(6.0, 6.0).radius(3.0).fill(status_color)),
            );
        }
        pillar_rows = pillar_rows.child(line);
    }

    let capabilities_card = card(
        "extensions-capabilities",
        paint,
        col()
            .w_full()
            .gap(10.0)
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .center_y()
                    .child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .child(icon(&icons::ZAP, 16.0).color(paint.subdued))
                            .child(heading("Built-in sync", paint)),
                    )
                    .child(tag(
                        format!("{ready_pillars} / {} ready", pillars.len()),
                        paint,
                        ready_pillars > 0,
                    )),
            )
            .child(pillar_rows),
    );

    col()
        .key("extensions")
        .w_full()
        .gap(16.0)
        .child(elevated_card)
        .child(plugins_card)
        .child(capabilities_card)
}

fn call_alert_banner(ui: &Ui, paint: Paint) -> El {
    let ps = &ui.snap.phone_state;
    if ps.call_state != "ringing" && ps.call_state != "active" {
        return el();
    }
    let ringing = ps.call_state == "ringing";
    let caller = if ps.call_label.is_empty() {
        "Phone call".to_owned()
    } else {
        ps.call_label.clone()
    };
    let status_text = if ringing {
        format!("Incoming call · {caller}")
    } else {
        format!("Active call · {caller}")
    };
    let mut actions = row().gap(8.0).center_y();
    if ringing {
        actions = actions.child(action_button(
            "call-answer-btn",
            "Answer",
            Some(&icons::PHONE),
            paint,
            true,
            |ui| {
                ui.invoke_plugin(
                    "telephony-sms",
                    "answer_call",
                    String::new(),
                    "Answering phone call",
                    "Call answered",
                );
            },
        ));
    }
    actions = actions.child(action_button(
        "call-decline-btn",
        if ringing { "Decline" } else { "End call" },
        Some(&icons::PHONE_OFF),
        paint,
        false,
        |ui| {
            ui.invoke_plugin(
                "telephony-sms",
                "decline_call",
                String::new(),
                "Ending call",
                "Call ended",
            );
        },
    ));
    row()
        .key("live-call-banner")
        .w_full()
        .px(14.0)
        .py(10.0)
        .radius(12.0)
        .continuous_corners()
        .fill(paint.accent.alpha(0.16))
        .justify_between()
        .center_y()
        .gap(10.0)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(10.0)
                .center_y()
                .child(icon(&icons::SMARTPHONE, 18.0).color(paint.accent))
                .child(
                    text(status_text)
                        .grow(1.0)
                        .min_w(0.0)
                        .font(rune::TextStyle::new(13.0, 620.0))
                        .color(paint.t.text)
                        .truncate(),
                ),
        )
        .child(actions)
}

fn now_playing_and_quick_controls(ui: &Ui, paint: Paint, compact: bool) -> El {
    let ps = &ui.snap.phone_state;
    let has_track = !ps.media_title.is_empty();
    let track_title = if has_track {
        ps.media_title.clone()
    } else {
        "No media playing on phone".to_owned()
    };
    let track_sub = if has_track {
        match (ps.media_artist.is_empty(), ps.media_app.is_empty()) {
            (false, false) => format!("{} · {}", ps.media_artist, ps.media_app),
            (false, true) => ps.media_artist.clone(),
            (true, false) => ps.media_app.clone(),
            (true, true) => "Phone media".to_owned(),
        }
    } else {
        "Start music or a video on your phone to control playback here".to_owned()
    };

    let media_row = row()
        .key("now-playing-bar")
        .w_full()
        .px(13.0)
        .py(11.0)
        .gap(12.0)
        .center_y()
        .radius(12.0)
        .continuous_corners()
        .fill(paint.block)
        .child(
            el().size(38.0, 38.0)
                .radius(10.0)
                .continuous_corners()
                .fill(if ps.media_playing {
                    paint.accent.alpha(0.16)
                } else {
                    paint.inset
                })
                .center()
                .child(icon(&icons::FILE_AUDIO, 18.0).color(if ps.media_playing {
                    paint.accent
                } else {
                    paint.subdued
                })),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(track_title)
                        .font(rune::TextStyle::new(13.0, 610.0))
                        .color(paint.t.text)
                        .truncate(),
                )
                .child(muted(track_sub, paint).truncate()),
        )
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(icon_button(
                    "np-prev",
                    "Previous track",
                    &icons::SKIP_BACK,
                    paint,
                    false,
                    |ui| {
                        ui.invoke_plugin(
                            "remote-input",
                            "media",
                            "prev".into(),
                            "Previous track",
                            "Skipped to previous track",
                        );
                    },
                ))
                .child(icon_button(
                    "np-play",
                    if ps.media_playing { "Pause" } else { "Play" },
                    if ps.media_playing {
                        &icons::PAUSE
                    } else {
                        &icons::PLAY
                    },
                    paint,
                    ps.media_playing,
                    |ui| {
                        ui.invoke_plugin(
                            "remote-input",
                            "media",
                            "play_pause".into(),
                            "Toggling playback",
                            "Playback updated",
                        );
                    },
                ))
                .child(icon_button(
                    "np-next",
                    "Next track",
                    &icons::SKIP_FORWARD,
                    paint,
                    false,
                    |ui| {
                        ui.invoke_plugin(
                            "remote-input",
                            "media",
                            "next".into(),
                            "Next track",
                            "Skipped to next track",
                        );
                    },
                )),
        );

    let torch_on = ps.torch_on;
    let ringer = ps.ringer_mode.as_str();
    let vol_label = format!("{}%", ps.volume_pct);
    let audio_running = ui
        .snap
        .plugins
        .iter()
        .any(|p| p.id == "audio-output" && p.running);
    let _ = compact;

    let controls_row = row()
        .key("quick-phone-controls")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(icon_button(
            "qc-torch",
            if torch_on { "Torch on" } else { "Flashlight" },
            &icons::FLASHLIGHT,
            paint,
            torch_on,
            move |ui| {
                let next_arg = if torch_on { "off" } else { "on" };
                ui.invoke_plugin(
                    "remote-input",
                    "set_torch",
                    next_arg.into(),
                    "Toggling flashlight",
                    if torch_on {
                        "Phone flashlight turned off"
                    } else {
                        "Phone flashlight turned on"
                    },
                );
            },
        ))
        .child(icon_button(
            "qc-ring-normal",
            "Sound",
            &icons::BELL,
            paint,
            ringer == "normal",
            |ui| {
                ui.invoke_plugin(
                    "remote-input",
                    "set_ringer",
                    "normal".into(),
                    "Setting sound mode",
                    "Phone ringer set to Sound",
                );
            },
        ))
        .child(icon_button(
            "qc-ring-vibrate",
            "Vibrate",
            &icons::VIBRATE,
            paint,
            ringer == "vibrate",
            |ui| {
                ui.invoke_plugin(
                    "remote-input",
                    "set_ringer",
                    "vibrate".into(),
                    "Setting vibrate mode",
                    "Phone ringer set to Vibrate",
                );
            },
        ))
        .child(icon_button(
            "qc-ring-silent",
            "Silent",
            &icons::BELL_OFF,
            paint,
            ringer == "silent",
            |ui| {
                ui.invoke_plugin(
                    "remote-input",
                    "set_ringer",
                    "silent".into(),
                    "Setting silent mode",
                    "Phone ringer set to Silent",
                );
            },
        ))
        .child(icon_button(
            "qc-vol-down",
            "Volume down",
            &icons::VOLUME_1,
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "remote-input",
                    "volume",
                    "down".into(),
                    "Lowering volume",
                    "Phone volume lowered",
                );
            },
        ))
        .child(
            row()
                .h(32.0)
                .px(8.0)
                .center()
                .radius(9.0)
                .continuous_corners()
                .fill(paint.inset)
                .child(
                    text(vol_label)
                        .font(rune::TextStyle::new(11.5, 580.0))
                        .color(paint.subdued),
                ),
        )
        .child(icon_button(
            "qc-vol-up",
            "Volume up",
            &icons::VOLUME_2,
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "remote-input",
                    "volume",
                    "up".into(),
                    "Raising volume",
                    "Phone volume raised",
                );
            },
        ))
        .child(el().grow(1.0))
        .child(icon_button(
            "qc-snap",
            "Snap photo",
            &icons::CAMERA_STILL,
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "virtual-webcam",
                    "snap_photo",
                    String::new(),
                    "Opening phone camera",
                    "Take a photo on your phone — it syncs here automatically",
                );
            },
        ))
        .child(icon_button(
            "qc-audio-output",
            if audio_running {
                "Stop PC audio"
            } else {
                "Stream PC audio to phone"
            },
            if audio_running {
                &icons::SQUARE
            } else {
                &icons::CAST
            },
            paint,
            audio_running,
            move |ui| {
                let act = if audio_running { "stop" } else { "start" };
                ui.run_plugin_action(act, "audio-output".into());
            },
        ));

    col()
        .w_full()
        .gap(10.0)
        .child(call_alert_banner(ui, paint))
        .child(media_row)
        .child(controls_row)
}

fn overview_phone_hub(ui: &Ui, paint: Paint, compact: bool) -> El {
    if !ui.snap.connection.linked && !ui.snap.phone_state.known {
        return el();
    }
    card(
        "overview-phone-hub",
        paint,
        col()
            .w_full()
            .gap(12.0)
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .center_y()
                    .child(heading("Now playing & quick controls", paint))
                    .child(compact_button(
                        "open-studio-btn",
                        "Companion studio",
                        Some(&icons::CHEVRON_RIGHT),
                        paint,
                        false,
                        |ui| ui.navigate(Page::Extensions),
                    )),
            )
            .child(now_playing_and_quick_controls(ui, paint, compact)),
    )
}

fn companion_studio_panel(ui: &Ui, paint: Paint, compact: bool) -> El {
    match ui.studio_tab {
        StudioTab::AudioOutput => studio_audio_output(ui, paint),
        StudioTab::CameraSnap => studio_camera_and_snap(ui, paint),
        StudioTab::InputMedia => studio_input_and_media(ui, paint, compact),
        StudioTab::MessagesCalls => studio_messages_and_calls(ui, paint),
        StudioTab::PhoneStorage => remote_storage_studio(ui, paint),
    }
}

fn studio_audio_output(ui: &Ui, paint: Paint) -> El {
    let audio_running = ui
        .snap
        .plugins
        .iter()
        .any(|p| p.id == "audio-output" && p.running);

    let mut controls = row().w_full().gap(8.0).center_y().child(action_button(
        "studio-audio-start",
        if audio_running {
            "Streaming PC audio to phone"
        } else {
            "Play PC audio on phone"
        },
        Some(&icons::VOLUME_2),
        paint,
        !audio_running,
        |ui| ui.run_plugin_action("start", "audio-output".into()),
    ));
    if audio_running {
        controls = controls.child(action_button(
            "studio-audio-stop",
            "Stop",
            Some(&icons::SQUARE),
            paint,
            true,
            |ui| ui.run_plugin_action("stop", "audio-output".into()),
        ));
    }

    col()
        .key("studio-panel-audio")
        .w_full()
        .gap(12.0)
        .child(controls)
        .child(tonal_block(
            paint,
            col()
                .w_full()
                .gap(6.0)
                .child(heading("Native zero-window audio output", paint))
                .child(
                    muted(
                        "Streams this PC's system audio directly to your phone's speaker or headphones over the encrypted Conduit link — no extra windows or drivers required.",
                        paint,
                    )
                    .max_lines(3),
                )
                .child(
                    muted(
                        "Note: Using your phone as a Windows system microphone requires a signed kernel virtual audio driver (such as VB-Cable) and is not enabled here.",
                        paint,
                    )
                    .max_lines(3),
                ),
        ))
}

fn studio_camera_and_snap(ui: &Ui, paint: Paint) -> El {
    let cam_running = ui
        .snap
        .plugins
        .iter()
        .any(|p| p.id == "virtual-webcam" && p.running);

    let mut cam_row = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(action_button(
            "studio-cam-back",
            "Back camera (60fps)",
            Some(&icons::CAMERA),
            paint,
            !cam_running,
            |ui| {
                ui.invoke_plugin(
                    "virtual-webcam",
                    "camera_back",
                    String::new(),
                    "Starting back camera",
                    "Streaming back camera & mic at 60fps",
                );
            },
        ))
        .child(action_button(
            "studio-cam-front",
            "Front camera",
            Some(&icons::CAMERA),
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "virtual-webcam",
                    "camera_front",
                    String::new(),
                    "Starting front camera",
                    "Streaming front camera & mic at 60fps",
                );
            },
        ))
        .child(action_button(
            "studio-cam-torch",
            "Back + Torch",
            Some(&icons::FLASHLIGHT),
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "virtual-webcam",
                    "camera_back_torch",
                    String::new(),
                    "Starting camera with torch",
                    "Streaming back camera with flashlight enabled",
                );
            },
        ))
        .child(action_button(
            "studio-cam-nomic",
            "Video only",
            Some(&icons::VOLUME_X),
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "virtual-webcam",
                    "camera_back_nomic",
                    String::new(),
                    "Starting silent camera",
                    "Streaming back camera without microphone",
                );
            },
        ));

    if cam_running {
        cam_row = cam_row.child(action_button(
            "studio-cam-stop",
            "Stop camera",
            Some(&icons::SQUARE),
            paint,
            true,
            |ui| ui.run_plugin_action("stop", "virtual-webcam".into()),
        ));
    }

    let capture_row = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(action_button(
            "studio-snap-photo",
            "Snap photo to PC",
            Some(&icons::CAMERA_STILL),
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "virtual-webcam",
                    "snap_photo",
                    String::new(),
                    "Opening camera on phone",
                    "Tap the shutter on your phone — photo transfers to PC automatically",
                );
            },
        ))
        .child(action_button(
            "studio-snap-screenshot",
            "Phone screenshot",
            Some(&icons::SMARTPHONE),
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "remote-input",
                    "phone_key",
                    "screenshot".into(),
                    "Capturing phone screenshot",
                    "Phone screenshot triggered",
                );
            },
        ));

    col()
        .key("studio-panel-camera")
        .w_full()
        .gap(12.0)
        .child(cam_row)
        .child(divider(paint))
        .child(eyebrow("Quick capture", paint))
        .child(capture_row)
}

fn studio_input_and_media(ui: &Ui, paint: Paint, compact: bool) -> El {
    let hid_running = ui
        .snap
        .plugins
        .iter()
        .any(|p| p.id == "remote-input" && p.running);

    let type_bar = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            row()
                .role("textbox")
                .grow(1.0)
                .min_w(0.0)
                .h(34.0)
                .px(11.0)
                .center_y()
                .radius(9.0)
                .continuous_corners()
                .fill(paint.inset)
                .border(1.0, paint.line)
                .child(
                    text_input(&ui.phone_type_input, type_::BODY)
                        .key("phone-type-input")
                        .w_full()
                        .single_line()
                        .placeholder(
                            "Type into the focused field on your phone...",
                            paint.subdued,
                        )
                        .color(paint.t.text)
                        .caret(paint.accent, paint.accent.alpha(0.22))
                        .on_edit(|ui: &mut Ui| &mut ui.phone_type_input),
                ),
        )
        .child(action_button(
            "phone-type-send",
            "Type on phone",
            Some(&icons::KEYBOARD),
            paint,
            true,
            |ui| {
                let txt = ui.phone_type_input.text.clone();
                if txt.trim().is_empty() {
                    ui.show_notice("Enter text to type onto your phone", NoticeKind::Error);
                } else {
                    ui.phone_type_input.replace_text("");
                    ui.invoke_plugin(
                        "remote-input",
                        "type_text",
                        txt,
                        "Typing text on phone",
                        "Sent text to your phone",
                    );
                }
            },
        ));

    let mut nav_keys = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(icon_button(
            "pk-back",
            "Back",
            &icons::ARROW_LEFT,
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "remote-input",
                    "phone_key",
                    "back".into(),
                    "Back",
                    "Sent Back",
                );
            },
        ))
        .child(icon_button(
            "pk-home",
            "Home",
            &icons::HOME,
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "remote-input",
                    "phone_key",
                    "home".into(),
                    "Home",
                    "Sent Home",
                );
            },
        ))
        .child(icon_button(
            "pk-recents",
            "Recents",
            &icons::LAYERS,
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "remote-input",
                    "phone_key",
                    "recents".into(),
                    "Recents",
                    "Opened Recents on phone",
                );
            },
        ))
        .child(icon_button(
            "pk-shade",
            "Notification shade",
            &icons::BELL,
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "remote-input",
                    "phone_key",
                    "notifications".into(),
                    "Opening shade",
                    "Opened notification shade on phone",
                );
            },
        ))
        .child(icon_button(
            "pk-lock",
            "Lock phone",
            &icons::LOCK,
            paint,
            false,
            |ui| {
                ui.invoke_plugin(
                    "remote-input",
                    "phone_key",
                    "lock".into(),
                    "Locking phone",
                    "Locked phone screen",
                );
            },
        ))
        .child(el().grow(1.0))
        .child(compact_button(
            "pk-hid",
            if hid_running {
                "Stop trackpad"
            } else {
                "Mouse & keyboard"
            },
            Some(&icons::MOUSE_POINTER),
            paint,
            hid_running,
            move |ui| {
                let verb = if hid_running { "stop" } else { "start" };
                ui.run_plugin_action(verb, "remote-input".into());
            },
        ));
    if compact {
        nav_keys = nav_keys.gap(4.0);
    }

    col()
        .key("studio-panel-input")
        .w_full()
        .gap(12.0)
        .child(now_playing_and_quick_controls(ui, paint, compact))
        .child(type_bar)
        .child(nav_keys)
}

fn studio_messages_and_calls(ui: &Ui, paint: Paint) -> El {
    let ps = &ui.snap.phone_state;
    let sms_badge = if ps.sms_direct {
        "Direct SMS"
    } else {
        "SMS composer"
    };
    let call_badge = if ps.call_direct {
        "Direct call"
    } else {
        "Dialer handoff"
    };

    let mut composer = col()
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(tag(call_badge, paint, ps.call_direct))
                .child(tag(sms_badge, paint, ps.sms_direct))
                .child(if !ps.sms_status.is_empty() {
                    muted(&ps.sms_status, paint).truncate()
                } else {
                    el()
                }),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .role("textbox")
                        .grow(1.0)
                        .min_w(0.0)
                        .h(34.0)
                        .px(10.0)
                        .center_y()
                        .radius(9.0)
                        .continuous_corners()
                        .fill(paint.inset)
                        .border(1.0, paint.line)
                        .child(
                            text_input(&ui.dial_number, type_::BODY)
                                .key("telephony-number-input")
                                .w_full()
                                .single_line()
                                .placeholder("Phone number (+86 / +65 / local)", paint.subdued)
                                .color(paint.t.text)
                                .caret(paint.accent, paint.accent.alpha(0.22))
                                .on_edit(|ui: &mut Ui| &mut ui.dial_number),
                        ),
                )
                .child(action_button(
                    "telephony-dial",
                    "Call",
                    Some(&icons::PHONE),
                    paint,
                    false,
                    |ui| {
                        let num = ui.dial_number.text.trim().to_owned();
                        if num.is_empty() {
                            ui.show_notice("Enter a phone number first", NoticeKind::Error);
                        } else {
                            ui.invoke_plugin(
                                "telephony-sms",
                                "dial",
                                num,
                                "Placing phone call",
                                "Call started on your phone",
                            );
                        }
                    },
                )),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .role("textbox")
                        .grow(1.0)
                        .min_w(0.0)
                        .h(34.0)
                        .px(10.0)
                        .center_y()
                        .radius(9.0)
                        .continuous_corners()
                        .fill(paint.inset)
                        .border(1.0, paint.line)
                        .child(
                            text_input(&ui.sms_body, type_::BODY)
                                .key("telephony-sms-input")
                                .w_full()
                                .single_line()
                                .placeholder("Write an SMS message...", paint.subdued)
                                .color(paint.t.text)
                                .caret(paint.accent, paint.accent.alpha(0.22))
                                .on_edit(|ui: &mut Ui| &mut ui.sms_body),
                        ),
                )
                .child(action_button(
                    "telephony-sms",
                    "Send SMS",
                    Some(&icons::SEND),
                    paint,
                    true,
                    |ui| {
                        let num = ui.dial_number.text.trim().to_owned();
                        let msg = ui.sms_body.text.trim().to_owned();
                        if num.is_empty() || msg.is_empty() {
                            ui.show_notice(
                                "Enter both a phone number and message text",
                                NoticeKind::Error,
                            );
                        } else {
                            ui.sms_body.replace_text("");
                            ui.invoke_plugin(
                                "telephony-sms",
                                "sms",
                                format!("{num}\n{msg}"),
                                "Sending SMS message",
                                "SMS dispatched via your phone",
                            );
                        }
                    },
                )),
        );

    let chat_notifs: Vec<_> = ui.snap.notifications.iter().take(6).collect();
    if !chat_notifs.is_empty() {
        let mut threads = col()
            .w_full()
            .gap(6.0)
            .child(eyebrow("Recent notifications", paint));
        for item in chat_notifs {
            let nid = item.id.clone();
            threads = threads.child(
                row()
                    .w_full()
                    .px(11.0)
                    .py(8.0)
                    .gap(10.0)
                    .center_y()
                    .radius(10.0)
                    .continuous_corners()
                    .fill(paint.block)
                    .border(1.0, paint.line)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(format!("{} · {}", item.app, item.title))
                                    .font(rune::TextStyle::new(12.5, 600.0))
                                    .color(paint.t.text)
                                    .truncate(),
                            )
                            .child(muted(&item.body, paint).truncate()),
                    )
                    .child(icon_button(
                        format!("msg-reply-jump-{nid}"),
                        "Reply to notification",
                        &icons::MESSAGE_SQUARE,
                        paint,
                        false,
                        move |ui| {
                            ui.expanded_notification = Some(nid.clone());
                            ui.navigate(Page::Notifications);
                        },
                    )),
            );
        }
        composer = composer.child(divider(paint)).child(threads);
    }

    col()
        .key("studio-panel-messages")
        .w_full()
        .gap(10.0)
        .child(call_alert_banner(ui, paint))
        .child(composer)
}

fn remote_storage_studio(ui: &Ui, paint: Paint) -> El {
    let rs = &ui.snap.remote_storage;
    let cur = rs.current_path.clone();
    let sync_cur = cur.clone();
    let refresh_cur = cur.clone();
    let mkdir_cur = cur.clone();
    let parent_path = cur
        .rsplit_once('/')
        .map(|(p, _)| p.to_owned())
        .unwrap_or_default();

    let mut shortcuts = row()
        .gap(2.0)
        .padding(3.0)
        .radius(10.0)
        .continuous_corners()
        .fill(paint.inset)
        .border(1.0, paint.line);
    for (label, target) in [
        ("Root", ""),
        ("Camera", "DCIM/Camera"),
        ("Screenshots", "Pictures/Screenshots"),
        ("Download", "Download"),
        ("Pictures", "Pictures"),
        ("Documents", "Documents"),
    ] {
        let path_str = target.to_owned();
        let active = cur == target;
        let jump_id = if target.is_empty() {
            "root".to_owned()
        } else {
            target.replace('/', "-")
        };
        shortcuts = shortcuts.child(segment(
            format!("rs-jump-{jump_id}"),
            label,
            active,
            paint,
            move |ui| {
                ui.invoke_plugin(
                    "cloud-files",
                    "list",
                    path_str.clone(),
                    "Opening phone folder",
                    "Phone folder loaded",
                );
            },
        ));
    }
    let mut nav_bar = row().w_full().gap(6.0).center_y().child(shortcuts);
    if !cur.is_empty() {
        let up = parent_path;
        nav_bar = nav_bar.child(icon_button(
            "rs-up",
            "Parent folder",
            &icons::ARROW_UP,
            paint,
            false,
            move |ui| {
                ui.invoke_plugin(
                    "cloud-files",
                    "list",
                    up.clone(),
                    "Opening parent folder",
                    "Folder loaded",
                );
            },
        ));
    }
    nav_bar = nav_bar
        .child(el().grow(1.0))
        .child(compact_button(
            "rs-sync-explorer",
            "Sync to Explorer",
            Some(&icons::DOWNLOAD),
            paint,
            true,
            move |ui| {
                ui.invoke_plugin(
                    "cloud-files",
                    "sync_folder",
                    sync_cur.clone(),
                    "Syncing folder to File Explorer",
                    "Syncing phone folder to Downloads & opening Explorer",
                );
            },
        ))
        .child(icon_button(
            "rs-refresh",
            "Refresh folder",
            &icons::REFRESH,
            paint,
            false,
            move |ui| {
                ui.invoke_plugin(
                    "cloud-files",
                    "list",
                    refresh_cur.clone(),
                    "Refreshing phone folder",
                    "Phone folder refreshed",
                );
            },
        ));

    let mkdir_bar = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            row()
                .role("textbox")
                .grow(1.0)
                .min_w(0.0)
                .h(34.0)
                .px(10.0)
                .center_y()
                .radius(9.0)
                .continuous_corners()
                .fill(paint.inset)
                .border(1.0, paint.line)
                .child(
                    text_input(&ui.new_folder_input, type_::BODY)
                        .key("rs-mkdir-input")
                        .w_full()
                        .single_line()
                        .placeholder("New folder name...", paint.subdued)
                        .color(paint.t.text)
                        .caret(paint.accent, paint.accent.alpha(0.22))
                        .on_edit(|ui: &mut Ui| &mut ui.new_folder_input),
                ),
        )
        .child(icon_button(
            "rs-mkdir-btn",
            "Create folder",
            &icons::FOLDER_PLUS,
            paint,
            false,
            move |ui| {
                let name = ui.new_folder_input.text.trim().replace(['/', '\\'], "");
                if name.is_empty() {
                    ui.show_notice("Enter a folder name", NoticeKind::Error);
                } else {
                    ui.new_folder_input.replace_text("");
                    let rel = if mkdir_cur.is_empty() {
                        name
                    } else {
                        format!("{mkdir_cur}/{name}")
                    };
                    ui.invoke_plugin(
                        "cloud-files",
                        "mkdir",
                        rel,
                        "Creating folder on phone",
                        "Folder created on phone",
                    );
                }
            },
        ))
        .child(icon_button(
            "rs-upload-btn",
            "Send file to phone",
            &icons::SEND,
            paint,
            false,
            |ui| ui.open_picker(),
        ));

    let mut list_col = col().w_full().gap(6.0);
    if !rs.loaded {
        list_col = list_col.child(muted(
            "Choose a folder above or click Refresh to browse your phone's storage.",
            paint,
        ));
    } else if rs.entries.is_empty() {
        let msg = if !rs.storage_granted {
            "Storage access needed — click Unlock above or grant folder access on your phone."
        } else {
            "This folder is empty."
        };
        list_col = list_col.child(muted(msg, paint));
    } else {
        for (idx, entry) in rs.entries.iter().take(28).enumerate() {
            let rel = entry.rel_path.clone();
            let is_dir = entry.is_dir;
            let meta_label = if is_dir {
                "Folder".to_owned()
            } else {
                byte_size(entry.size)
            };
            list_col = list_col.child(
                row()
                    .key(format!("rs-entry-{idx}"))
                    .w_full()
                    .center_y()
                    .justify_between()
                    .gap(10.0)
                    .px(11.0)
                    .py(7.0)
                    .radius(10.0)
                    .continuous_corners()
                    .fill(paint.block)
                    .border(1.0, paint.line)
                    .child(
                        row()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(9.0)
                            .center_y()
                            .child(
                                icon(
                                    if is_dir {
                                        &icons::FOLDER
                                    } else {
                                        file_glyph(&entry.name)
                                    },
                                    16.0,
                                )
                                .color(if is_dir {
                                    paint.accent
                                } else {
                                    paint.subdued
                                }),
                            )
                            .child(
                                text(&entry.name)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .font(rune::TextStyle::new(12.5, 560.0))
                                    .color(paint.t.text)
                                    .truncate_middle(),
                            )
                            .child(
                                text(meta_label)
                                    .font(rune::TextStyle::new(11.0, 450.0))
                                    .color(paint.faint),
                            ),
                    )
                    .child(icon_button(
                        format!("rs-act-{idx}"),
                        if is_dir {
                            "Open folder"
                        } else {
                            "Download file"
                        },
                        if is_dir {
                            &icons::CHEVRON_RIGHT
                        } else {
                            &icons::DOWNLOAD
                        },
                        paint,
                        !is_dir,
                        move |ui| {
                            if is_dir {
                                ui.invoke_plugin(
                                    "cloud-files",
                                    "list",
                                    rel.clone(),
                                    "Opening folder",
                                    "Phone folder loaded",
                                );
                            } else {
                                ui.invoke_plugin(
                                    "cloud-files",
                                    "pull",
                                    rel.clone(),
                                    "Downloading file from phone",
                                    "Transfer started — check Transfers",
                                );
                            }
                        },
                    )),
            );
        }
    }

    col()
        .key("extensions-remote-storage")
        .w_full()
        .gap(10.0)
        .child(
            text(if cur.is_empty() {
                "/storage/emulated/0"
            } else {
                cur.as_str()
            })
            .font(rune::TextStyle::new(11.5, 520.0))
            .color(paint.faint),
        )
        .child(nav_bar)
        .child(mkdir_bar)
        .child(list_col)
}

fn content(ui: &Ui, paint: Paint, compact: bool) -> El {
    let pad = if compact { 20.0 } else { 26.0 };
    let mut body = col()
        .key("page-content")
        .w_full()
        .min_w(0.0)
        .px(pad)
        .pt(8.0)
        .pb(28.0)
        .gap(18.0);
    if ui.page == Page::Overview {
        body = body.child(summary_connection(ui, paint, compact));
        if ui.snap.peers.iter().any(|peer| peer.kind == "desktop")
            || ui
                .snap
                .peers
                .iter()
                .filter(|peer| peer.kind == "phone")
                .count()
                > 1
        {
            body = body.child(other_computers(ui, paint));
        }
        body = body.child(overview(ui, paint));
        body = body.child(overview_phone_hub(ui, paint, compact));
    } else {
        body = body.child(match ui.page {
            Page::Transfers => transfers(ui, paint),
            Page::Notifications => notifications(ui, paint),
            Page::Links => links(ui, paint),
            Page::Clipboard => clipboard_page(ui, paint),
            Page::Extensions => extensions(ui, paint, compact),
            Page::Pairing => pairing(ui, paint),
            Page::Settings => settings(ui, paint),
            Page::About => about(ui, paint),
            Page::Overview => unreachable!(),
        });
    }
    body
}

fn search_field(ui: &Ui, paint: Paint) -> El {
    row()
        .key("search-box")
        .role("textbox")
        .w(255.0)
        .h(36.0)
        .px(13.0)
        .center_y()
        .radius(11.0)
        .continuous_corners()
        .fill(paint.inset)
        .child(
            text_input(&ui.search, type_::BODY)
                .key("search-input")
                .w_full()
                .single_line()
                .placeholder("Search…", paint.t.text_secondary)
                .color(paint.t.text)
                .caret(paint.accent, paint.accent.alpha(0.22))
                .on_edit(|ui: &mut Ui| &mut ui.search),
        )
}

fn caption(paint: Paint) -> El {
    let control = |key: &'static str, label: &'static str, glyph: El, action: fn()| {
        el().key(key)
            .w(window_chrome::BUTTON_WIDTH)
            .h(window_chrome::CAPTION_HEIGHT)
            .center()
            .role("button")
            .label(label)
            .focusable(true)
            .hover(if key == "caption-close" {
                paint.danger.alpha(0.2)
            } else {
                paint.hover_wash
            })
            .child(glyph)
            .on_press(move |_: &mut Ui| action())
    };
    row()
        .key("caption")
        .w_full()
        .h(window_chrome::CAPTION_HEIGHT)
        .center_y()
        .child(
            row()
                .grow(1.0)
                .padding(12.0)
                .gap(8.0)
                .center_y()
                .child(icon(&icons::CONDUIT, 14.0).color(paint.subdued))
                .child(
                    text("Conduit")
                        .font(rune::TextStyle::new(11.0, 500.0))
                        .color(paint.subdued),
                ),
        )
        .child(control(
            "caption-minimize",
            "Minimize window",
            el().size(10.0, 1.0).fill(paint.subdued),
            window_chrome::minimize,
        ))
        .child(control(
            "caption-maximize",
            "Maximize or restore window",
            el().size(10.0, 10.0).border(1.0, paint.subdued).radius(1.0),
            window_chrome::toggle_maximize,
        ))
        .child(control(
            "caption-close",
            "Close window",
            text("×")
                .font(rune::TextStyle::new(20.0, 400.0))
                .color(paint.subdued),
            window_chrome::close,
        ))
}

fn view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    i18n::set_active_lang(ui.lang);
    let compact = cx.layout_size("window").is_some_and(|size| size[0] < 930.0);
    let dark = match ui.appearance.as_str() {
        "light" => false,
        "dark" => true,
        _ => window_material::effective_dark("system"),
    };
    let paint = Paint::new(dark).with_backdrop(ui.backdrop_active, ui.transparency);
    let searchable = matches!(
        ui.page,
        Page::Transfers | Page::Notifications | Page::Links | Page::Clipboard
    );
    let header_online = ui
        .snap
        .peers
        .iter()
        .filter(|peer| peer.state == "connected")
        .count();
    let mut right = row().gap(10.0).center_y();
    if searchable && !compact {
        right = right.child(search_field(ui, paint));
    }
    if !searchable {
        right = right.child(
            row()
                .key("header-status")
                .h(28.0)
                .px(11.0)
                .radius(9.0)
                .continuous_corners()
                .fill(paint.inset)
                .gap(7.0)
                .center_y()
                .child(el().size(6.0, 6.0).radius(3.0).fill(
                    if ui.snap.connection.linked || header_online > 0 {
                        paint.green
                    } else {
                        paint.faint
                    },
                ))
                .child(
                    text(if ui.snap.peers.len() > 1 {
                        format!("{header_online} of {} online", ui.snap.peers.len())
                    } else if ui.snap.connection.linked {
                        "Connected".into()
                    } else if ui.snap.connection.paused {
                        "Paused".into()
                    } else {
                        "Offline".into()
                    })
                    .font(rune::TextStyle::new(11.0, 560.0))
                    .color(paint.subdued),
                ),
        );
    }
    right = right.child(icon_button(
        "header-palette",
        "Command palette",
        &icons::SEARCH,
        paint,
        ui.palette_open,
        |ui| ui.toggle_palette(),
    ));
    let pad = if compact { 20.0 } else { 26.0 };
    let mut body = col()
        .key("main")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(Color::TRANSPARENT)
        .child(
            row()
                .key("page-header")
                .w_full()
                .min_h(if compact { 60.0 } else { 64.0 })
                .px(pad)
                .pt(if compact { 14.0 } else { 18.0 })
                .pb(10.0)
                .justify_between()
                .center_y()
                .child(page_title(ui.page.name(), paint))
                .child(right),
        );
    if searchable && compact {
        body = body.child(row().px(pad).pb(10.0).child(search_field(ui, paint)));
    }
    if ui.page == Page::Notifications {
        body = body.child(
            col()
                .w_full()
                .px(pad)
                .pb(10.0)
                .child(notification_toolbar(ui, paint)),
        );
    }
    let scroll_key = format!("page-scroll-{}", ui.page.name());
    body = body.child(
        ui.wheel_scroll.viewport_with_scrollbar::<Ui>(
            col()
                .key(scroll_key.clone())
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_edge_fade(22.0)
                .scroll_margin(16.0)
                .child(content(ui, paint, compact)),
            scroll_key,
            ui.motion_allowed,
            cx,
            scrollbar_style(paint),
        ),
    );
    let shell_body = row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(sidebar(ui, paint, compact))
        .child(body);
    let mut root = col()
        .key("window")
        .role("window")
        .w_full()
        .h_full()
        .fill(paint.surface)
        .child(caption(paint))
        .child(shell_body);
    let overlay_shadow = Shadow {
        x: 0.0,
        y: 10.0,
        blur: 26.0,
        spread: 0.0,
        color: Color::BLACK.alpha(if paint.dark { 0.44 } else { 0.14 }),
        inset: false,
    };
    if ui.palette_open {
        let palette_surface = if paint.dark {
            rune::color::hex("#202530")
                .expect("palette dark")
                .alpha(0.96)
        } else {
            rune::color::hex("#f6f8fc")
                .expect("palette light")
                .alpha(0.93)
        };
        let mut palette_overlay = col()
            .pin(
                Some(if compact { 82.0 } else { 244.0 }),
                Some(78.0),
                Some(if compact { 20.0 } else { 28.0 }),
                None,
            )
            .radius(14.0)
            .continuous_corners()
            .fill(palette_surface)
            .border(1.0, paint.line)
            .box_shadow(overlay_shadow)
            .child(command_palette_panel(ui, paint));
        if ui.motion_allowed {
            palette_overlay = palette_overlay.transition(Transition::move_edge(Edge::Top));
        }
        root = root.child(palette_overlay);
    }
    if let Some(notice) = &ui.notice {
        let (tint, glyph) = match notice.kind {
            NoticeKind::Error => (paint.danger, &icons::ALERT_CIRCLE),
            NoticeKind::Success => (paint.green, &icons::CHECK),
            NoticeKind::Progress => (paint.accent, &icons::REFRESH),
        };
        let toast_fill = if paint.dark {
            rune::color::hex("#232833").expect("toast dark").alpha(0.95)
        } else {
            rune::color::hex("#f7f9fc")
                .expect("toast light")
                .alpha(0.94)
        };
        let mut notice_bar = row()
            .key("notice")
            .role("status")
            .min_w(240.0)
            .max_w(480.0)
            .px(12.0)
            .py(10.0)
            .center_y()
            .gap(10.0)
            .radius(12.0)
            .continuous_corners()
            .fill(toast_fill)
            .border(1.0, tint.alpha(if paint.dark { 0.42 } else { 0.30 }))
            .box_shadow(overlay_shadow)
            .child(
                el().size(24.0, 24.0)
                    .min_w(24.0)
                    .radius(7.0)
                    .continuous_corners()
                    .fill(tint.alpha(0.16))
                    .center()
                    .child(icon(glyph, 14.0).color(tint)),
            )
            .child(
                text(notice.message.clone())
                    .grow(1.0)
                    .min_w(0.0)
                    .font(rune::TextStyle::new(12.5, 520.0))
                    .color(paint.t.text)
                    .max_lines(5),
            );
        if ui.can_undo_notifications && notice.kind == NoticeKind::Success {
            notice_bar = notice_bar.child(compact_button(
                "undo-notifications",
                "Undo",
                Some(&icons::ROTATE_CCW),
                paint,
                true,
                |ui| {
                    ui.can_undo_notifications = false;
                    ui.operation_as(
                        "Restoring notifications",
                        "Notifications restored",
                        bridge::undo_notifications,
                    );
                },
            ));
        }
        let mut toast = notice_bar
            .child(
                el().key("dismiss-notice")
                    .size(26.0, 26.0)
                    .min_w(26.0)
                    .center()
                    .radius(8.0)
                    .continuous_corners()
                    .role("button")
                    .label("Dismiss message")
                    .focusable(true)
                    .hover(paint.hover_wash)
                    .child(icon(&icons::CLOSE, 14.0).color(paint.subdued))
                    .on_press(|ui: &mut Ui| ui.dismiss_notice()),
            )
            .pin(None, None, Some(22.0), Some(20.0));
        if ui.motion_allowed {
            toast = toast.transition(Transition::move_edge(Edge::Bottom));
        }
        root = root.child(toast);
    }
    if ui.drop_over {
        root = root.outline(2.0, 0.0, paint.accent);
    }
    root.on_drop_files(|ui: &mut Ui, files, _| ui.send_dropped(files))
        .on_drop_hover(|ui: &mut Ui, over, _| ui.drop_over = over)
}

fn on_key(ui: &mut Ui, event: &KeyEvent, _: &mut Tx) -> bool {
    match event.key {
        Key::Escape => {
            if ui.palette_open {
                ui.palette_open = false;
            } else if ui.renaming_peer.is_some() {
                ui.renaming_peer = None;
            } else {
                ui.confirm = None;
                ui.dismiss_notice();
            }
            true
        }
        Key::Command('k') | Key::Command('K') => {
            ui.toggle_palette();
            true
        }
        Key::Command('1') => {
            ui.navigate(Page::Overview);
            true
        }
        Key::Command('2') => {
            ui.navigate(Page::Transfers);
            true
        }
        Key::Command('3') => {
            ui.navigate(Page::Notifications);
            true
        }
        Key::Command('4') => {
            ui.navigate(Page::Links);
            true
        }
        Key::Command('5') => {
            ui.navigate(Page::Pairing);
            true
        }
        Key::Command('6') => {
            ui.navigate(Page::Settings);
            true
        }
        Key::Command('7') => {
            ui.navigate(Page::About);
            true
        }
        Key::Command('8') => {
            ui.navigate(Page::Clipboard);
            true
        }
        Key::Command('9') => {
            ui.navigate(Page::Extensions);
            true
        }
        _ => false,
    }
}

fn refresh_native_preferences(ui: &mut Ui, focused: bool, tx: &mut Tx) {
    if focused {
        ui.motion_allowed = window_material::animations_enabled();
        ui.backdrop_active = window_material::apply(ui.material, &ui.appearance, ui.transparency);
        #[cfg(windows)]
        let _ = window_icon::update_appearance(&ui.appearance);
        tx.instant();
    }
}

#[cfg(windows)]
fn on_global_hotkey(action: window_chrome::HotkeyAction) {
    if let Some(handle) = HANDLE.get() {
        handle.update(move |ui, tx| {
            match action {
                window_chrome::HotkeyAction::CommandPalette => {
                    ui.palette_open = true;
                    ui.palette_query.replace_text("");
                }
            }
            tx.instant();
        });
    }
}

#[cfg(windows)]
fn on_window_shown() {
    if let Some(handle) = HANDLE.get() {
        let next = bridge::snapshot();
        handle.update(move |ui, tx| {
            ui.sync(next);
            ui.backdrop_active =
                window_material::apply(ui.material, &ui.appearance, ui.transparency);
            let _ = window_icon::update_appearance(&ui.appearance);
            tx.instant();
        });
    }
}

fn on_native_drop_files(files: Vec<PathBuf>) {
    if let Some(handle) = HANDLE.get() {
        handle.update(move |ui, tx| {
            ui.send_dropped(&files);
            tx.instant();
        });
    }
}

fn setup_native_window(window: &rune::WindowHandle) {
    #[cfg(windows)]
    let _ = window_icon::install(window);
    #[cfg(windows)]
    if let Err(error) = window_chrome::install(window, on_global_hotkey, on_window_shown) {
        eprintln!("Conduit native caption: {error}");
    }
    window_material::register_file_drop(on_native_drop_files);
    let active = window_material::install(
        window,
        bridge::material_preference(),
        &bridge::theme_preference(),
        bridge::transparency_preference(),
    );
    if let Some(handle) = HANDLE.get() {
        handle.update(move |ui, tx| {
            ui.backdrop_active = active;
            tx.instant();
        });
    }
}

fn connected_scene(ui: &mut Ui) {
    ui.snap.peers.clear();
    ui.snap.connection = bridge::Connection {
        state: "Connected".into(),
        device: "Android phone".into(),
        route: "LAN".into(),
        linked: true,
        ..Default::default()
    };
    ui.snap.transfers = vec![bridge::Transfer {
        id: "aabbccddee".into(),
        name: "image.jpg".into(),
        direction: "outbound".into(),
        bytes: 75,
        total: 100,
        state: "transferring".into(),
        terminal: false,
        ..Default::default()
    }];
}

// Deterministic visual fixtures; no real names, history, endpoints or pairings.
fn qa_overview(ui: &mut Ui) {
    ui.snap = bridge::Snapshot::default();
    ui.page = Page::Overview;
    ui.notice = None;
    ui.notification_icons.clear();
    ui.wallpaper = None;
    ui.snap.settings.relay_mode = "default".into();
    ui.snap.settings.relays = vec!["relay.example.org:41113".into()];
    ui.snap.settings.effective_relays = ui.snap.settings.relays.clone();
    ui.snap.settings.relays_source = "built_in".into();
    ui.snap.settings.proxy_mode = "system".into();
    ui.snap.settings.notification_retention_days = 30;
    ui.snap.settings.tray_icon = true;
    ui.snap.settings.auto_copy_otp = true;
    ui.snap.settings.clipboard_files = true;
    ui.snap.settings.localsend_enabled = true;
    ui.discard_settings_changes();
    ui.expanded_notification = None;
    ui.appearance = "system".into();
    connected_scene(ui);
    ui.snap.connection.device = "Android phone".into();
    ui.snap.daemon_available = true;
    ui.snap.transfers[0].name = "Vacation photos.zip".into();
    ui.snap.transfers[0].bytes = 45 * 1024 * 1024;
    ui.snap.transfers[0].total = 64 * 1024 * 1024;
    ui.snap.transfers.extend([
        bridge::Transfer {
            id: "finished-report".into(),
            name: "Project notes.pdf".into(),
            direction: "outbound".into(),
            bytes: 258048,
            total: 258048,
            state: "completed".into(),
            terminal: true,
            ..Default::default()
        },
        bridge::Transfer {
            id: "received-photo".into(),
            name: "Camera photo.jpg".into(),
            direction: "inbound".into(),
            bytes: 3145728,
            total: 3145728,
            state: "completed".into(),
            terminal: true,
            ..Default::default()
        },
        bridge::Transfer {
            id: "cancelled-archive".into(),
            name: "Archive.zip".into(),
            direction: "outbound".into(),
            bytes: 1024,
            total: 10485760,
            state: "cancelled".into(),
            terminal: true,
            ..Default::default()
        },
    ]);
    ui.snap.transfers.push(bridge::Transfer {
        id: "failed-video".into(),
        name: "Video.mp4".into(),
        direction: "inbound".into(),
        bytes: 1024,
        total: 4 * 1024 * 1024,
        state: "failed".into(),
        detail: "Connection lost".into(),
        terminal: true,
    });
    ui.snap.notifications = vec![bridge::Notification {
        id: "qa-notification".into(),
        key: "qa-notification".into(),
        timestamp_ms: 1_793_888_400_000,
        package: "example.messages".into(),
        app: "Messages".into(),
        title: "Project update".into(),
        body: "The review notes are ready to read.".into(),
    }];
    ui.snap.battery = bridge::BatteryStatus {
        known: true,
        level: 84,
        charging: false,
        ..Default::default()
    };
    ui.snap.capabilities = bridge::default_capabilities();
    ui.snap.plugins = bridge::default_plugin_slots();
    ui.snap.links = vec![bridge::SharedLink {
        id: "qa-link".into(),
        timestamp_ms: 1_793_889_000_000,
        title: "Conduit source code".into(),
        url: "https://github.com/nonlog/Conduit".into(),
        source: "Android phone".into(),
    }];
}
fn qa_transfers(ui: &mut Ui) {
    qa_overview(ui);
    ui.page = Page::Transfers;
}
fn qa_notifications(ui: &mut Ui) {
    qa_overview(ui);
    ui.page = Page::Notifications;
    ui.snap.notifications.extend([
        bridge::Notification {
            id: "qa-calendar".into(), key: "qa-calendar".into(), timestamp_ms: 1_793_887_200_000,
            package: "example.calendar".into(), app: "Calendar".into(),
            title: "Design review".into(), body: "The team meeting starts in 15 minutes. Room 4 or join online.".into(),
        },
        bridge::Notification {
            id: "qa-mail".into(), key: "qa-mail".into(), timestamp_ms: 1_793_883_600_000,
            package: "example.mail".into(), app: "Mail".into(),
            title: "Weekly project notes".into(), body: "The latest project notes are ready. Review the changes and share your feedback before the next planning session.".into(),
        },
        bridge::Notification {
            id: "qa-message-previous".into(), key: "qa-message-previous".into(), timestamp_ms: 1_793_802_000_000,
            package: "example.messages".into(), app: "Messages".into(),
            title: "Avery".into(), body: "Thanks for sending the files. Everything arrived safely.".into(),
        },
    ]);
}
fn qa_links(ui: &mut Ui) {
    qa_overview(ui);
    ui.page = Page::Links;
}
fn qa_pairing(ui: &mut Ui) {
    qa_overview(ui);
    ui.page = Page::Pairing;
    ui.snap.pairing = bridge::Pairing {
        active: true,
        paired: true,
        device: "Android phone".into(),
        code: "123456".into(),
    };
    ui.refresh_pairing_qr();
}
fn qa_settings(ui: &mut Ui) {
    qa_overview(ui);
    ui.page = Page::Settings;
    ui.snap.settings.relay_mode = "custom".into();
    ui.snap.settings.relays = vec!["relay.example.org:41113".into()];
    ui.snap.settings.effective_relays = ui.snap.settings.relays.clone();
    ui.snap.settings.relays_source = "config".into();
    ui.discard_settings_changes();
}
fn qa_offline(ui: &mut Ui) {
    qa_overview(ui);
    ui.snap.connection = bridge::Connection::default();
    ui.snap.transfers.clear();
}
fn qa_extensions(ui: &mut Ui) {
    qa_overview(ui);
    ui.page = Page::Extensions;
    ui.snap.elevated = bridge::ElevatedStatus {
        adb_found: true,
        target_serial: "192.168.1.25:38945".into(),
        target_model: "OnePlus 12".into(),
        mode: "wireless_adb".into(),
        sensitive_notifications: true,
        background_clipboard: true,
        accessibility_enabled: true,
        doze_whitelisted: true,
        shizuku_installed: true,
        summary: "Enhanced access active on OnePlus 12.".into(),
    };
    if let Some(first) = ui.snap.plugins.first_mut() {
        first.installed = true;
        first.enabled = true;
        first.peer_ready = true;
    }
    ui.snap.phone_apps = vec![
        bridge::PhoneAppEntry {
            name: "Messages".into(),
            package: "com.google.android.apps.messaging".into(),
        },
        bridge::PhoneAppEntry {
            name: "Settings".into(),
            package: "com.android.settings".into(),
        },
    ];
    ui.snap.phone_state = bridge::PhoneLiveState {
        known: true,
        media_title: "Starlight".into(),
        media_artist: "Muse".into(),
        media_app: "Music".into(),
        media_playing: true,
        torch_available: true,
        torch_on: false,
        ringer_mode: "normal".into(),
        volume_pct: 70,
        call_state: "idle".into(),
        sms_direct: true,
        call_direct: true,
        ..Default::default()
    };
}
/// A phone plus two computers: one selected over direct LAN, one still connecting over Relay.
fn qa_multipeer(ui: &mut Ui) {
    qa_overview(ui);
    ui.page = Page::Overview;
    ui.snap.peers = vec![
        bridge::PeerDevice {
            id: "qa-phone".into(),
            name: "Android phone".into(),
            kind: "phone".into(),
            state: "connected".into(),
            route: "lan".into(),
            enabled: true,
            selected: true,
            ..Default::default()
        },
        bridge::PeerDevice {
            id: "qa-studio".into(),
            name: "Studio desktop".into(),
            kind: "desktop".into(),
            state: "connected".into(),
            route: "lan".into(),
            enabled: true,
            selected: true,
            phone_route: "lan".into(),
            ..Default::default()
        },
        bridge::PeerDevice {
            id: "qa-office".into(),
            name: "Office desktop".into(),
            kind: "desktop".into(),
            state: "connecting".into(),
            route: "relay".into(),
            enabled: true,
            ..Default::default()
        },
    ];
    ui.snap.pairing.paired = true;
    ui.snap.pairing.device = "Android phone".into();
}

fn setup_watcher(handle: AppHandle<Ui>) {
    std::thread::spawn(move || {
        let dir = bridge::data_dir();
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let mut watcher = match notify::recommended_watcher(move |event| {
            let _ = tx.send(event);
        }) {
            Ok(watcher) => watcher,
            Err(_) => return,
        };
        // Icons can arrive just after the TSV write on the notifier thread.
        // Observe their real file events too; never fetch or poll artwork.
        if watcher.watch(&dir, RecursiveMode::Recursive).is_err() {
            return;
        }
        for message in take_launch_notices() {
            handle.update(move |ui, _| {
                ui.page = Page::Transfers;
                ui.show_notice(message, NoticeKind::Error);
            });
        }
        while let Ok(event) = rx.recv() {
            let Ok(event) = event else { continue };
            if matches!(event.kind, notify::EventKind::Access(_)) {
                continue;
            }
            if event.paths.iter().any(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case("wallpaper.jpg"))
            }) {
                handle.update(|ui, _| ui.refresh_wallpaper());
            }
            if event.paths.iter().any(|path| {
                path.parent()
                    .and_then(|parent| parent.file_name())
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case("icons"))
            }) {
                handle.update(|ui, _| ui.refresh_notification_icons());
            }
            if event.paths.iter().any(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with(LAUNCH_NOTICE_PREFIX) && name.ends_with(".txt")
                    })
            }) {
                for message in take_launch_notices() {
                    handle.update(move |ui, _| {
                        ui.page = Page::Transfers;
                        ui.show_notice(message, NoticeKind::Error);
                    });
                }
            }
            if !event.paths.iter().any(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        bridge::OBSERVED_FILES
                            .iter()
                            .any(|key| name.eq_ignore_ascii_case(key))
                    })
            }) {
                continue;
            }
            let next = bridge::snapshot();
            handle.update_if(move |ui, _| {
                if ui.snap == next {
                    return false;
                }
                ui.sync(next);
                true
            });
        }
    });
}

fn initialize_images(ui: &mut Ui, wake: Waker) {
    let cache = ImageCache::new(wake);
    ui.image_cache = Some(cache);
    ui.refresh_wallpaper();
    ui.refresh_pairing_qr();
    ui.refresh_notification_icons();
}

fn poll_ui(ui: &mut Ui, now: f64, tx: &mut Tx) -> bool {
    let Some(notice) = &mut ui.notice else {
        return false;
    };
    let tick = notice.tick(now);
    if let Some(delay) = tick.wake_after {
        tx.wake_after(delay);
    }
    if tick.expired {
        ui.dismiss_notice();
        tx.instant();
        return true;
    }
    false
}

#[cfg(windows)]
fn acquire_instance() -> Option<windows_sys::Win32::Foundation::HANDLE> {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, BringWindowToTop, FindWindowW, GetWindowThreadProcessId,
        IsIconic, PostMessageW, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };
    let name = if stable_executable() {
        "Local\\Conduit.Rune.Stable.2026\0"
    } else {
        "Local\\Conduit.Rune.Preview.2026\0"
    };
    let key: Vec<u16> = name.encode_utf16().collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, key.as_ptr()) };
    if handle.is_null() {
        return None;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if let Some(message) = launch_error() {
            let _ = write_launch_notice(&message);
        }
        let is_bg_spawn = has_cli_flag("--background");
        if !is_bg_spawn {
            let cls: Vec<u16> = "Window Class\0".encode_utf16().collect();
            let title: Vec<u16> = format!("{}\0", window_title()).encode_utf16().collect();
            let window = unsafe { FindWindowW(cls.as_ptr(), title.as_ptr()) };
            if !window.is_null() {
                unsafe {
                    let mut pid = 0u32;
                    let _ = GetWindowThreadProcessId(window, &mut pid);
                    if pid != 0 {
                        let _ = AllowSetForegroundWindow(pid);
                    }
                    let _ = PostMessageW(window, window_chrome::WM_CONDUIT_SHOW, 0, 0);
                    if IsIconic(window) != 0 {
                        ShowWindow(window, SW_RESTORE);
                    } else {
                        ShowWindow(window, SW_SHOW);
                    }
                    let _ = BringWindowToTop(window);
                    let _ = SetForegroundWindow(window);
                }
            }
        }
        unsafe { windows_sys::Win32::Foundation::CloseHandle(handle) };
        return None;
    }
    Some(handle)
}

fn has_cli_flag(flag: &str) -> bool {
    std::env::args_os().any(|a| a.as_os_str() == flag)
}

fn main() {
    let is_background = has_cli_flag("--background");
    window_chrome::set_background_start(is_background);
    let is_headless = std::env::args_os().any(|a| {
        matches!(
            a.to_string_lossy().as_ref(),
            "--snap" | "--tree" | "--script"
        )
    });
    #[cfg(windows)]
    let _instance_guard = if is_headless {
        None
    } else {
        let Some(handle) = acquire_instance() else {
            return;
        };
        Some(handle)
    };

    let app = App::new(AppSpec {
        scenes: &[
            ("connected", connected_scene),
            ("qa-overview", qa_overview),
            ("qa-transfers", qa_transfers),
            ("qa-notifications", qa_notifications),
            ("qa-links", qa_links),
            ("qa-pairing", qa_pairing),
            ("qa-settings", qa_settings),
            ("qa-extensions", qa_extensions),
            ("qa-multipeer", qa_multipeer),
            ("qa-offline", qa_offline),
        ],
        on_key: Some(on_key),
        setup: Some(initialize_images),
        poll: Some(poll_ui),
        min_size: Some((760.0, 510.0)),
        ..AppSpec::new(window_title(), (1020.0, 605.0), Ui::init, view)
    })
    .window_options(rune::WindowOptions {
        transparent: cfg!(windows),
        ..Default::default()
    })
    .on_focus(refresh_native_preferences)
    .tab_visits_controls(true)
    // Rune's first Windows frame can be initialized before the final DPI-sized
    // client area settles. Nudge its native size once to trigger a real resize
    // event and synchronize the surface + logical viewport without polling.
    .on_window(|window| {
        setup_native_window(window);
        window.resize_instant((1020.0, 604.0));
    })
    // Try again after the first GPU frame if the native HWND was not yet
    // available when Rune first invoked on_window().
    .on_ready(setup_native_window);
    let handle = app.handle();
    let _ = HANDLE.set(handle.clone());
    // Only a user-launched desktop starts or watches the installed daemon. Headless
    // storybook/screenshot tests must not touch an identity or launch a background process.
    if !is_headless {
        setup_watcher(handle.clone());
        std::thread::spawn(move || {
            let error = bridge::ensure_daemon().err();
            let next = bridge::snapshot();
            handle.update(move |ui, _| {
                ui.sync(next);
                if let Some(error) = error {
                    ui.show_notice(error, NoticeKind::Error);
                }
            });
        });
    }
    app.run();
    #[cfg(windows)]
    window_icon::release();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every text the last frame drew, for assertions about what a user can read.
    fn texts(rt: &Runtime<Ui>) -> Vec<String> {
        rt.elements()
            .iter()
            .filter_map(|el| el.text.clone())
            .collect()
    }

    /// The brand's link mark is the sidebar's one toggle: no second rail button exists.
    fn sidebar_toggle(rt: &Runtime<Ui>) -> (String, String) {
        let found: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|el| el.key.as_deref() == Some("sidebar-toggle") && !el.exiting)
            .collect();
        assert_eq!(found.len(), 1, "one sidebar toggle: {found:?}");
        let toggle = &found[0];
        assert!(toggle.path.contains("brand"), "{toggle:?}");
        assert!(
            toggle.rect[2] >= 32.0 && toggle.rect[3] >= 32.0,
            "toggle hit area {}x{}",
            toggle.rect[2],
            toggle.rect[3]
        );
        (
            toggle.path.clone(),
            toggle.label.clone().expect("toggle label"),
        )
    }

    #[test]
    fn operation_success_expires_and_navigation_cannot_revive_a_stale_banner() {
        let mut ui = Ui::init();
        qa_overview(&mut ui);
        let old = ui.show_notice("Starting pairing", NoticeKind::Progress);
        ui.navigate(Page::Notifications);
        ui.complete_notice(old, Ok(()), "Starting pairing completed");
        assert!(ui.notice.is_none());
        ui.show_notice("Settings saved", NoticeKind::Success);
        assert!(!poll_ui(&mut ui, 10.0, &mut Tx::default()));
        assert!(!poll_ui(&mut ui, 14.9, &mut Tx::default()));
        assert!(poll_ui(&mut ui, 15.0, &mut Tx::default()));
        assert!(ui.notice.is_none());
    }

    #[test]
    fn notification_cards_have_app_identity_time_and_searchable_content() {
        let mut ui = Ui::init();
        qa_notifications(&mut ui);
        let mut rt = Runtime::new(ui, view, (1020.0, 720.0), Env::new(false, 1.0));
        rt.frame(0.0);
        for key in [
            "notification-toolbar",
            "notification-timeline",
            "notification-icon-qa-notification",
            "notification-time-qa-notification",
        ] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
        rt.update(|s, tx| {
            s.search.replace_text("Calendar");
            tx.instant();
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("notification-qa-calendar").is_some());
        assert!(rt.find("notification-qa-notification").is_none());
    }

    #[test]
    fn hover_overlays_preserve_readable_notification_text_in_both_themes() {
        for dark in [false, true] {
            for backdrop in [false, true] {
                let paint = Paint::new(dark).with_backdrop(backdrop, 70);
                // Rune composites El::hover on top of the *existing* fill.
                // An opaque or high-alpha hover wash would produce the
                // unreadable pale rectangle seen in the desktop regression.
                assert!(paint.hover_wash.a > 0.0 && paint.hover_wash.a <= 0.06);
                assert!(paint.press_wash.a <= 0.12);
                assert!(paint.line.a <= 0.19);
                if backdrop {
                    assert!(paint.card.a >= 0.30 && paint.card.a <= 0.48);
                    assert!(paint.block.a <= 0.12);
                    assert!(paint.inset.a <= 0.25);
                    assert!(paint.selected.a <= 0.55);
                } else {
                    assert!(paint.card.a >= 0.99);
                }
                assert_eq!(paint.hover_wash.a, Paint::new(dark).hover_wash.a);
            }
        }
    }

    #[test]
    fn transparency_is_bounded_and_uses_one_background_tint() {
        assert_eq!(transparency_at(8.0, 216.0), 0);
        assert_eq!(transparency_at(108.0, 216.0), 50);
        assert_eq!(transparency_at(208.0, 216.0), 100);
        assert_eq!(transparency_at(999.0, 216.0), 100);
        assert_eq!(transparency_at(f32::NAN, 216.0), 0);
        for dark in [false, true] {
            for percent in [0, 25, 60, 100] {
                let palette = Paint::new(dark).with_backdrop(true, percent);
                assert_eq!(palette.surface, palette.sidebar);
                assert!((palette.surface.a - (1.0 - f32::from(percent) / 100.0)).abs() < 0.001);
                assert_eq!(palette.t.text.a, 1.0);
            }
        }
    }

    #[test]
    fn paused_connection_has_reconnect_without_losing_pairing_controls() {
        let mut ui = Ui::init();
        connected_scene(&mut ui);
        ui.snap.connection.linked = false;
        ui.snap.connection.paused = true;
        ui.snap.pairing.paired = true;
        let mut rt = Runtime::new(ui, view, (760.0, 510.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("connection-toggle").is_some());
        assert!(rt.find("nav-Pairing").is_some());
        assert!(rt.find("connection-pair").is_none());
        assert!(rt.state.snap.pairing.paired);
        assert!(!rt.state.snap.connection.linked);
        rt.state.snap.pairing.paired = false;
        rt.invalidate();
        rt.frame(2.0 / 60.0);
        assert!(rt.find("connection-pair").is_some());
    }

    #[test]
    fn floating_notice_does_not_shift_page_layout() {
        let mut ui = Ui::init();
        connected_scene(&mut ui);
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let before_conn = rt.find("connection").expect("connection card");
        let before_summary = rt.find("overview-summary").expect("overview summary");
        rt.state
            .show_notice("Checking phone access...", NoticeKind::Progress);
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        assert!(rt.find("notice").is_some());
        assert!(rt.find("dismiss-notice").is_some());
        let after_conn = rt.find("connection").expect("connection card after notice");
        let after_summary = rt
            .find("overview-summary")
            .expect("overview summary after notice");
        assert_eq!(before_conn, after_conn);
        assert_eq!(before_summary, after_summary);
    }

    #[test]
    fn native_appearance_controls_expose_real_material_and_motion_preferences() {
        let mut ui = Ui::init();
        ui.page = Page::Settings;
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for key in ["material-acrylic", "material-mica", "material-solid"] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
        assert!(rt.find("smooth-scroll").is_none());
    }

    #[test]
    fn native_ui_renders_and_navigates_without_daemon() {
        let mut ui = Ui::init();
        connected_scene(&mut ui);
        let mut rt = Runtime::new(ui, view, (1060.0, 750.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("connection-send").is_some());
        for page in Page::ALL {
            assert!(rt.find(&format!("nav-icon-{}", page.name())).is_some());
        }
        let (x, y) = rt.find("nav-Transfers").expect("transfers navigation");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.page, Page::Transfers);
        assert!(rt.find("transfer-aabbccddee").is_some());
    }

    #[test]
    fn workbench_layout_preserves_core_controls_in_both_themes() {
        for dark in [false, true] {
            for size in [(760.0, 510.0), (1020.0, 605.0)] {
                let mut ui = Ui::init();
                connected_scene(&mut ui);
                ui.appearance = if dark { "dark" } else { "light" }.into();
                let mut rt = Runtime::new(ui, view, size, Env::new(dark, 1.0));
                rt.frame(0.0);
                for key in [
                    "sidebar",
                    "sidebar-toggle",
                    "sidebar-device",
                    "connection",
                    "connection-route",
                    "connection-send",
                    "overview-summary",
                    "drop-hint",
                    "page-header",
                ] {
                    assert!(rt.find(key).is_some(), "missing {key} in {dark:?} {size:?}");
                }
                // The brand title shows only beside the logo in the expanded sidebar; the
                // window caption always names the app.
                let titled = texts(&rt).iter().filter(|t| *t == "Conduit").count();
                assert_eq!(
                    titled,
                    if size.0 > 930.0 { 2 } else { 1 },
                    "brand text at {dark:?} {size:?}"
                );
            }
            let mut ui = Ui::init();
            ui.navigate(Page::Settings);
            ui.appearance = if dark { "dark" } else { "light" }.into();
            let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(dark, 1.0));
            rt.frame(0.0);
            for key in [
                "settings-appearance",
                "settings",
                "settings-files",
                "save-settings",
                "windows-integration",
            ] {
                assert!(rt.find(key).is_some(), "missing Settings control {key}");
            }
        }
    }

    #[test]
    fn settings_edit_does_not_get_replaced_on_notification_updates() {
        let mut ui = Ui::init();
        ui.settings_dirty = true;
        ui.manual_proxy.replace_text("socks5://manual:1080");
        let mut next = ui.snap.clone();
        next.notifications.push(bridge::Notification {
            id: "1".into(),
            ..Default::default()
        });
        ui.sync(next);
        assert_eq!(ui.manual_proxy.text, "socks5://manual:1080");
    }

    #[test]
    fn shell_send_errors_are_allowlisted_and_bounded() {
        let base = vec![
            "conduit-rune.exe".into(),
            "--send-error".into(),
            "Bad\0file".into(),
        ];
        assert_eq!(send_error_from_args(&base).as_deref(), Some("Badfile"));
        assert!(
            send_error_from_args(&["app.exe".into(), "--unknown".into(), "x".into()]).is_none()
        );
        assert_eq!(
            send_error_from_args(&["app.exe".into(), "--send-error".into(), "x".repeat(5000)])
                .unwrap()
                .len(),
            1024
        );
    }

    #[test]
    fn native_search_and_about_render_headlessly() {
        let mut ui = Ui::init();
        connected_scene(&mut ui);
        ui.navigate(Page::Transfers);
        ui.search.replace_text("no-such-transfer");
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("search-box").is_some());
        assert!(rt.find("transfer-aabbccddee").is_none());
        let mut about = Ui::init();
        about.navigate(Page::About);
        about.appearance = "light".into();
        let mut about_rt = Runtime::new(about, view, (1020.0, 605.0), Env::new(false, 1.0));
        about_rt.frame(0.0);
        assert!(about_rt.find("about").is_some());
        assert!(about_rt.find("about-github").is_some());
        assert!(about_rt.find("about-nova").is_none());
        assert!(about_rt.find("about-winui").is_none());
    }

    #[test]
    fn native_search_accepts_click_focus_and_keyboard_input() {
        let mut ui = Ui::init();
        connected_scene(&mut ui);
        ui.navigate(Page::Transfers);
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let (x, y) = rt.find("search-input").expect("search field present");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.key(KeyEvent {
            key: Key::Text("rune".into()),
            mods: rune::Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.search.text, "rune");
        assert!(rt.find("transfer-aabbccddee").is_none());
    }
    #[test]
    fn overview_keeps_primary_actions_visible_without_dashboard_metrics() {
        for dark in [false, true] {
            for size in [(760.0, 510.0), (1020.0, 605.0), (1280.0, 800.0)] {
                let mut ui = Ui::init();
                connected_scene(&mut ui);
                ui.appearance = if dark { "dark" } else { "light" }.into();
                let mut rt = Runtime::new(ui, view, size, Env::new(dark, 1.0));
                rt.frame(0.0);
                rt.frame(1.0 / 60.0);
                assert!(rt.find("connection-pair").is_none());
                for key in [
                    "connection-send",
                    "connection-ring",
                    "connection-toggle",
                    "nav-Pairing",
                    "show-transfers",
                    "sidebar-device",
                ] {
                    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
                    assert!(
                        x >= 0.0 && x <= size.0 && y >= 0.0 && y <= size.1,
                        "{key} is clipped at {size:?}: {x}, {y}"
                    );
                }
                assert!(rt.find("metric-Transfers").is_none());
            }
        }
    }

    #[test]
    fn readable_transfer_sizes_cover_empty_and_large_files() {
        assert_eq!(byte_size(0), "0 B");
        assert_eq!(byte_size(1024), "1.0 KB");
        assert_eq!(byte_size(1024 * 1024), "1.0 MB");
        assert_eq!(byte_size(2 * 1024 * 1024 * 1024), "2.0 GB");
    }
    #[test]
    fn paired_active_qr_and_cancel_fit_in_the_smallest_window() {
        let mut ui = Ui::init();
        qa_pairing(&mut ui);
        let mut rt = Runtime::new(ui, view, (760.0, 510.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        for key in ["pairing-qr", "cancel-pair"] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!(
                x > 0.0 && x < 760.0 && y > 0.0 && y < 510.0,
                "clipped {key}"
            );
        }
        assert!(rt.find("forget-pair").is_none());
    }
    #[test]
    fn native_transfer_filters_are_interactive_and_combine_with_search() {
        let mut ui = Ui::init();
        qa_transfers(&mut ui);
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let (x, y) = rt.find("filter-failed").expect("real failed filter");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert!(rt.find("transfer-failed-video").is_some());
        assert!(rt.find("transfer-finished-report").is_none());
        rt.update(|ui, tx| {
            ui.search.replace_text("Video");
            tx.instant();
        });
        rt.frame(0.2);
        assert!(rt.find("transfer-failed-video").is_some());
        rt.update(|ui, tx| {
            ui.search.replace_text("nonexistent");
            tx.instant();
        });
        rt.frame(0.3);
        assert!(rt.find("transfer-failed-video").is_none());
    }

    #[test]
    fn other_computers_list_each_desktop_with_target_send_and_toggle_actions() {
        for size in [(760.0, 510.0), (1020.0, 605.0)] {
            let mut ui = Ui::init();
            qa_multipeer(&mut ui);
            let mut rt = Runtime::new(ui, view, size, Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0 / 60.0);
            for key in [
                "other-computers",
                "peer-row-qa-studio",
                "peer-row-qa-office",
                // The phone is not a computer; it keeps its own connection card.
                "connection",
            ] {
                let (x, y) = rt
                    .find(key)
                    .unwrap_or_else(|| panic!("missing {key} at {size:?}"));
                assert!(
                    x >= 0.0 && x <= size.0 && y >= 0.0 && y <= size.1,
                    "{key} is clipped at {size:?}: {x}, {y}"
                );
            }
            // The transfer summary stays reachable below the device list.
            assert!(rt.find("overview-summary").is_some());
            // Target selection happens by clicking the row; rename happens on double-click.
            assert!(rt.find("select-peer-qa-studio").is_none());
            assert!(rt.find("select-peer-qa-office").is_none());
            assert!(rt.find("rename-peer-qa-office").is_none());
            assert!(rt.find("send-peer-qa-studio").is_some());
            assert!(rt.find("toggle-peer-qa-office").is_some());
            // Desktop rows never show a phone notification toggle.
            assert!(rt.find("notif-peer-qa-studio").is_none());
            assert!(rt.find("notif-peer-qa-office").is_none());
        }
    }

    #[test]
    fn phone_rows_show_per_device_notification_toggle_and_muted_badge() {
        let mut ui = Ui::init();
        ui.snap.connection.linked = true;
        ui.snap.pairing.paired = true;
        ui.snap.peers = vec![
            bridge::PeerDevice {
                id: "phone-a".into(),
                name: "OnePlus 12".into(),
                kind: "phone".into(),
                state: "connected".into(),
                route: "lan".into(),
                enabled: true,
                selected: true,
                notifications_muted: false,
                ..Default::default()
            },
            bridge::PeerDevice {
                id: "phone-b".into(),
                name: "Marble".into(),
                kind: "phone".into(),
                state: "connected".into(),
                route: "lan".into(),
                enabled: true,
                selected: false,
                notifications_muted: true,
                ..Default::default()
            },
        ];
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("notif-peer-phone-a").is_some());
        assert!(rt.find("notif-peer-phone-b").is_some());
        assert!(rt.find("ring-peer-phone-a").is_some());
        assert!(rt.find("ring-peer-phone-b").is_some());
    }

    #[test]
    fn double_clicking_peer_name_renames_only_while_card_clicks_only_focus() {
        let mut ui = Ui::init();
        qa_multipeer(&mut ui);
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);

        let name_el = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("peer-name-qa-office"))
            .expect("peer name hit target");
        let main_el = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("peer-main-qa-office"))
            .expect("peer main hit target");
        // Name hit target must hug the text, not stretch across the whole card.
        assert!(
            name_el.rect[2] < main_el.rect[2] * 0.5,
            "name target too wide: {:?} vs main {:?}",
            name_el.rect,
            main_el.rect
        );

        // Double-clicking the card body (blank space right of the name) must NEVER rename.
        let card_x = main_el.rect[0] + main_el.rect[2] - 20.0;
        let card_y = main_el.rect[1] + main_el.rect[3] * 0.5;
        for _ in 0..2 {
            rt.pointer_down(card_x, card_y);
            rt.pointer_up(card_x, card_y);
            rt.frame(1.0 / 60.0);
        }
        assert!(
            rt.find("rename-input-qa-office").is_none(),
            "double-clicking card outside name should not open rename"
        );

        // Double-clicking directly on the name text opens rename WITHOUT triggering select.
        let mut ui2 = Ui::init();
        qa_multipeer(&mut ui2);
        let mut rt2 = Runtime::new(ui2, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt2.frame(0.0);
        rt2.frame(1.0 / 60.0);
        let (nx, ny) = rt2.find("peer-name-qa-office").expect("peer name center");
        for _ in 0..2 {
            rt2.pointer_down(nx, ny);
            rt2.pointer_up(nx, ny);
            rt2.frame(1.0 / 60.0);
        }
        assert!(
            rt2.find("rename-input-qa-office").is_some(),
            "double-clicking device name should open inline rename"
        );
        assert!(
            rt2.find("notice").is_none(),
            "double-clicking device name must not trigger focus-switch notice"
        );
    }

    #[test]
    fn shared_links_and_clipboard_rows_use_uniform_icon_buttons() {
        let mut ui = Ui::init();
        qa_overview(&mut ui);
        ui.page = Page::Links;
        ui.snap.links = vec![bridge::SharedLink {
            id: "l1".into(),
            timestamp_ms: 1_793_888_400_000,
            title: "Example".into(),
            url: "https://example.com".into(),
            source: "Phone".into(),
        }];
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let copy_btn = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("copy-link-l1"))
            .expect("copy link icon button");
        let open_btn = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("open-l1"))
            .expect("open link icon button");
        assert_eq!(copy_btn.rect[2], 32.0);
        assert_eq!(copy_btn.rect[3], 32.0);
        assert_eq!(open_btn.rect[2], 32.0);
        assert_eq!(open_btn.rect[3], 32.0);
        assert!(rt.find("clear-links").is_some());

        let mut clip_ui = Ui::init();
        qa_overview(&mut clip_ui);
        clip_ui.page = Page::Clipboard;
        clip_ui.snap.clipboard = vec![bridge::ClipboardItem {
            id: "c1".into(),
            timestamp_ms: 1_793_888_400_000,
            direction: "in".into(),
            peer_name: "Phone".into(),
            kind: "text".into(),
            bytes: 12,
            preview: "Hello world".into(),
            text: "Hello world".into(),
        }];
        let mut clip_rt = Runtime::new(clip_ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        clip_rt.frame(0.0);
        let clip_copy = clip_rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("clip-copy-c1"))
            .expect("clip copy icon button");
        let clip_del = clip_rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("clip-del-c1"))
            .expect("clip remove icon button");
        assert_eq!(clip_copy.rect[2], 32.0);
        assert_eq!(clip_copy.rect[3], 32.0);
        assert_eq!(clip_del.rect[2], 32.0);
        assert_eq!(clip_del.rect[3], 32.0);
        assert!(clip_rt.find("clear-clipboard").is_some());
    }

    #[test]
    fn other_computers_stay_hidden_until_a_desktop_is_paired() {
        let mut ui = Ui::init();
        qa_overview(&mut ui);
        ui.snap.peers = vec![bridge::PeerDevice {
            id: "qa-phone".into(),
            kind: "phone".into(),
            state: "connected".into(),
            ..Default::default()
        }];
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("other-computers").is_none());
        assert!(rt.find("connection").is_some());
    }

    #[test]
    fn pairing_page_shows_only_phone_controls_and_no_join_field() {
        for size in [(760.0, 510.0), (1020.0, 605.0)] {
            let mut ui = Ui::init();
            qa_multipeer(&mut ui);
            ui.page = Page::Pairing;
            ui.snap.pairing.active = false;
            let mut rt = Runtime::new(ui, view, size, Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0 / 60.0);
            for key in [
                "paired-qa-phone",
                "pair-toggle-qa-phone",
                "forget-pair",
                "start-pair",
            ] {
                assert!(rt.find(key).is_some(), "missing {key} at {size:?}");
            }
            // Computers pair with the phone, never with this PC.
            for key in [
                "paired-qa-studio",
                "pair-toggle-qa-studio",
                "forget-peer-qa-studio",
                "join-pair-input",
                "join-pair-submit",
            ] {
                assert!(rt.find(key).is_none(), "unexpected {key} at {size:?}");
            }
            let shown = texts(&rt);
            assert!(shown.iter().any(|t| t == "Trusted phone"));
            for absent in [
                "Paired computer",
                "Connect to another computer",
                "Pair computer",
            ] {
                assert!(!shown.iter().any(|t| t == absent), "unexpected {absent}");
            }
        }
        // Unpairing the phone still takes two deliberate presses.
        let mut ui = Ui::init();
        qa_multipeer(&mut ui);
        ui.page = Page::Pairing;
        ui.snap.pairing.active = false;
        let mut rt = Runtime::new(ui, view, (1020.0, 1000.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let (x, y) = rt.find("forget-pair").expect("forget button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!(rt.state.confirm.as_deref(), Some("forget-pair"));
        assert!(rt.find("paired-qa-phone").is_some());
    }

    #[test]
    fn active_pairing_qr_is_unchanged_by_the_device_list() {
        let mut ui = Ui::init();
        qa_multipeer(&mut ui);
        ui.page = Page::Pairing;
        ui.snap.pairing.active = true;
        let mut rt = Runtime::new(ui, view, (760.0, 510.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("pairing-qr").is_some());
        assert!(rt.find("join-pair-input").is_none());
        assert!(rt.find("paired-qa-phone").is_none());
    }

    #[test]
    fn shared_links_page_offers_a_typed_web_address_field() {
        let mut ui = Ui::init();
        qa_links(&mut ui);
        let mut rt = Runtime::new(ui, view, (760.0, 510.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        for key in ["share-link-input", "share-link-submit", "links"] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
        let (x, y) = rt.find("share-link-input").expect("share field");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.key(KeyEvent {
            key: Key::Text("https://example.org".into()),
            mods: rune::Mods::default(),
        });
        rt.frame(1.0 / 30.0);
        assert_eq!(rt.state.share_link.text, "https://example.org");
    }

    #[test]
    fn peer_route_labels_cover_every_reported_state() {
        let peer = |state: &str, route: &str, phone_route: &str| bridge::PeerDevice {
            state: state.into(),
            route: route.into(),
            phone_route: phone_route.into(),
            enabled: true,
            ..Default::default()
        };
        assert_eq!(
            peer_route_label(&peer("connected", "lan", "")),
            ("LAN", true)
        );
        assert_eq!(
            peer_route_label(&peer("connected", "relay", "")),
            ("Relay", true)
        );
        assert_eq!(
            peer_route_label(&peer("connected", "", "")),
            ("Connected", true)
        );
        assert_eq!(
            peer_route_label(&peer("connecting", "", "")),
            ("Connecting", false)
        );
        assert_eq!(peer_route_label(&peer("paused", "", "")), ("Paused", false));
        assert_eq!(
            peer_route_label(&peer("offline", "", "")),
            ("Offline", false)
        );
        // The phone's roster is the only reachability signal for a synced computer.
        for route in ["lan", "relay", "online"] {
            assert_eq!(
                peer_route_label(&peer("offline", "", route)),
                ("Online via phone", true)
            );
        }
        assert_eq!(
            peer_route_label(&bridge::PeerDevice {
                state: "connected".into(),
                route: "lan".into(),
                ..Default::default()
            }),
            ("Paused", false)
        );
    }

    #[test]
    fn other_computers_sync_from_the_phone_and_never_ask_for_pc_pairing() {
        let mut ui = Ui::init();
        qa_multipeer(&mut ui);
        // A computer the phone reaches over Relay, not over a session with this PC.
        ui.snap.peers.push(bridge::PeerDevice {
            id: "qa-remote".into(),
            name: "Remote desktop".into(),
            kind: "desktop".into(),
            state: "offline".into(),
            enabled: true,
            phone_route: "relay".into(),
            ..Default::default()
        });
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("peer-row-qa-remote").is_some());
        let shown = texts(&rt);
        assert!(
            shown
                .iter()
                .any(|t| t == "Synced from your phone · direct encrypted transfer"),
            "missing sync subtitle: {shown:?}"
        );
        assert!(shown.iter().any(|t| t == "LAN"));
        // Each synced computer says it once: as its state tag when the phone is the only
        // route, or as muted detail next to a direct route.
        assert_eq!(
            shown
                .iter()
                .filter(|t| t.as_str() == "Online via phone")
                .count(),
            2,
            "Online via phone found more than once per computer: {shown:?}"
        );
        assert!(!shown.iter().any(|t| t == "Offline"));
        assert!(rt.find("send-peer-qa-remote").is_some());
    }

    #[test]
    fn sidebar_toggle_swaps_between_labels_and_an_icon_rail() {
        // Exiting elements still draw their text for one frame after a collapse.
        fn visible_texts(rt: &Runtime<Ui>) -> Vec<String> {
            rt.elements()
                .iter()
                .filter(|el| !el.exiting)
                .filter_map(|el| el.text.clone())
                .collect()
        }

        let mut ui = Ui::init();
        qa_overview(&mut ui);
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        // Expanded: the nav reads as text and the rail is 192pt wide.
        assert!(visible_texts(&rt).iter().any(|t| t == "Shared links"));
        let (logo_path, label) = sidebar_toggle(&rt);
        assert_eq!(label, "Collapse sidebar");
        assert_eq!(
            rt.elements()
                .iter()
                .filter(|el| el.path.starts_with(&logo_path) && el.role == "icon")
                .count(),
            1,
            "the toggle carries the brand logo itself"
        );
        let wide = rt.presented("sidebar").expect("sidebar").0[2];
        let content = rt.presented("main").expect("main").0[2];
        let (x, y) = rt.find("sidebar-toggle").expect("collapse toggle");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        // A frame one second on settles the width transition in a single step.
        rt.frame(1.0);
        // Collapsed: labels gone, keys and accessible names kept, content wider.
        assert!(!visible_texts(&rt).iter().any(|t| t == "Shared links"));
        for page in Page::ALL {
            assert!(
                rt.find(&format!("nav-{}", page.name())).is_some(),
                "missing nav-{}",
                page.name()
            );
        }
        // The same logo, now the only thing in the rail: it stays and relabels itself.
        assert_eq!(sidebar_toggle(&rt).1, "Expand sidebar");
        let rail = rt.presented("sidebar").expect("sidebar").0[2];
        assert!(rail < wide / 2.0, "rail {rail} is not narrow");
        assert!(
            rt.presented("main").expect("main").0[2] > content,
            "content did not take the reclaimed width"
        );
        assert_eq!(
            rt.elements()
                .iter()
                .find(|el| el.key.as_deref() == Some("nav-Overview"))
                .and_then(|el| el.label.clone())
                .as_deref(),
            Some("Overview")
        );
        let (x, y) = rt.find("sidebar-toggle").expect("expand toggle");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(3.0);
        assert!(visible_texts(&rt).iter().any(|t| t == "Shared links"));
        assert_eq!(sidebar_toggle(&rt).1, "Collapse sidebar");
        assert_eq!(rt.presented("sidebar").expect("sidebar").0[2], wide);
    }

    #[test]
    fn narrow_window_folds_the_sidebar_to_the_rail_and_a_manual_toggle_still_works() {
        let mut ui = Ui::init();
        qa_overview(&mut ui);
        let mut rt = Runtime::new(ui, view, (760.0, 510.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(!texts(&rt).iter().any(|t| t == "Shared links"));
        assert!(rt.find("nav-Shared links").is_some());
        assert_eq!(sidebar_toggle(&rt).1, "Expand sidebar");
        // Unfolding a narrow window is a deliberate choice, not a lost state.
        let (x, y) = rt.find("sidebar-toggle").expect("expand toggle");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(texts(&rt).iter().any(|t| t == "Shared links"));
        assert_eq!(sidebar_toggle(&rt).1, "Collapse sidebar");
    }

    #[test]
    fn cancelled_transfers_are_not_mislabelled_as_failed() {
        let t = bridge::Transfer {
            state: "cancelled".into(),
            terminal: true,
            ..Default::default()
        };
        assert!(TransferFilter::All.accepts(&t));
        assert!(!TransferFilter::Failed.accepts(&t));
        assert!(!TransferFilter::Active.accepts(&t));
        assert_eq!(file_glyph("PHOTO.JPG").name, icons::FILE_IMAGE.name);
        assert_eq!(file_glyph("song.mp3").name, icons::FILE_AUDIO.name);
    }

    #[test]
    fn phase4_surfaces_render_battery_palette_shelf_and_timeline() {
        let mut ui = Ui::init();
        qa_overview(&mut ui);
        let mut rt = Runtime::new(ui, view, (1120.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("phone-battery").is_some());
        assert!(rt.find("connection-ring").is_some());

        let (px, py) = rt.find("header-palette").expect("palette button");
        rt.pointer_down(px, py);
        rt.pointer_up(px, py);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("command-palette").is_some());
        assert!(rt.find("header-shelf").is_none());

        let (tx, ty) = rt.find("nav-Clipboard").expect("clipboard nav");
        rt.pointer_down(tx, ty);
        rt.pointer_up(tx, ty);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("clipboard").is_some());
    }

    #[test]
    fn phase5_extensions_page_renders_elevated_capabilities_and_addons() {
        for size in [(760.0, 510.0), (1020.0, 605.0)] {
            let mut ui = Ui::init();
            qa_extensions(&mut ui);
            let mut rt = Runtime::new(ui, view, size, Env::new(true, 1.0));
            rt.frame(0.0);
            for key in [
                "extensions",
                "extensions-elevated",
                "elevated-grant",
                "elevated-refresh",
                "elevated-wireless-toggle",
                "extensions-plugins",
            ] {
                assert!(rt.find(key).is_some(), "missing visible {key} at {size:?}");
            }
            let all_texts = texts(&rt);
            for forbidden in [
                "ALPN",
                r"\.pipe",
                "AppOp",
                "clipboard.text",
                "sidecar",
                "0 MB",
            ] {
                assert!(
                    !all_texts.iter().any(|t| t.contains(forbidden)),
                    "found technical plumbing string {forbidden:?} in Extensions UI"
                );
            }
            for key in [
                "plugin-row-audio-output",
                "extensions-capabilities",
                "pillar-clipboard",
            ] {
                let present = rt
                    .elements()
                    .iter()
                    .any(|el| el.key.as_deref() == Some(key));
                assert!(present, "missing tree element {key} at {size:?}");
            }
            let (wx, wy) = rt
                .find("elevated-wireless-toggle")
                .expect("wireless setup toggle");
            rt.pointer_down(wx, wy);
            rt.pointer_up(wx, wy);
            rt.frame(1.0 / 60.0);
            assert!(
                rt.find("wireless-endpoint-input").is_some(),
                "wireless input did not open at {size:?}"
            );
        }
        let mut overview_ui = Ui::init();
        qa_extensions(&mut overview_ui);
        overview_ui.page = Page::Overview;
        let mut rt = Runtime::new(overview_ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("phone-elevated").is_none());
        assert!(
            !texts(&rt)
                .iter()
                .any(|t| t.contains("End-to-end encrypted"))
        );
        let (nx, ny) = rt.find("nav-Extensions").expect("extensions nav");
        rt.pointer_down(nx, ny);
        rt.pointer_up(nx, ny);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.page, Page::Extensions);
    }

    #[test]
    fn studio_tabs_phone_hub_and_audio_output_render_cleanly() {
        let mut ui = Ui::init();
        qa_extensions(&mut ui);
        let mut rt = Runtime::new(ui, view, (1060.0, 820.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("studio-panel-audio").is_some());
        assert!(rt.find("studio-audio-start").is_some());

        for (tab_key, panel_key) in [
            ("studio-tab-camera", "studio-panel-camera"),
            ("studio-tab-input", "studio-panel-input"),
            ("studio-tab-messages", "studio-panel-messages"),
            ("studio-tab-storage", "extensions-remote-storage"),
        ] {
            let (tx, ty) = rt.find(tab_key).expect(tab_key);
            rt.pointer_down(tx, ty);
            rt.pointer_up(tx, ty);
            rt.frame(1.0 / 60.0);
            assert!(
                rt.elements()
                    .iter()
                    .any(|el| el.key.as_deref() == Some(panel_key)),
                "missing studio panel {panel_key}"
            );
        }

        let mut ov = Ui::init();
        qa_extensions(&mut ov);
        ov.page = Page::Overview;
        let mut ov_rt = Runtime::new(ov, view, (1060.0, 900.0), Env::new(true, 1.0));
        ov_rt.frame(0.0);
        assert!(
            ov_rt
                .elements()
                .iter()
                .any(|el| el.key.as_deref() == Some("overview-phone-hub"))
        );
    }

    #[test]
    fn settings_focusing_inputs_never_triggers_false_unsaved_changes() {
        let mut ui = Ui::init();
        qa_settings(&mut ui);
        ui.relays.replace_text(ui.snap.settings.relays.join("\n"));
        let mut rt = Runtime::new(ui, view, (1020.0, 820.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(!rt.state.has_unsaved_settings());
        assert!(!texts(&rt).iter().any(|t| t == "You have unsaved changes"));

        // Focusing the retention textbox without editing must not mark settings dirty.
        let (rx, ry) = rt
            .find("notification-retention-days")
            .expect("retention input");
        rt.pointer_down(rx, ry);
        rt.pointer_up(rx, ry);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.has_unsaved_settings());
        assert!(!texts(&rt).iter().any(|t| t == "You have unsaved changes"));

        // Actually modifying a value shows unsaved state, and discarding clears it.
        rt.state
            .receive_dir
            .replace_text(r"D:\ConduitTestReceiveDir");
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        assert!(rt.state.has_unsaved_settings());
        assert!(texts(&rt).iter().any(|t| t == "You have unsaved changes"));

        rt.state.discard_settings_changes();
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.has_unsaved_settings());
        assert!(!texts(&rt).iter().any(|t| t == "You have unsaved changes"));
    }

    #[test]
    fn extensions_expose_explicit_toggle_switches_per_addon() {
        let mut ui = Ui::init();
        qa_extensions(&mut ui);
        let mut rt = Runtime::new(ui, view, (1060.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for key in [
            "studio-plugin-toggle-audio-output",
            "plugin-toggle-audio-output",
            "plugin-toggle-virtual-webcam",
            "plugin-toggle-telephony-sms",
            "plugin-toggle-remote-input",
            "plugin-toggle-cloud-files",
        ] {
            assert!(
                rt.elements()
                    .iter()
                    .any(|el| el.key.as_deref() == Some(key)),
                "missing extension toggle {key}"
            );
        }
    }

    #[test]
    fn overview_wallpaper_preview_uses_smartphone_portrait_ratio_and_pages_expose_scrollbars() {
        let mut ui = Ui::init();
        qa_overview(&mut ui);
        let mut rt = Runtime::new(ui, view, (1020.0, 605.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let phone = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("phone-placeholder"))
            .expect("phone placeholder");
        assert_eq!((phone.rect[2], phone.rect[3]), (44.0, 96.0));
        assert!(phone.rect[3] / phone.rect[2] > 2.0);

        for page in [Page::Notifications, Page::Transfers, Page::Clipboard] {
            let mut p_ui = Ui::init();
            qa_notifications(&mut p_ui);
            for idx in 0..16 {
                p_ui.snap.notifications.push(bridge::Notification {
                    id: format!("n-{idx}"),
                    key: format!("n-{idx}"),
                    timestamp_ms: 1_793_888_400_000 + idx as u64,
                    package: "example.messages".into(),
                    app: "Messages".into(),
                    title: format!("Message {idx}"),
                    body: "Overflowing item for fast scrollbar drag testing.".into(),
                });
                p_ui.snap.transfers.push(bridge::Transfer {
                    id: format!("{idx:08x}"),
                    name: format!("Archive-{idx}.zip"),
                    direction: "inbound".into(),
                    bytes: 1024,
                    total: 1024,
                    state: "completed".into(),
                    terminal: true,
                    ..Default::default()
                });
                p_ui.snap.clipboard.push(bridge::ClipboardItem {
                    id: format!("c-{idx}"),
                    timestamp_ms: 1_793_888_400_000 + idx as u64,
                    direction: "in".into(),
                    peer_name: "Phone".into(),
                    kind: "text".into(),
                    bytes: 42,
                    preview: format!("Clipboard snippet {idx} for scrolling test"),
                    text: format!("Clipboard snippet {idx} for scrolling test"),
                });
            }
            p_ui.page = page;
            let mut p_rt = Runtime::new(p_ui, view, (1020.0, 605.0), Env::new(true, 1.0));
            p_rt.frame(0.0);
            p_rt.frame(1.0 / 60.0);
            let thumb_key = format!("page-scroll-{}-scrollbar-thumb", page.name());
            let track_key = format!("page-scroll-{}-scrollbar", page.name());
            let track = p_rt
                .elements()
                .into_iter()
                .find(|el| el.key.as_deref() == Some(track_key.as_str()))
                .expect(&track_key);
            let thumb = p_rt
                .elements()
                .into_iter()
                .find(|el| el.key.as_deref() == Some(thumb_key.as_str()))
                .expect(&thumb_key);
            assert!(thumb.rect[3] >= 30.0 && thumb.rect[3] < track.rect[3]);
            let x = track.rect[0] + track.rect[2] * 0.5;
            let y_start = thumb.rect[1] + (thumb.rect[3] * 0.5).min(12.0);
            let y_bottom = track.rect[1] + track.rect[3] - 4.0;
            p_rt.pointer_down(x, y_start);
            p_rt.pointer_move(x, y_bottom);
            p_rt.pointer_up(x, y_bottom);
            p_rt.frame(1.0 / 60.0);
            p_rt.frame(1.0 / 60.0);
            let moved_thumb = p_rt
                .elements()
                .into_iter()
                .find(|el| el.key.as_deref() == Some(thumb_key.as_str()))
                .expect(&thumb_key);
            assert!(moved_thumb.rect[1] > thumb.rect[1] + 50.0);
        }
    }

    #[test]
    fn settings_exposes_custom_relay_and_bilingual_labels() {
        let mut ui = Ui::init();
        ui.page = Page::Settings;
        ui.relay_mode = "custom".into();
        ui.relays.replace_text("relay.example.com:41113");
        assert!(ui.has_unsaved_settings());
        assert_eq!(
            ui.parsed_relays(),
            vec!["relay.example.com:41113".to_owned()]
        );

        let mut rt = Runtime::new(ui, view, (1020.0, 820.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let keys: Vec<String> = rt.elements().into_iter().filter_map(|el| el.key).collect();
        assert!(keys.iter().any(|k| k == "relay-default"));
        assert!(keys.iter().any(|k| k == "relay-custom"));
        assert!(keys.iter().any(|k| k == "relay-off"));
        assert!(keys.iter().any(|k| k == "language-system"));
        assert!(keys.iter().any(|k| k == "language-en"));
        assert!(keys.iter().any(|k| k == "language-zh"));

        let mut zh_ui = Ui::init();
        zh_ui.page = Page::Settings;
        zh_ui.language = "zh".into();
        zh_ui.lang = i18n::Lang::Zh;
        let mut zh_rt = Runtime::new(zh_ui, view, (1020.0, 820.0), Env::new(true, 1.0));
        zh_rt.frame(0.0);
        assert_eq!(i18n::active_lang(), i18n::Lang::Zh);
        assert_eq!(i18n::translate_active("Relay servers"), "中继服务器");
        i18n::set_active_lang(i18n::Lang::En);
    }
}
