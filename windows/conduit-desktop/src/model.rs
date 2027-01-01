//! Pure application state, actions, filtering, settings dirty-state guard, and QA scenes.

use crate::bridge::{self, Snapshot};
use crate::i18n::{self, Lang};
use crate::notices::Notice;
use crate::surfaces::{ClipboardFilter, PaletteAction};
use crate::text_input::TextInput;
use crate::window_material::Material;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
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
    #[allow(dead_code)]
    pub const ALL: [Self; 9] = [
        Self::Overview,
        Self::Transfers,
        Self::Notifications,
        Self::Links,
        Self::Clipboard,
        Self::Extensions,
        Self::Pairing,
        Self::Settings,
        Self::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Transfers => "Transfers",
            Self::Notifications => "Notifications",
            Self::Links => "Links",
            Self::Clipboard => "Clipboard",
            Self::Extensions => "Extensions",
            Self::Pairing => "Pairing",
            Self::Settings => "Settings",
            Self::About => "About",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "overview" => Some(Self::Overview),
            "transfers" => Some(Self::Transfers),
            "notifications" => Some(Self::Notifications),
            "links" => Some(Self::Links),
            "clipboard" => Some(Self::Clipboard),
            "extensions" => Some(Self::Extensions),
            "pairing" => Some(Self::Pairing),
            "settings" => Some(Self::Settings),
            "about" => Some(Self::About),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransferFilter {
    #[default]
    All,
    Active,
    Received,
    Sent,
    Failed,
}

impl TransferFilter {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Active,
        Self::Received,
        Self::Sent,
        Self::Failed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Active => "Active",
            Self::Received => "Received",
            Self::Sent => "Sent",
            Self::Failed => "Failed",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StudioTab {
    #[default]
    Audio,
    Control,
    Camera,
    Messages,
    Storage,
    Elevated,
}

impl StudioTab {
    pub const ALL: [Self; 6] = [
        Self::Audio,
        Self::Control,
        Self::Camera,
        Self::Messages,
        Self::Storage,
        Self::Elevated,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Audio => "Audio Output",
            Self::Control => "Control & Media",
            Self::Camera => "Camera & Snap",
            Self::Messages => "SMS & Calls",
            Self::Storage => "Phone Storage",
            Self::Elevated => "Enhanced Access",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "audio" => Some(Self::Audio),
            "input" | "control" => Some(Self::Control),
            "camera" => Some(Self::Camera),
            "messages" => Some(Self::Messages),
            "storage" => Some(Self::Storage),
            "elevated" => Some(Self::Elevated),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldId {
    TransferSearch,
    NotificationSearch,
    ClipboardSearch,
    ShareLink,
    Relays,
    NotificationRetention,
    ManualProxy,
    ReceiveDir,
    PaletteQuery,
    RenamePeer,
    WirelessEndpoint,
    WirelessCode,
    DialNumber,
    SmsBody,
    PhoneType,
    NotifReply,
    NewFolder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmKind {
    ClearTransfers,
    ClearNotifications,
    ClearLinks,
    ClearClipboard,
    UnpairPeer(String, String),
    RekeyIdentity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Noop,
    CaptionMinimize,
    CaptionMaximize,
    CaptionClose,
    ToggleSidebar,
    OpenPalette,
    ClosePalette,
    PaletteSelect(PaletteAction),
    Nav(Page),
    SelectPeer(String),
    RefreshSnapshot,
    DismissNotice,
    ConfirmAccept,
    ConfirmCancel,
    RequestConfirm(ConfirmKind),
    // Overview & Connection
    SendFile,
    SendFolder,
    OpenReceivedFolder,
    OpenDataFolder,
    ToggleConnection,
    ReconnectPeer(Option<String>),
    RingPhone(Option<String>, bool),
    // Transfers
    SetTransferFilter(TransferFilter),
    PauseTransfer(String),
    ResumeTransfer(String),
    CancelTransfer(String),
    OpenReceivedFile(String),
    RevealReceivedFile(String),
    ClearOfflineQueue,
    RemoveOfflineItem(String),
    SendLocalSendFile(String),
    // Notifications
    ToggleGroupNotifications,
    ToggleNotificationAppCollapse(String),
    ToggleExpandNotification(String),
    CopyOtp(String),
    MuteNotificationApp(String, bool),
    DismissNotification(String),
    UndoNotifications,
    StartReplyNotification(String),
    SendNotificationReply(String),
    // Links
    SubmitShareLink,
    OpenExternal(String),
    CopyText(String),
    // Clipboard
    SetClipboardFilter(ClipboardFilter),
    RemoveClipboardItem(String),
    // Extensions & Studio
    TogglePlugin(String, bool),
    SetStudioTab(StudioTab),
    AudioStart,
    AudioStop,
    MediaCommand(&'static str),
    SnapPhoto,
    PhoneScreenshot,
    ToggleTorch,
    SendPhoneType,
    DialPhone,
    SendSms,
    StorageList(String),
    StorageUp,
    StoragePull(String),
    StorageCreateFolder,
    GrantElevated,
    ToggleWirelessAdb,
    WirelessAdbPair,
    WirelessAdbConnect,
    // Pairing & USB
    StartPairing,
    StopPairing,
    StartRenamePeer(String, String),
    CommitRenamePeer,
    CancelRenamePeer,
    UsbRefresh,
    UsbSetup,
    UsbClear,
    // Settings
    SetTheme(String),
    SetMaterial(Material),
    SetTransparency(u8),
    SetLanguage(String),
    ToggleAutostart,
    ToggleExplorer,
    ToggleTrayIcon,
    ToggleAutoCopyOtp,
    ToggleClipboardFiles,
    ToggleImagePreviewToasts,
    ToggleLocalSend,
    BrowseReceiveDir,
    SetRelayMode(String),
    SetProxyMode(String),
    SaveSettings,
    ResetSettings,
    RunDoctor,
    CheckUpdates,
    // Text input focus
    FocusField(FieldId),
    // Call actions
    AnswerCall,
    RejectCall,
}

pub struct Model {
    pub page: Page,
    pub sidebar_collapsed: Option<bool>,
    pub snap: Snapshot,
    pub appearance: String,
    pub language: String,
    pub lang: Lang,
    pub material: Material,
    pub backdrop_active: bool,
    pub transparency: u8,
    pub scroll_y: f32,
    pub scroll_target_y: f32,
    pub max_scroll: f32,
    // Transfer & filter state
    pub transfer_filter: TransferFilter,
    pub transfer_search: TextInput,
    // Notification state
    pub notification_search: TextInput,
    pub group_notifications_by_app: bool,
    pub collapsed_notification_apps: BTreeSet<String>,
    pub expanded_notification: Option<String>,
    pub replying_notification: Option<String>,
    pub notif_reply_input: TextInput,
    pub can_undo_notifications: bool,
    // Links & Clipboard
    pub share_link: TextInput,
    pub clipboard_filter: ClipboardFilter,
    pub clipboard_search: TextInput,
    // Extensions & Studio
    pub studio_tab: StudioTab,
    pub phone_type_input: TextInput,
    pub dial_number: TextInput,
    pub sms_body: TextInput,
    pub new_folder_input: TextInput,
    pub wireless_open: bool,
    pub wireless_endpoint: TextInput,
    pub wireless_code: TextInput,
    // Pairing
    pub renaming_peer: Option<String>,
    pub rename_input: TextInput,
    pub ringing_peers: BTreeMap<String, Instant>,
    // Settings form fields (protected from background refresh overwrite!)
    pub relays: TextInput,
    pub relay_mode: String,
    pub notification_retention: TextInput,
    pub manual_proxy: TextInput,
    pub receive_dir: TextInput,
    pub proxy_mode: String,
    pub tray_icon: bool,
    pub auto_copy_otp: bool,
    pub clipboard_files: bool,
    pub image_preview_toasts: bool,
    pub localsend_enabled: bool,
    pub autostart: bool,
    pub explorer: bool,
    pub settings_dirty: bool,
    pub doctor_open: bool,
    // Overlays & status
    pub palette_open: bool,
    pub palette_query: TextInput,
    pub palette_index: usize,
    pub confirm: Option<ConfirmKind>,
    pub notice: Option<Notice>,
    pub notice_generation: u64,
    pub pending_reconnect: Option<(String, String, bool, Instant)>,
    #[allow(dead_code)]
    pub busy: bool,
    pub last_window_w: f32,
    pub drop_over: bool,
    pub focused: Option<FieldId>,
}

impl Model {
    pub fn init(initial_notice: Option<String>) -> Self {
        let snap = bridge::snapshot();
        let pref_lang = bridge::language_preference();
        let lang = i18n::resolve_lang(&pref_lang);
        i18n::set_active_lang(lang);
        let appearance = bridge::theme_preference();
        let material = bridge::material_preference();
        let transparency = bridge::transparency_preference();
        let notice = initial_notice.map(Notice::error);
        let start_page = if notice.is_some() {
            Page::Transfers
        } else {
            Page::Overview
        };
        let mut model = Self {
            page: start_page,
            sidebar_collapsed: None,
            relays: TextInput::new(snap.settings.relays.join(", ")),
            relay_mode: snap.settings.relay_mode.clone(),
            notification_retention: TextInput::new(
                snap.settings.notification_retention_days.to_string(),
            ),
            manual_proxy: TextInput::new(snap.settings.manual_proxy.clone()),
            receive_dir: TextInput::new(snap.settings.receive_dir.clone()),
            proxy_mode: snap.settings.proxy_mode.clone(),
            tray_icon: snap.settings.tray_icon,
            auto_copy_otp: snap.settings.auto_copy_otp,
            clipboard_files: snap.settings.clipboard_files,
            image_preview_toasts: snap.settings.image_preview_toasts,
            localsend_enabled: snap.settings.localsend_enabled,
            autostart: snap.settings.autostart,
            explorer: snap.settings.explorer,
            settings_dirty: false,
            snap,
            appearance,
            language: pref_lang,
            lang,
            material,
            backdrop_active: false,
            transparency,
            scroll_y: 0.0,
            scroll_target_y: 0.0,
            max_scroll: 0.0,
            transfer_filter: TransferFilter::All,
            transfer_search: TextInput::new(""),
            notification_search: TextInput::new(""),
            group_notifications_by_app: false,
            collapsed_notification_apps: BTreeSet::new(),
            expanded_notification: None,
            replying_notification: None,
            notif_reply_input: TextInput::new(""),
            can_undo_notifications: false,
            share_link: TextInput::new(""),
            clipboard_filter: ClipboardFilter::All,
            clipboard_search: TextInput::new(""),
            studio_tab: StudioTab::Audio,
            phone_type_input: TextInput::new(""),
            dial_number: TextInput::new(""),
            sms_body: TextInput::new(""),
            new_folder_input: TextInput::new(""),
            wireless_open: false,
            wireless_endpoint: TextInput::new(""),
            wireless_code: TextInput::new(""),
            renaming_peer: None,
            rename_input: TextInput::new(""),
            ringing_peers: BTreeMap::new(),
            pending_reconnect: None,
            doctor_open: false,
            palette_open: false,
            palette_query: TextInput::new(""),
            palette_index: 0,
            confirm: None,
            notice,
            notice_generation: 0,
            busy: false,
            last_window_w: 1040.0,
            drop_over: false,
            focused: None,
        };
        model.recompute_settings_dirty();
        model
    }

    pub fn is_sidebar_collapsed(&self, window_w: f32) -> bool {
        self.sidebar_collapsed.unwrap_or(window_w < 840.0)
    }

    pub fn toggle_sidebar(&mut self, window_w: f32) {
        let currently = self.is_sidebar_collapsed(window_w);
        self.sidebar_collapsed = Some(!currently);
    }

    pub fn sync_settings_from_snap(&mut self) {
        let s = &self.snap.settings;
        self.relays.set_text(s.relays.join(", "));
        self.relay_mode = s.relay_mode.clone();
        self.notification_retention
            .set_text(s.notification_retention_days.to_string());
        self.manual_proxy.set_text(s.manual_proxy.clone());
        self.receive_dir.set_text(s.receive_dir.clone());
        self.proxy_mode = s.proxy_mode.clone();
        self.tray_icon = s.tray_icon;
        self.auto_copy_otp = s.auto_copy_otp;
        self.clipboard_files = s.clipboard_files;
        self.image_preview_toasts = s.image_preview_toasts;
        self.localsend_enabled = s.localsend_enabled;
        self.autostart = s.autostart;
        self.explorer = s.explorer;
        self.settings_dirty = false;
    }

    pub fn apply_snapshot(&mut self, next: Snapshot) {
        let settings_changed = self.snap.settings != next.settings;
        self.snap = next;
        if settings_changed && !self.settings_dirty {
            self.sync_settings_from_snap();
        }
        self.tick_pending_reconnect();
    }

    pub fn start_pending_reconnect(
        &mut self,
        peer_id: String,
        peer_name: String,
        is_desktop: bool,
    ) {
        self.pending_reconnect = Some((
            peer_id,
            peer_name,
            is_desktop,
            Instant::now() + Duration::from_secs(12),
        ));
    }

    pub fn tick_pending_reconnect(&mut self) -> bool {
        let Some((id, name, is_desktop, deadline)) = self.pending_reconnect.as_ref() else {
            return false;
        };
        let connected = self
            .snap
            .peers
            .iter()
            .any(|p| p.id == *id && p.state == "connected");
        if connected {
            let label = format!("{} · {}", name, crate::ui::t("Connected"));
            self.pending_reconnect = None;
            self.set_notice_info(label);
            return true;
        }
        if Instant::now() >= *deadline {
            let msg = if *is_desktop {
                format!(
                    "{} — {}",
                    name,
                    crate::ui::t("Still offline — retrying in background")
                )
            } else {
                format!(
                    "{} — {}",
                    name,
                    crate::ui::t("Still offline — open Conduit on the phone to reconnect")
                )
            };
            self.pending_reconnect = None;
            self.set_notice_error(msg);
            return true;
        }
        false
    }

    pub fn build_settings_draft(&self) -> bridge::Settings {
        let mut draft = self.snap.settings.clone();
        draft.relays = bridge::split_relays(&self.relays.value);
        draft.relay_mode = self.relay_mode.clone();
        draft.notification_retention_days = self
            .notification_retention
            .value
            .trim()
            .parse::<u32>()
            .unwrap_or(self.snap.settings.notification_retention_days)
            .clamp(1, 365);
        draft.manual_proxy = self.manual_proxy.value.trim().to_owned();
        draft.receive_dir = self.receive_dir.value.trim().to_owned();
        draft.proxy_mode = self.proxy_mode.clone();
        draft.tray_icon = self.tray_icon;
        draft.auto_copy_otp = self.auto_copy_otp;
        draft.clipboard_files = self.clipboard_files;
        draft.image_preview_toasts = self.image_preview_toasts;
        draft.localsend_enabled = self.localsend_enabled;
        draft.autostart = self.autostart;
        draft.explorer = self.explorer;
        draft
    }

    pub fn recompute_settings_dirty(&mut self) {
        let s = &self.snap.settings;
        let relays_same = bridge::split_relays(&self.relays.value) == s.relays;
        let retention_same = self.notification_retention.value.trim().parse::<u32>().ok()
            == Some(s.notification_retention_days);
        self.settings_dirty = !relays_same
            || self.relay_mode != s.relay_mode
            || !retention_same
            || self.manual_proxy.value.trim() != s.manual_proxy.trim()
            || self.receive_dir.value.trim() != s.receive_dir.trim()
            || self.proxy_mode != s.proxy_mode
            || self.tray_icon != s.tray_icon
            || self.auto_copy_otp != s.auto_copy_otp
            || self.clipboard_files != s.clipboard_files
            || self.image_preview_toasts != s.image_preview_toasts
            || self.localsend_enabled != s.localsend_enabled
            || self.autostart != s.autostart
            || self.explorer != s.explorer;
    }

    pub fn field_mut(&mut self, id: FieldId) -> &mut TextInput {
        match id {
            FieldId::TransferSearch => &mut self.transfer_search,
            FieldId::NotificationSearch => &mut self.notification_search,
            FieldId::ClipboardSearch => &mut self.clipboard_search,
            FieldId::ShareLink => &mut self.share_link,
            FieldId::Relays => &mut self.relays,
            FieldId::NotificationRetention => &mut self.notification_retention,
            FieldId::ManualProxy => &mut self.manual_proxy,
            FieldId::ReceiveDir => &mut self.receive_dir,
            FieldId::PaletteQuery => &mut self.palette_query,
            FieldId::RenamePeer => &mut self.rename_input,
            FieldId::WirelessEndpoint => &mut self.wireless_endpoint,
            FieldId::WirelessCode => &mut self.wireless_code,
            FieldId::DialNumber => &mut self.dial_number,
            FieldId::SmsBody => &mut self.sms_body,
            FieldId::PhoneType => &mut self.phone_type_input,
            FieldId::NotifReply => &mut self.notif_reply_input,
            FieldId::NewFolder => &mut self.new_folder_input,
        }
    }

    pub fn is_settings_field(id: FieldId) -> bool {
        matches!(
            id,
            FieldId::Relays
                | FieldId::NotificationRetention
                | FieldId::ManualProxy
                | FieldId::ReceiveDir
        )
    }

    pub fn set_notice_info(&mut self, msg: impl Into<String>) {
        self.notice_generation += 1;
        self.notice = Some(Notice::new(msg.into(), crate::notices::Kind::Success));
    }

    pub fn set_notice_error(&mut self, msg: impl Into<String>) {
        self.notice_generation += 1;
        self.notice = Some(Notice::error(msg.into()));
    }

    pub fn set_notice_progress(&mut self, msg: impl Into<String>) {
        self.notice_generation += 1;
        self.notice = Some(Notice::new(msg.into(), crate::notices::Kind::Progress));
    }

    pub fn selected_peer(&self) -> Option<&bridge::PeerDevice> {
        self.snap
            .peers
            .iter()
            .find(|p| p.selected)
            .or_else(|| self.snap.peers.first())
    }

    pub fn selected_peer_id(&self) -> Option<String> {
        self.selected_peer().map(|p| p.id.clone())
    }

    pub fn filtered_transfers(&self) -> Vec<&bridge::Transfer> {
        let q = self.transfer_search.value.trim().to_lowercase();
        self.snap
            .transfers
            .iter()
            .filter(|tr| match self.transfer_filter {
                TransferFilter::All => true,
                TransferFilter::Active => !tr.terminal,
                TransferFilter::Received => tr.direction == "recv" || tr.direction == "in",
                TransferFilter::Sent => tr.direction == "send" || tr.direction == "out",
                TransferFilter::Failed => tr.state == "failed" || tr.state == "canceled",
            })
            .filter(|tr| {
                q.is_empty()
                    || tr.name.to_lowercase().contains(&q)
                    || tr.detail.to_lowercase().contains(&q)
            })
            .collect()
    }

    #[allow(dead_code)]
    pub fn filtered_notifications(&self) -> Vec<&bridge::Notification> {
        let q = self.notification_search.value.trim().to_lowercase();
        self.snap
            .notifications
            .iter()
            .filter(|n| {
                q.is_empty()
                    || n.app.to_lowercase().contains(&q)
                    || n.title.to_lowercase().contains(&q)
                    || n.body.to_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn reset_scroll(&mut self) {
        self.scroll_y = 0.0;
        self.scroll_target_y = 0.0;
    }

    pub fn set_scroll_immediate(&mut self, y: f32) {
        let clamped = y.clamp(0.0, self.max_scroll.max(0.0));
        self.scroll_y = clamped;
        self.scroll_target_y = clamped;
    }

    pub fn clamp_scroll(&mut self) {
        let max = self.max_scroll.max(0.0);
        if self.scroll_y > max {
            self.scroll_y = max;
        }
        if self.scroll_target_y > max {
            self.scroll_target_y = max;
        }
    }

    /// Queue a mouse-wheel delta (in standard Win32 120-unit wheel ticks) for smooth scrolling.
    pub fn queue_wheel_scroll(&mut self, wheel_delta: f32, animating: bool) -> bool {
        if self.max_scroll <= 0.0 || wheel_delta == 0.0 {
            return false;
        }
        if !animating {
            self.scroll_target_y = self.scroll_y;
        }
        let step = -(wheel_delta / 120.0) * 96.0;
        let mut next = (self.scroll_target_y + step).clamp(0.0, self.max_scroll);
        if wheel_delta.abs() >= 120.0 {
            next = next.round().clamp(0.0, self.max_scroll);
        }
        let changed =
            (next - self.scroll_y).abs() > 0.1 || (next - self.scroll_target_y).abs() > 0.1;
        self.scroll_target_y = next;
        changed
    }

    /// Advance smooth scroll toward `scroll_target_y` using frame-rate-independent ease-out.
    pub fn step_smooth_scroll(&mut self, dt_secs: f32) -> bool {
        let max = self.max_scroll.max(0.0);
        self.scroll_target_y = self.scroll_target_y.clamp(0.0, max);
        let diff = self.scroll_target_y - self.scroll_y;
        if diff.abs() < 0.35 {
            self.scroll_y = self.scroll_target_y;
            return false;
        }
        let dt = dt_secs.clamp(0.004, 0.05);
        let alpha = 1.0 - (-18.0 * dt).exp();
        self.scroll_y = (self.scroll_y + diff * alpha).clamp(0.0, max);
        if (self.scroll_target_y - self.scroll_y).abs() < 0.35 {
            self.scroll_y = self.scroll_target_y;
            return false;
        }
        true
    }

    pub fn is_ringing(&self, peer_id: &str) -> bool {
        self.ringing_peers
            .get(peer_id)
            .is_some_and(|until| until > &Instant::now())
    }

    /// Populate deterministic QA scenes for automated visual & regression checks.
    pub fn apply_qa_scene(&mut self, scene: &str) {
        self.snap = qa_snapshot(scene != "offline");
        self.sync_settings_from_snap();
        self.palette_open = false;
        self.confirm = None;
        self.reset_scroll();
        match scene {
            "transfers" => self.page = Page::Transfers,
            "notifications" => self.page = Page::Notifications,
            "links" => self.page = Page::Links,
            "clipboard" => self.page = Page::Clipboard,
            "extensions" => self.page = Page::Extensions,
            "pairing" => self.page = Page::Pairing,
            "settings" => self.page = Page::Settings,
            "about" => self.page = Page::About,
            "palette" => {
                self.page = Page::Overview;
                self.palette_open = true;
            }
            _ => self.page = Page::Overview,
        }
    }
}

fn qa_snapshot(connected: bool) -> Snapshot {
    let mut snap = Snapshot::default();
    snap.daemon_available = true;
    snap.connection = bridge::Connection {
        state: if connected {
            "connected".into()
        } else {
            "offline".into()
        },
        route: if connected {
            "lan".into()
        } else {
            String::new()
        },
        relay: String::new(),
        device: "Pixel 9 Pro".into(),
        linked: connected,
        paused: false,
    };
    snap.pairing = bridge::Pairing {
        paired: true,
        device: "Pixel 9 Pro".into(),
        code: "482913".into(),
        active: true,
    };
    snap.battery = bridge::BatteryStatus {
        known: true,
        level: 84,
        charging: true,
        plugged: "ac".into(),
        temperature_tenths_c: 312,
        updated_at_ms: 1_766_100_000_000,
    };
    snap.peers = vec![
        bridge::PeerDevice {
            id: "peer-1".into(),
            name: "Pixel 9 Pro".into(),
            kind: "phone".into(),
            state: if connected {
                "connected".into()
            } else {
                "offline".into()
            },
            route: if connected {
                "lan".into()
            } else {
                String::new()
            },
            relay: String::new(),
            enabled: true,
            selected: true,
            phone_route: "lan".into(),
            notifications_muted: false,
        },
        bridge::PeerDevice {
            id: "peer-2".into(),
            name: "OnePlus 12".into(),
            kind: "phone".into(),
            state: "connected".into(),
            route: "lan".into(),
            relay: String::new(),
            enabled: true,
            selected: false,
            phone_route: "lan".into(),
            notifications_muted: false,
        },
    ];
    snap.transfers = vec![
        bridge::Transfer {
            id: "tr-1".into(),
            name: "Vacation_4K_Clip.mp4".into(),
            direction: "recv".into(),
            bytes: 84_000_000,
            total: 128_000_000,
            state: "active".into(),
            detail: "42.5 MB/s · LAN".into(),
            terminal: false,
        },
        bridge::Transfer {
            id: "tr-2".into(),
            name: "Design_System_Spec.pdf".into(),
            direction: "send".into(),
            bytes: 4_820_000,
            total: 4_820_000,
            state: "done".into(),
            detail: "Completed".into(),
            terminal: true,
        },
    ];
    snap.notifications = vec![
        bridge::Notification {
            id: "n-1".into(),
            key: "k-1".into(),
            timestamp_ms: 1_766_100_000_000,
            package: "com.google.android.apps.messaging".into(),
            app: "Messages".into(),
            title: "Security verification".into(),
            body: "Your Conduit verification code is 482910. Valid for 5 minutes.".into(),
        },
        bridge::Notification {
            id: "n-2".into(),
            key: "k-2".into(),
            timestamp_ms: 1_766_099_400_000,
            package: "com.tencent.mm".into(),
            app: "WeChat".into(),
            title: "Alex".into(),
            body: "晚上七点老地方见，我把文件发你手机了".into(),
        },
    ];
    snap.links = vec![bridge::SharedLink {
        id: "l-1".into(),
        timestamp_ms: 1_766_100_000_000,
        title: "Fluent 2 Design System".into(),
        url: "https://fluent2.microsoft.design/".into(),
        source: "Pixel 9 Pro".into(),
    }];
    snap.clipboard = vec![
        bridge::ClipboardItem {
            id: "c-1".into(),
            timestamp_ms: 1_766_100_000_000,
            direction: "recv".into(),
            peer_name: "Pixel 9 Pro".into(),
            kind: "text".into(),
            bytes: 48,
            preview: "https://github.com/nonlog/Conduit/releases".into(),
            text: "https://github.com/nonlog/Conduit/releases".into(),
        },
        bridge::ClipboardItem {
            id: "c-2".into(),
            timestamp_ms: 1_766_099_100_000,
            direction: "send".into(),
            peer_name: "This PC".into(),
            kind: "text".into(),
            bytes: 36,
            preview: "直接走 Direct2D 原生渲染，冷启动 150ms".into(),
            text: "直接走 Direct2D 原生渲染，冷启动 150ms".into(),
        },
    ];
    snap.plugins = bridge::default_plugin_slots();
    snap.capabilities = bridge::default_capabilities();
    snap.settings = bridge::Settings {
        relays: Vec::new(),
        relay_mode: "auto".into(),
        effective_relays: Vec::new(),
        relays_source: "default".into(),
        notification_retention_days: 30,
        proxy_mode: "system".into(),
        manual_proxy: String::new(),
        receive_dir: r"C:\Users\Demo\Downloads\Conduit".into(),
        tray_icon: true,
        auto_copy_otp: true,
        clipboard_files: true,
        image_preview_toasts: true,
        localsend_enabled: true,
        autostart: true,
        explorer: true,
    };
    snap.usb_adb = bridge::UsbAdbStatus {
        adb_found: true,
        device_count: 1,
        active_serial: "QA123456".into(),
        active_model: "Pixel 9 Pro".into(),
        reverse_active: true,
        port: 1716,
        summary: "USB tunnel active on port 1716".into(),
    };
    snap.elevated = bridge::ElevatedStatus {
        adb_found: true,
        target_serial: "QA123456".into(),
        target_model: "Pixel 9 Pro".into(),
        mode: "adb".into(),
        sensitive_notifications: true,
        background_clipboard: true,
        accessibility_enabled: false,
        doze_whitelisted: true,
        shizuku_installed: true,
        summary: "Enhanced access active via USB".into(),
    };
    snap
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_focusing_inputs_never_triggers_false_unsaved_changes() {
        let mut model = Model::init(None);
        model.apply_qa_scene("settings");
        assert!(!model.settings_dirty);
        model.focused = Some(FieldId::Relays);
        model.recompute_settings_dirty();
        assert!(!model.settings_dirty);
        model.focused = Some(FieldId::NotificationRetention);
        model.recompute_settings_dirty();
        assert!(!model.settings_dirty);
    }

    #[test]
    fn settings_edit_does_not_get_replaced_on_notification_updates() {
        let mut model = Model::init(None);
        model.apply_qa_scene("settings");
        model.relays.set_text("https://relay.example.org");
        model.recompute_settings_dirty();
        assert!(model.settings_dirty);
        let mut next = model.snap.clone();
        next.notifications.push(bridge::Notification {
            id: "n-new".into(),
            key: "k-new".into(),
            timestamp_ms: 1_766_100_500_000,
            package: "com.example".into(),
            app: "Mail".into(),
            title: "Hello".into(),
            body: "Update".into(),
        });
        model.apply_snapshot(next);
        assert_eq!(model.relays.value, "https://relay.example.org");
        assert!(model.settings_dirty);
    }

    #[test]
    fn sidebar_toggle_swaps_between_labels_and_icon_rail() {
        let mut model = Model::init(None);
        assert!(!model.is_sidebar_collapsed(1040.0));
        model.toggle_sidebar(1040.0);
        assert!(model.is_sidebar_collapsed(1040.0));
        model.toggle_sidebar(1040.0);
        assert!(!model.is_sidebar_collapsed(1040.0));
    }

    #[test]
    fn smooth_wheel_scroll_converges_monotonically_without_overshoot() {
        let mut model = Model::init(None);
        model.max_scroll = 500.0;
        assert!(model.queue_wheel_scroll(-120.0, false));
        assert_eq!(model.scroll_target_y, 96.0);
        assert!(model.queue_wheel_scroll(-120.0, true));
        assert_eq!(model.scroll_target_y, 192.0);
        let mut prev = 0.0;
        let mut steps = 0;
        while model.step_smooth_scroll(0.016) {
            assert!(model.scroll_y >= prev);
            assert!(model.scroll_y <= 192.0);
            prev = model.scroll_y;
            steps += 1;
            assert!(steps < 120);
        }
        assert_eq!(model.scroll_y, 192.0);
        assert!(steps >= 6);
        model.reset_scroll();
        assert_eq!(model.scroll_y, 0.0);
        assert_eq!(model.scroll_target_y, 0.0);
    }

    #[test]
    fn pending_reconnect_only_reports_success_when_peer_connects() {
        let mut model = Model::init(None);
        model.snap.peers = vec![bridge::PeerDevice {
            id: "p1".into(),
            name: "OnePlus 12".into(),
            kind: "phone".into(),
            state: "offline".into(),
            route: String::new(),
            relay: String::new(),
            enabled: true,
            selected: true,
            phone_route: String::new(),
            notifications_muted: false,
        }];
        model.start_pending_reconnect("p1".into(), "OnePlus 12".into(), false);
        assert!(!model.tick_pending_reconnect());
        assert!(model.pending_reconnect.is_some());

        model.snap.peers[0].state = "connected".into();
        assert!(model.tick_pending_reconnect());
        assert!(model.pending_reconnect.is_none());
        assert_eq!(
            model.notice.as_ref().map(|n| n.kind),
            Some(crate::notices::Kind::Success)
        );

        model.snap.peers[0].state = "offline".into();
        model.pending_reconnect = Some((
            "p1".into(),
            "OnePlus 12".into(),
            false,
            Instant::now() - Duration::from_secs(1),
        ));
        assert!(model.tick_pending_reconnect());
        assert!(model.pending_reconnect.is_none());
        assert_eq!(
            model.notice.as_ref().map(|n| n.kind),
            Some(crate::notices::Kind::Error)
        );
    }
}
