//! Boundary between a short-lived native UI and the already-resident Conduit daemon.
//! Never opens identity.bin for writing, never implements Noise or a second transport.

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

// Used only before the resident daemon publishes effective-settings.txt. A
// missing override must never be confused with the explicit `relays=` off switch.
pub const DEFAULT_RELAYS: &str = match option_env!("CONDUIT_DEFAULT_RELAYS") {
    Some(value) => value,
    None => "",
};
pub const DEFAULT_RETENTION_DAYS: u32 = 30;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Connection {
    pub state: String,
    pub route: String,
    pub relay: String,
    pub device: String,
    pub linked: bool,
    pub paused: bool,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Pairing {
    pub paired: bool,
    pub device: String,
    pub code: String,
    pub active: bool,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Settings {
    pub relays: Vec<String>,
    pub relay_mode: String,
    pub effective_relays: Vec<String>,
    pub relays_source: String,
    pub notification_retention_days: u32,
    pub proxy_mode: String,
    pub manual_proxy: String,
    pub receive_dir: String,
    pub tray_icon: bool,
    pub auto_copy_otp: bool,
    pub clipboard_files: bool,
    pub image_preview_toasts: bool,
    pub localsend_enabled: bool,
    pub autostart: bool,
    pub explorer: bool,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Notification {
    pub id: String,
    pub key: String,
    pub timestamp_ms: u64,
    pub package: String,
    pub app: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct ClipboardItem {
    pub id: String,
    pub timestamp_ms: u64,
    pub direction: String,
    pub peer_name: String,
    pub kind: String,
    pub bytes: usize,
    pub preview: String,
    pub text: String,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct SharedLink {
    pub id: String,
    pub timestamp_ms: u64,
    pub title: String,
    pub url: String,
    pub source: String,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Transfer {
    pub id: String,
    pub name: String,
    pub direction: String,
    pub bytes: u64,
    pub total: u64,
    pub state: String,
    pub detail: String,
    pub terminal: bool,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct PeerDevice {
    pub id: String,
    pub name: String,
    /// `phone` or `desktop`.
    pub kind: String,
    /// `connected`, `connecting`, `paused` or `offline`.
    pub state: String,
    /// `lan`, `relay` or empty while disconnected.
    pub route: String,
    pub relay: String,
    pub enabled: bool,
    pub selected: bool,
    /// The route the paired phone last reported for this device.
    pub phone_route: String,
    pub notifications_muted: bool,
}

impl PeerDevice {
    pub fn is_desktop(&self) -> bool {
        self.kind.eq_ignore_ascii_case("desktop")
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct OfflineQueueItem {
    pub id: String,
    pub kind: String,
    pub peer_id: String,
    pub label: String,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct LocalSendPeer {
    pub fingerprint: String,
    pub alias: String,
    pub ip: String,
    pub port: u16,
    pub protocol: String,
    pub device_model: String,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct DoctorCheck {
    pub id: String,
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub hint: String,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct UsbAdbStatus {
    pub adb_found: bool,
    pub device_count: usize,
    pub active_serial: String,
    pub active_model: String,
    pub reverse_active: bool,
    pub port: u16,
    pub summary: String,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct UpdateStatus {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub sha256: String,
    pub notes: String,
    pub source: String,
    pub error: String,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct BatteryStatus {
    pub known: bool,
    pub level: u32,
    pub charging: bool,
    pub plugged: String,
    pub temperature_tenths_c: i32,
    pub updated_at_ms: u64,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct ElevatedStatus {
    pub adb_found: bool,
    pub target_serial: String,
    pub target_model: String,
    pub mode: String,
    pub sensitive_notifications: bool,
    pub background_clipboard: bool,
    pub accessibility_enabled: bool,
    pub doze_whitelisted: bool,
    pub shizuku_installed: bool,
    pub summary: String,
}

impl ElevatedStatus {
    pub fn is_active(&self) -> bool {
        !self.mode.is_empty() && self.mode != "none"
    }

    pub fn mode_label(&self) -> &'static str {
        match self.mode.as_str() {
            "adb" => "Enhanced · USB",
            "wireless_adb" => "Enhanced · Wi-Fi",
            "sui" => "Enhanced · Sui",
            "shizuku" => "Enhanced · Shizuku",
            "lsposed" => "Enhanced · System",
            _ => "Standard access",
        }
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct CapabilityItem {
    pub id: String,
    pub category: String,
    pub local_ready: bool,
    pub peer_ready: bool,
    pub title: String,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct PluginSlot {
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

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct RemoteFileEntry {
    pub is_dir: bool,
    pub name: String,
    pub size: u64,
    pub rel_path: String,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct RemoteStorageView {
    pub current_path: String,
    pub storage_granted: bool,
    pub loaded: bool,
    pub entries: Vec<RemoteFileEntry>,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct PhoneAppEntry {
    pub name: String,
    pub package: String,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct PhoneLiveState {
    pub known: bool,
    pub media_title: String,
    pub media_artist: String,
    pub media_app: String,
    pub media_playing: bool,
    pub torch_available: bool,
    pub torch_on: bool,
    pub ringer_mode: String,
    pub volume_pct: u32,
    pub call_state: String,
    pub call_label: String,
    pub sms_direct: bool,
    pub call_direct: bool,
    pub sms_status: String,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Snapshot {
    pub connection: Connection,
    pub pairing: Pairing,
    pub settings: Settings,
    pub notifications: Vec<Notification>,
    pub links: Vec<SharedLink>,
    pub clipboard: Vec<ClipboardItem>,
    pub transfers: Vec<Transfer>,
    pub offline_queue: Vec<OfflineQueueItem>,
    pub localsend_peers: Vec<LocalSendPeer>,
    pub doctor_checks: Vec<DoctorCheck>,
    pub usb_adb: UsbAdbStatus,
    pub update_status: UpdateStatus,
    pub battery: BatteryStatus,
    pub elevated: ElevatedStatus,
    pub capabilities: Vec<CapabilityItem>,
    pub plugins: Vec<PluginSlot>,
    pub remote_storage: RemoteStorageView,
    pub phone_apps: Vec<PhoneAppEntry>,
    pub phone_state: PhoneLiveState,
    pub peers: Vec<PeerDevice>,
    pub daemon_available: bool,
}

#[allow(dead_code)]
pub const OBSERVED_FILES: &[&str] = &[
    "status.txt",
    "config.txt",
    "pairing.txt",
    "peer.txt",
    "peer-name.txt",
    "peers.tsv",
    "paired-peers.tsv",
    "selected-peer.txt",
    "notifications.tsv",
    "shared-links.tsv",
    "clipboard-history.tsv",
    "transfers.tsv",
    "offline-queue.tsv",
    "localsend-peers.tsv",
    "doctor.tsv",
    "usb-adb.txt",
    "update-status.txt",
    "battery.txt",
    "elevated-status.txt",
    "plugins.tsv",
    "capabilities.tsv",
    "remote-files.tsv",
    "phone-apps.tsv",
    "phone-state.txt",
    "link-intent.txt",
    "effective-settings.txt",
];

pub fn wallpaper_bytes() -> Option<Vec<u8>> {
    read_jpeg_file(&data_dir().join("wallpaper.jpg"))
}

pub fn peer_wallpaper_name(peer_id: &str) -> String {
    Sha256::digest(peer_id.as_bytes())[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        + ".jpg"
}

pub fn peer_wallpaper_stamp(peer_id: &str) -> Option<IconStamp> {
    if peer_id.is_empty() || peer_id.len() > 256 {
        return None;
    }
    let metadata = fs::metadata(
        data_dir()
            .join("wallpapers")
            .join(peer_wallpaper_name(peer_id)),
    )
    .ok()?;
    (metadata.is_file() && metadata.len() > 0 && metadata.len() <= 1024 * 1024).then_some(
        IconStamp {
            size: metadata.len(),
            modified: metadata.modified().ok(),
        },
    )
}

pub fn peer_wallpaper_bytes(peer_id: &str) -> Option<Vec<u8>> {
    if peer_id.is_empty() || peer_id.len() > 256 {
        return None;
    }
    read_jpeg_file(
        &data_dir()
            .join("wallpapers")
            .join(peer_wallpaper_name(peer_id)),
    )
}

fn read_jpeg_file(path: &Path) -> Option<Vec<u8>> {
    let len = fs::metadata(path).ok()?.len();
    if len == 0 || len > 1024 * 1024 {
        return None;
    }
    let mut bytes = Vec::with_capacity(len as usize);
    File::open(path)
        .ok()?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= 1024 * 1024 && bytes.starts_with(&[0xff, 0xd8, 0xff])).then_some(bytes)
}

fn is_safe_clipboard_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn clipboard_thumb_stamp(id: &str) -> Option<IconStamp> {
    if !is_safe_clipboard_id(id) {
        return None;
    }
    let metadata = fs::metadata(
        data_dir()
            .join("clipboard-thumbs")
            .join(format!("{id}.jpg")),
    )
    .ok()?;
    (metadata.is_file() && metadata.len() > 0 && metadata.len() <= 64 * 1024).then_some(
        IconStamp {
            size: metadata.len(),
            modified: metadata.modified().ok(),
        },
    )
}

pub fn clipboard_thumb_bytes(id: &str) -> Option<Vec<u8>> {
    if !is_safe_clipboard_id(id) {
        return None;
    }
    let path = data_dir()
        .join("clipboard-thumbs")
        .join(format!("{id}.jpg"));
    let len = fs::metadata(&path).ok()?.len();
    if len == 0 || len > 64 * 1024 {
        return None;
    }
    let mut bytes = Vec::with_capacity(len as usize);
    File::open(&path)
        .ok()?
        .take(64 * 1024 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= 64 * 1024 && bytes.starts_with(&[0xff, 0xd8, 0xff])).then_some(bytes)
}

pub fn icon_cache_name(package: &str) -> String {
    // Match toast::digest: eight SHA-256 bytes, not the entire hash and never
    // the user-supplied package name used as a filesystem path.
    Sha256::digest(package.as_bytes())[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        + ".png"
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconStamp {
    pub size: u64,
    pub modified: Option<SystemTime>,
}

pub fn notification_icon_stamp(package: &str) -> Option<IconStamp> {
    if package.is_empty() || package.len() > 512 {
        return None;
    }
    let metadata = fs::metadata(data_dir().join("icons").join(icon_cache_name(package))).ok()?;
    (metadata.is_file() && (33..=256 * 1024).contains(&metadata.len())).then_some(IconStamp {
        size: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

fn small_png(bytes: &[u8]) -> bool {
    if bytes.len() < 33 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || &bytes[12..16] != b"IHDR" {
        return false;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    (1..=512).contains(&width) && (1..=512).contains(&height)
}

pub fn notification_icon_bytes(package: &str) -> Option<Vec<u8>> {
    let stamp = notification_icon_stamp(package)?;
    let file = File::open(data_dir().join("icons").join(icon_cache_name(package))).ok()?;
    let mut bytes = Vec::with_capacity(stamp.size as usize);
    file.take(256 * 1024 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= 256 * 1024 && small_png(&bytes)).then_some(bytes)
}

pub fn split_relays(value: &str) -> Vec<String> {
    value
        .split([';', '\r', '\n', ','])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

fn relay_preferences(config: &BTreeMap<String, String>) -> (Vec<String>, String) {
    match config.get("relays") {
        None => (split_relays(DEFAULT_RELAYS), "default".into()),
        Some(value) if value.trim().is_empty() => (Vec::new(), "off".into()),
        Some(value) => (split_relays(value), "custom".into()),
    }
}

fn parse_notification(line: &str) -> Option<Notification> {
    let parts: Vec<_> = line.splitn(6, '\t').collect();
    if parts.len() != 6 {
        return None;
    }
    let timestamp_ms = parts[0].parse::<u64>().ok()?;
    let digest = Sha256::digest(line.as_bytes());
    let id = digest[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Some(Notification {
        id,
        key: parts[1].to_owned(),
        timestamp_ms,
        package: parts[2].to_owned(),
        app: if parts[3].is_empty() {
            parts[2]
        } else {
            parts[3]
        }
        .to_owned(),
        title: if parts[4].is_empty() {
            "Notification"
        } else {
            parts[4]
        }
        .to_owned(),
        body: parts[5].to_owned(),
    })
}

fn parse_notifications(value: &str) -> Vec<Notification> {
    let mut seen = BTreeSet::new();
    let mut records: Vec<_> = value
        .lines()
        .take(100)
        .filter_map(parse_notification)
        .filter(|record| seen.insert(record.id.clone()))
        .collect();
    records.sort_by_key(|record| std::cmp::Reverse(record.timestamp_ms));
    records
}

fn bounded(path: &Path, max: u64) -> String {
    let Ok(file) = File::open(path) else {
        return String::new();
    };
    let mut text = String::new();
    if file.take(max).read_to_string(&mut text).is_ok() {
        text
    } else {
        String::new()
    }
}

fn kv(path: &Path) -> BTreeMap<String, String> {
    bounded(path, 128 * 1024)
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

fn get(values: &BTreeMap<String, String>, key: &str) -> String {
    values.get(key).cloned().unwrap_or_default()
}

fn scoop_root_from_exe(exe: &Path) -> Option<PathBuf> {
    let directory = exe.parent()?;
    let application = directory.parent()?;
    let apps = application.parent()?;
    if !application
        .file_name()?
        .to_string_lossy()
        .eq_ignore_ascii_case("conduit")
        || !apps
            .file_name()?
            .to_string_lossy()
            .eq_ignore_ascii_case("apps")
    {
        return None;
    }
    valid_scoop_root(apps.parent()?.to_path_buf())
}

fn valid_scoop_root(root: PathBuf) -> Option<PathBuf> {
    root.join("apps/conduit/current/conduit-daemon.exe")
        .is_file()
        .then_some(root)
}

fn scoop_root() -> Option<PathBuf> {
    if let Some(root) = env::current_exe()
        .ok()
        .as_deref()
        .and_then(scoop_root_from_exe)
    {
        return Some(root);
    }
    if let Some(root) = env::var_os("SCOOP")
        .map(PathBuf::from)
        .and_then(valid_scoop_root)
    {
        return Some(root);
    }
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            if dir
                .file_name()
                .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case("shims"))
                && let Some(root) = dir
                    .parent()
                    .map(Path::to_path_buf)
                    .and_then(valid_scoop_root)
            {
                return Some(root);
            }
        }
    }
    if let Some(root) = env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|dir| dir.join("scoop"))
        .and_then(valid_scoop_root)
    {
        return Some(root);
    }
    // An existing registered Conduit service can be installed on a custom Scoop drive.
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(run) = hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
            && let Ok(command) = run.get_value::<String, _>("Conduit")
            && let Some(root) = scoop_root_from_exe(Path::new(command.trim().trim_matches('"')))
        {
            return Some(root);
        }
    }
    None
}

fn sibling_daemon() -> Option<PathBuf> {
    let sibling = env::current_exe()
        .ok()?
        .with_file_name("conduit-daemon.exe");
    sibling.is_file().then_some(sibling)
}

fn portable_daemon_for(executable: &Path) -> Option<PathBuf> {
    // A standalone ZIP must use its own daemon and pairing, even when a
    // completely unrelated Scoop installation is discoverable through PATH.
    if scoop_root_from_exe(executable).is_some() {
        return None;
    }
    let daemon = executable.with_file_name("conduit-daemon.exe");
    daemon.is_file().then_some(daemon)
}

fn portable_daemon() -> Option<PathBuf> {
    env::current_exe()
        .ok()
        .as_deref()
        .and_then(portable_daemon_for)
}

pub fn data_dir() -> PathBuf {
    if let Some(path) = env::var_os("CONDUIT_DATA_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(path);
    }
    if let Some(daemon) = portable_daemon() {
        return daemon.parent().unwrap().join("data");
    }
    if let Some(root) = scoop_root() {
        return root.join("persist/conduit/data");
    }
    if let Some(daemon) = sibling_daemon() {
        return daemon.parent().unwrap().join("data");
    }
    env::var_os("LOCALAPPDATA")
        .or_else(|| env::var_os("APPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("Conduit")
}

pub fn theme_preference() -> String {
    let stored = bounded(&data_dir().join("rune-theme.txt"), 32);
    normalized_theme(&stored).into()
}

fn normalized_theme(stored: &str) -> &'static str {
    match stored.trim() {
        "system" => "system",
        "light" => "light",
        "dark" => "dark",
        // Conduit is a persistent connection utility. Its restrained dark
        // workbench is the default; explicit System/Light selections persist.
        _ => "dark",
    }
}

pub fn save_theme_preference(theme: &str) -> Result<(), String> {
    if !["system", "light", "dark"].contains(&theme) {
        return Err("Unknown appearance preference".into());
    }
    let dir = data_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("rune-theme.txt"), theme).map_err(|e| e.to_string())
}

pub fn material_preference() -> crate::window_material::Material {
    crate::window_material::Material::parse(&bounded(&data_dir().join("rune-material.txt"), 32))
}

fn normalized_transparency(value: &str) -> u8 {
    value
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|percent| *percent <= 100)
        .unwrap_or(30)
}

pub fn transparency_preference() -> u8 {
    normalized_transparency(&bounded(&data_dir().join("rune-transparency.txt"), 16))
}

pub fn save_transparency_preference(percent: u8) -> Result<(), String> {
    if percent > 100 {
        return Err("Transparency must be between 0 and 100 percent".into());
    }
    let dir = data_dir();
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    fs::write(dir.join("rune-transparency.txt"), percent.to_string())
        .map_err(|error| error.to_string())
}

pub fn save_material_preference(material: crate::window_material::Material) -> Result<(), String> {
    let dir = data_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("rune-material.txt"), material.name()).map_err(|e| e.to_string())
}

fn normalized_language(stored: &str) -> &'static str {
    match stored.trim() {
        "en" => "en",
        "zh" => "zh",
        _ => "system",
    }
}

pub fn language_preference() -> String {
    let stored = bounded(&data_dir().join("rune-language.txt"), 32);
    normalized_language(&stored).into()
}

pub fn save_language_preference(lang: &str) -> Result<(), String> {
    if !["system", "en", "zh"].contains(&lang) {
        return Err("Unknown language preference".into());
    }
    let dir = data_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("rune-language.txt"), lang).map_err(|e| e.to_string())
}

pub fn daemon_path() -> Option<PathBuf> {
    if let Some(path) = env::var_os("CONDUIT_DAEMON_PATH").map(PathBuf::from)
        && path.is_file()
    {
        return Some(path);
    }
    if let Some(daemon) = portable_daemon() {
        return Some(daemon);
    }
    if let Some(daemon) = sibling_daemon() {
        return Some(daemon);
    }
    scoop_root()
        .map(|root| root.join("apps/conduit/current/conduit-daemon.exe"))
        .filter(|path| path.is_file())
}

fn parse_transfer(line: &str) -> Option<Transfer> {
    let cols: Vec<_> = line.splitn(7, '\t').collect();
    if cols.len() != 7
        || !(2..=128).contains(&cols[0].len())
        || cols[0].len() % 2 != 0
        || !cols[0].bytes().all(|c| c.is_ascii_hexdigit())
        || !["inbound", "outbound"].contains(&cols[1])
        || ![
            "queued",
            "transferring",
            "paused",
            "waiting confirmation",
            "completed",
            "failed",
            "cancelled",
        ]
        .contains(&cols[4])
    {
        return None;
    }
    let bytes = cols[2].parse().ok()?;
    let total = cols[3].parse().ok()?;
    if bytes > total {
        return None;
    }
    Some(Transfer {
        id: cols[0].into(),
        name: cols[5].into(),
        direction: cols[1].into(),
        bytes,
        total,
        state: cols[4].into(),
        detail: cols[6].into(),
        terminal: ["completed", "failed", "cancelled"].contains(&cols[4]),
    })
}

fn parse_offline_queue(line: &str) -> Option<OfflineQueueItem> {
    let cols: Vec<_> = line.split('\t').collect();
    if cols.len() < 8 || cols[0].is_empty() || cols[0].len() > 64 {
        return None;
    }
    if !["file", "url", "clipboard"].contains(&cols[1]) {
        return None;
    }
    Some(OfflineQueueItem {
        id: cols[0].into(),
        kind: cols[1].into(),
        peer_id: cols[2].into(),
        label: cols[4].into(),
    })
}

fn parse_doctor_check(line: &str) -> Option<DoctorCheck> {
    let cols: Vec<_> = line.splitn(5, '\t').collect();
    if cols.len() < 4 || cols[0].is_empty() {
        return None;
    }
    Some(DoctorCheck {
        id: cols[0].into(),
        severity: cols[1].into(),
        title: cols[2].into(),
        detail: cols[3].into(),
        hint: cols.get(4).copied().unwrap_or_default().into(),
    })
}

fn parse_battery(map: &BTreeMap<String, String>) -> BatteryStatus {
    let Some(level) = get(map, "level").parse::<u32>().ok() else {
        return BatteryStatus::default();
    };
    BatteryStatus {
        known: true,
        level: level.min(100),
        charging: get(map, "charging") == "true",
        plugged: get(map, "plugged"),
        temperature_tenths_c: get(map, "temperature_tenths_c").parse::<i32>().unwrap_or(0),
        updated_at_ms: get(map, "updated_at_ms").parse::<u64>().unwrap_or(0),
    }
}

fn parse_elevated_status(map: &BTreeMap<String, String>) -> ElevatedStatus {
    let mode = get(map, "mode");
    ElevatedStatus {
        adb_found: get(map, "adb_found") == "true",
        target_serial: get(map, "target_serial"),
        target_model: get(map, "target_model"),
        mode: if mode.is_empty() { "none".into() } else { mode },
        sensitive_notifications: get(map, "sensitive_notifications") == "true",
        background_clipboard: get(map, "background_clipboard") == "true",
        accessibility_enabled: get(map, "accessibility_enabled") == "true",
        doze_whitelisted: get(map, "doze_whitelisted") == "true",
        shizuku_installed: get(map, "shizuku_installed") == "true",
        summary: get(map, "summary"),
    }
}

fn parse_plugin_slot(line: &str) -> Option<PluginSlot> {
    let cols: Vec<_> = line.splitn(11, '\t').collect();
    if cols.len() != 11 || cols[0].is_empty() {
        return None;
    }
    Some(PluginSlot {
        id: cols[0].into(),
        name: cols[1].into(),
        version: cols[2].into(),
        transport: cols[3].into(),
        alpn: cols[4].into(),
        installed: cols[5] == "1",
        enabled: cols[6] == "1",
        running: cols[7] == "1",
        peer_ready: cols[8] == "1",
        pipe_name: cols[9].into(),
        summary: cols[10].into(),
    })
}

pub fn default_plugin_slots() -> Vec<PluginSlot> {
    let ver = env!("CARGO_PKG_VERSION");
    [
        (
            "audio-output",
            "Phone as Audio Output",
            "conduit/plugin/audio-output/1",
            "Play this PC's audio on your phone speaker or headphones over the link",
        ),
        (
            "virtual-webcam",
            "Phone as Webcam & Mic",
            "conduit/plugin/virtual-webcam/1",
            "Use your phone's camera and microphone in desktop video calls",
        ),
        (
            "telephony-sms",
            "SMS & Call Companion",
            "conduit/plugin/telephony-sms/1",
            "Read and reply to text messages and see incoming calls on PC",
        ),
        (
            "remote-input",
            "Remote Input & Media",
            "conduit/plugin/remote-input/1",
            "Control your phone with your PC keyboard, trackpad, and media keys",
        ),
        (
            "cloud-files",
            "Remote Storage Browse",
            "conduit/plugin/cloud-files/1",
            "Browse your phone's folders on demand without copying everything",
        ),
    ]
    .into_iter()
    .map(|(id, name, alpn, summary)| PluginSlot {
        id: id.into(),
        name: name.into(),
        version: ver.into(),
        transport: "named-pipe+iroh".into(),
        alpn: alpn.into(),
        installed: false,
        enabled: false,
        running: false,
        peer_ready: false,
        pipe_name: format!(r"\\.\pipe\Conduit.Plugin.{id}.v1"),
        summary: summary.into(),
    })
    .collect()
}

fn parse_capability_item(line: &str) -> Option<CapabilityItem> {
    let cols: Vec<_> = line.splitn(5, '\t').collect();
    if cols.len() != 5 || cols[0].is_empty() {
        return None;
    }
    Some(CapabilityItem {
        id: cols[0].into(),
        category: cols[1].into(),
        local_ready: cols[2] == "1",
        peer_ready: cols[3] == "1",
        title: cols[4].into(),
    })
}

pub fn default_capabilities() -> Vec<CapabilityItem> {
    [
        (
            "clipboard.text",
            "Core",
            true,
            "Encrypted text clipboard sync",
        ),
        (
            "clipboard.image",
            "Core",
            true,
            "Image & screenshot clipboard",
        ),
        (
            "files.resumable",
            "Core",
            true,
            "Resumable SHA-256 file & folder sync",
        ),
        (
            "notifications.mirror",
            "Core",
            true,
            "Actionable notification & OTP mirror",
        ),
        (
            "notifications.live_update",
            "Core",
            true,
            "Android 16 Live Update progress",
        ),
        (
            "handoff.url_geo_video",
            "Core",
            true,
            "URL, geo: map & video timestamp handoff",
        ),
        (
            "device.battery",
            "Core",
            true,
            "Event-driven phone battery & alerts",
        ),
        (
            "device.ring",
            "Core",
            true,
            "Bi-directional Find My Device ring",
        ),
        (
            "transport.iroh_quic",
            "Transport",
            true,
            "iroh QUIC NAT hole-punching + relay",
        ),
        (
            "transport.usb_adb",
            "Transport",
            true,
            "Zero-radio USB ADB loopback tunnel",
        ),
        (
            "elevated.background_clipboard",
            "Elevated",
            false,
            "Background clipboard sync (ADB / Shizuku / LSPosed)",
        ),
        (
            "elevated.sensitive_notifications",
            "Elevated",
            false,
            "Android 15+ sensitive OTP notification unlock",
        ),
    ]
    .into_iter()
    .map(|(id, category, ready, title)| CapabilityItem {
        id: id.into(),
        category: category.into(),
        local_ready: true,
        peer_ready: ready,
        title: title.into(),
    })
    .collect()
}

fn parse_usb_adb(map: &BTreeMap<String, String>) -> UsbAdbStatus {
    UsbAdbStatus {
        adb_found: get(map, "adb_found") == "true",
        device_count: get(map, "device_count").parse::<usize>().unwrap_or(0),
        active_serial: get(map, "active_serial"),
        active_model: get(map, "active_model"),
        reverse_active: get(map, "reverse_active") == "true",
        port: get(map, "port").parse::<u16>().unwrap_or(41112),
        summary: get(map, "summary"),
    }
}

fn parse_update_status(map: &BTreeMap<String, String>) -> UpdateStatus {
    UpdateStatus {
        current_version: {
            let v = get(map, "current_version");
            if v.is_empty() {
                env!("CARGO_PKG_VERSION").into()
            } else {
                v
            }
        },
        latest_version: get(map, "latest_version"),
        update_available: get(map, "update_available") == "true",
        release_url: get(map, "release_url"),
        sha256: get(map, "sha256"),
        notes: get(map, "notes"),
        source: get(map, "source"),
        error: get(map, "error"),
    }
}

fn parse_localsend_peer(line: &str) -> Option<LocalSendPeer> {
    let cols: Vec<_> = line.split('\t').collect();
    if cols.len() < 7 || cols[0].is_empty() || cols[2].is_empty() {
        return None;
    }
    let port = cols[3].parse::<u16>().ok()?;
    Some(LocalSendPeer {
        fingerprint: cols[0].into(),
        alias: cols[1].into(),
        ip: cols[2].into(),
        port,
        protocol: cols[4].into(),
        device_model: cols[5].into(),
    })
}

/// `id\tname\tkind\tstate\troute\trelay\tenabled\tselected\tphone_route`
fn decode_b64_url(input: &str) -> String {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => continue,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

fn decode_b64_url_strict(input: &str) -> Option<String> {
    if input.is_empty() {
        return Some(String::new());
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        if b == b'=' {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    if bits >= 6 {
        return None;
    }
    if bits > 0 && (buf & ((1u32 << bits) - 1)) != 0 {
        return None;
    }
    String::from_utf8(out).ok()
}

fn decode_clipboard_preview(raw: &str) -> String {
    decode_b64_url_strict(raw).unwrap_or_else(|| raw.to_owned())
}

fn parse_clipboard_history(raw: &str) -> Vec<ClipboardItem> {
    raw.lines()
        .take(200)
        .filter_map(|line| {
            let cols: Vec<&str> = line.split(char::from(9)).collect();
            if cols.len() < 8 || cols[0].is_empty() {
                return None;
            }
            Some(ClipboardItem {
                id: cols[0].to_owned(),
                timestamp_ms: cols[1].parse().ok()?,
                direction: cols[2].to_owned(),
                peer_name: cols[3].to_owned(),
                kind: cols[4].to_owned(),
                bytes: cols[5].parse().unwrap_or(0),
                preview: decode_clipboard_preview(cols[6]),
                text: decode_b64_url(cols[7]),
            })
        })
        .collect()
}

fn parse_peer(line: &str) -> Option<PeerDevice> {
    let cols: Vec<_> = line.split('\t').collect();
    if !(9..=10).contains(&cols.len()) || cols[0].is_empty() || cols[0].len() > 128 {
        return None;
    }
    if !["phone", "desktop"].contains(&cols[2]) {
        return None;
    }
    Some(PeerDevice {
        id: cols[0].into(),
        name: if cols[1].is_empty() {
            "Paired device".into()
        } else {
            cols[1].into()
        },
        kind: cols[2].into(),
        state: cols[3].into(),
        route: cols[4].into(),
        relay: cols[5].into(),
        enabled: cols[6] == "1",
        selected: cols[7] == "1",
        phone_route: cols[8].into(),
        notifications_muted: cols.get(9).copied() == Some("0"),
    })
}

fn parse_peers(value: &str) -> Vec<PeerDevice> {
    value.lines().take(8).filter_map(parse_peer).collect()
}

/// An older single-peer daemon writes no roster; one honest phone row keeps the
/// connection card and the device list telling the same story.
fn synthetic_phone_peer(
    status: &BTreeMap<String, String>,
    dir: &Path,
    linked: bool,
    paused: bool,
) -> PeerDevice {
    let first = |key: &str, file: &str, max: u64| {
        let from_status = get(status, key);
        if from_status.is_empty() {
            bounded(&dir.join(file), max).trim().to_owned()
        } else {
            from_status
        }
    };
    let name = first("peer_name", "peer-name.txt", 1024);
    PeerDevice {
        id: first("peer_id", "peer.txt", 512),
        name: if name.is_empty() {
            "Android phone".into()
        } else {
            name
        },
        kind: "phone".into(),
        state: if paused {
            "paused"
        } else if linked {
            "connected"
        } else {
            "offline"
        }
        .into(),
        route: get(status, "path"),
        relay: get(status, "relay"),
        enabled: !paused,
        selected: true,
        phone_route: String::new(),
        notifications_muted: false,
    }
}

pub fn snapshot() -> Snapshot {
    let dir = data_dir();
    let status = kv(&dir.join("status.txt"));
    let config = kv(&dir.join("config.txt"));
    let effective = kv(&dir.join("effective-settings.txt"));
    let (relays, relay_mode) = relay_preferences(&config);
    let effective_relays = effective
        .get("relays")
        .map(|value| split_relays(value))
        .unwrap_or_else(|| relays.clone());
    let relays_source = effective.get("relays_source").cloned().unwrap_or_else(|| {
        if relay_mode == "default" {
            "default"
        } else {
            "config"
        }
        .into()
    });
    let pair = kv(&dir.join("pairing.txt"));
    let device = bounded(&dir.join("peer-name.txt"), 1024).trim().to_string();
    let paired = !bounded(&dir.join("peer.txt"), 512).trim().is_empty();
    let expiry = get(&pair, "expires_ms").parse::<u64>().unwrap_or(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let code = get(&pair, "code");
    let active = expiry > now && code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit());
    let state = get(&status, "state");
    let paused = get(&status, "link_enabled") == "false"
        || bounded(&dir.join("link-intent.txt"), 32).trim() == "paused";
    let relay_proxy = get(&config, "relay_proxy");
    let (proxy_mode, manual_proxy) = match relay_proxy.as_str() {
        "system" => ("system", ""),
        "" => ("direct", ""),
        _ => ("manual", relay_proxy.as_str()),
    };
    #[cfg(windows)]
    let (autostart, explorer) = {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let registry = RegKey::predef(HKEY_CURRENT_USER);
        (
            registry
                .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
                .and_then(|key| key.get_value::<String, _>("Conduit"))
                .is_ok(),
            registry
                .open_subkey(r"Software\Classes\*\shell\Conduit.SendToPhone")
                .is_ok(),
        )
    };
    #[cfg(not(windows))]
    let (autostart, explorer) = (false, false);
    let linked = !paused && state == "linked";
    let mut peers = parse_peers(&bounded(&dir.join("peers.tsv"), 64 * 1024));
    if peers.is_empty() && (paired || linked) {
        peers.push(synthetic_phone_peer(&status, &dir, linked, paused));
    }
    Snapshot {
        connection: Connection {
            linked,
            paused,
            state: if paused {
                "Paused"
            } else {
                match state.as_str() {
                    "linked" => "Connected",
                    "connecting" => "Connecting",
                    "retrying" => "Reconnecting",
                    _ => "Disconnected",
                }
            }
            .into(),
            device: {
                let current = get(&status, "peer_name");
                if !current.is_empty() {
                    current
                } else if !device.is_empty() {
                    device.clone()
                } else {
                    "No phone linked".into()
                }
            },
            route: get(&status, "path"),
            relay: get(&status, "relay"),
        },
        pairing: Pairing {
            paired,
            device,
            active,
            code: if active { code } else { String::new() },
        },
        settings: Settings {
            relays,
            relay_mode,
            effective_relays,
            relays_source,
            notification_retention_days: get(&config, "notification_retention_days")
                .parse::<u32>()
                .ok()
                .filter(|days| *days <= 3650)
                .unwrap_or(DEFAULT_RETENTION_DAYS),
            proxy_mode: proxy_mode.into(),
            manual_proxy: manual_proxy.into(),
            receive_dir: get(&config, "receive_dir"),
            tray_icon: config
                .get("tray_icon")
                .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on"))
                .unwrap_or(true),
            auto_copy_otp: config
                .get("auto_copy_otp")
                .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on"))
                .unwrap_or(true),
            clipboard_files: config
                .get("clipboard_files")
                .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on"))
                .unwrap_or(false),
            image_preview_toasts: config
                .get("image_preview_toasts")
                .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on"))
                .unwrap_or(true),
            localsend_enabled: config
                .get("localsend_enabled")
                .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on"))
                .unwrap_or(false),
            autostart,
            explorer,
        },
        notifications: parse_notifications(&bounded(
            &dir.join("notifications.tsv"),
            2 * 1024 * 1024,
        )),
        clipboard: parse_clipboard_history(&bounded(
            &dir.join("clipboard-history.tsv"),
            2 * 1024 * 1024,
        )),
        links: bounded(&dir.join("shared-links.tsv"), 2 * 1024 * 1024)
            .lines()
            .take(200)
            .enumerate()
            .filter_map(|(i, line)| {
                let parts: Vec<_> = line.split('\t').collect();
                let timestamp = parts.first()?.parse::<u64>().ok()?;
                let url = parts.get(1)?.trim();
                if !is_valid_recorded_shared_url(url) {
                    return None;
                }
                Some(SharedLink {
                    id: format!("{timestamp}-{i}"),
                    timestamp_ms: timestamp,
                    url: url.into(),
                    title: parts
                        .get(2)
                        .copied()
                        .filter(|v| !v.is_empty())
                        .unwrap_or(url)
                        .into(),
                    source: parts.get(3).copied().unwrap_or("Phone").into(),
                })
            })
            .collect(),
        transfers: bounded(&dir.join("transfers.tsv"), 2 * 1024 * 1024)
            .lines()
            .take(128)
            .filter_map(parse_transfer)
            .collect(),
        offline_queue: bounded(&dir.join("offline-queue.tsv"), 1024 * 1024)
            .lines()
            .take(64)
            .filter_map(parse_offline_queue)
            .collect(),
        localsend_peers: bounded(&dir.join("localsend-peers.tsv"), 256 * 1024)
            .lines()
            .take(32)
            .filter_map(parse_localsend_peer)
            .collect(),
        doctor_checks: bounded(&dir.join("doctor.tsv"), 128 * 1024)
            .lines()
            .take(32)
            .filter_map(parse_doctor_check)
            .collect(),
        usb_adb: parse_usb_adb(&kv(&dir.join("usb-adb.txt"))),
        update_status: parse_update_status(&kv(&dir.join("update-status.txt"))),
        battery: parse_battery(&kv(&dir.join("battery.txt"))),
        elevated: parse_elevated_status(&kv(&dir.join("elevated-status.txt"))),
        capabilities: {
            let parsed: Vec<_> = bounded(&dir.join("capabilities.tsv"), 128 * 1024)
                .lines()
                .take(32)
                .filter_map(parse_capability_item)
                .collect();
            if parsed.is_empty() {
                default_capabilities()
            } else {
                parsed
            }
        },
        plugins: {
            let parsed: Vec<_> = bounded(&dir.join("plugins.tsv"), 128 * 1024)
                .lines()
                .take(16)
                .filter_map(parse_plugin_slot)
                .collect();
            if parsed.is_empty() {
                default_plugin_slots()
            } else {
                parsed
            }
        },
        remote_storage: parse_remote_storage(&bounded(&dir.join("remote-files.tsv"), 64 * 1024)),
        phone_apps: parse_phone_apps(&bounded(&dir.join("phone-apps.tsv"), 64 * 1024)),
        phone_state: parse_phone_state(&kv(&dir.join("phone-state.txt"))),
        peers,
        daemon_available: daemon_path().is_some(),
    }
}

fn command() -> Result<Command, String> {
    let path = daemon_path().ok_or("Cannot locate Conduit's installed daemon")?;
    let mut command = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW, including error paths
    }
    Ok(command)
}

pub fn daemon_command(arguments: &[&str]) -> Result<String, String> {
    let result = command()?
        .args(arguments)
        .output()
        .map_err(|e| format!("Starting Conduit daemon command: {e}"))?;
    if !result.status.success() {
        let error = String::from_utf8_lossy(&result.stderr).trim().to_owned();
        return Err(if error.is_empty() {
            format!("Daemon returned {}", result.status)
        } else {
            error.trim_start_matches("Error: ").to_owned()
        });
    }
    Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

pub fn daemon_running() -> bool {
    // Conduit's main.rs reserves this port for its single-instance control endpoint.
    match TcpListener::bind(("0.0.0.0", 41112)) {
        Ok(probe) => {
            drop(probe);
            false
        }
        Err(_) => true,
    }
}

pub fn ensure_daemon() -> Result<(), String> {
    if daemon_running() {
        return Ok(());
    }
    command()?
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Launching daemon: {e}"))
}

pub fn send_file_to_with_result(
    path: &Path,
    peer_id: Option<&str>,
    on_result: impl FnOnce(Result<String, String>) + Send + 'static,
) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|e| format!("File unavailable: {e}"))?;
    if !metadata.is_file() && !metadata.is_dir() {
        return Err("Select a file or folder".into());
    }
    if metadata.is_file() && metadata.len() == 0 {
        return Err("Select a nonempty file".into());
    }
    let display_name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "file".to_owned());
    let path = fs::canonicalize(path).map_err(|e| format!("Resolving file: {e}"))?;
    let mut invocation = command()?;
    invocation.arg("send");
    if let Some(id) = peer_id {
        invocation.arg("--to").arg(id);
    }
    let child = invocation
        .arg(path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Queueing file: {e}"))?;
    // The queue lives in the daemon; the UI remains responsive during transfers,
    // while completion or transfer rejection is surfaced back asynchronously.
    std::thread::spawn(move || {
        if let Ok(output) = child.wait_with_output() {
            if output.status.success() {
                on_result(Ok(format!("Sent {display_name}")));
            } else {
                let raw = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                let message = if raw.is_empty() {
                    format!("Send failed ({})", output.status)
                } else {
                    raw.trim_start_matches("Error: ").to_owned()
                };
                on_result(Err(message));
            }
        }
    });
    Ok(())
}

fn is_valid_recorded_shared_url(url: &str) -> bool {
    if url.is_empty() || url.len() > 4096 || url.chars().any(char::is_control) {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("geo:") && url.len() > 4)
        || url::Url::parse(url).is_ok_and(|parsed| ["http", "https"].contains(&parsed.scheme()))
}

pub fn share_url(raw_url: &str, peer_id: Option<&str>) -> Result<(), String> {
    let url = raw_url.trim();
    if url.is_empty() || url.len() > 2048 {
        return Err("Enter a web address to share".into());
    }
    let lower = url.to_ascii_lowercase();
    let is_geo = lower.starts_with("geo:") && !url.chars().any(char::is_control);
    if !is_geo
        && !url::Url::parse(url).is_ok_and(|parsed| ["http", "https"].contains(&parsed.scheme()))
    {
        return Err("Share a http, https, or geo: address".into());
    }
    match peer_id {
        Some(id) => daemon_command(&["share-url", "--to", id, url]).map(|_| ()),
        None => daemon_command(&["share-url", url]).map(|_| ()),
    }
}

pub fn cancel_transfer(id: &str) -> Result<(), String> {
    if !(2..=128).contains(&id.len())
        || !id.len().is_multiple_of(2)
        || !id.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Invalid transfer identifier".into());
    }
    daemon_command(&["cancel-transfer", id]).map(|_| ())
}

pub fn pause_transfer(id: &str) -> Result<(), String> {
    daemon_command(&["transfers", "pause", id]).map(|_| ())
}

pub fn resume_transfer(id: &str) -> Result<(), String> {
    daemon_command(&["transfers", "resume", id]).map(|_| ())
}

pub fn clear_offline_queue() -> Result<(), String> {
    daemon_command(&["queue", "clear"]).map(|_| ())
}

pub fn remove_offline_item(id: &str) -> Result<(), String> {
    daemon_command(&["queue", "remove", id]).map(|_| ())
}

pub fn run_doctor() -> Result<(), String> {
    daemon_command(&["doctor"]).map(|_| ())
}

pub fn usb_status() -> Result<(), String> {
    daemon_command(&["usb", "status"]).map(|_| ())
}

pub fn usb_setup() -> Result<(), String> {
    daemon_command(&["usb", "setup"]).map(|_| ())
}

pub fn usb_clear() -> Result<(), String> {
    daemon_command(&["usb", "clear"]).map(|_| ())
}

pub fn check_updates() -> Result<(), String> {
    daemon_command(&["update", "check"]).map(|_| ())
}

pub fn ring_phone(to: Option<&str>, stop: bool, duration_secs: u32) -> Result<(), String> {
    let secs = duration_secs.clamp(5, 60).to_string();
    let mut args: Vec<&str> = vec!["ring"];
    if let Some(peer) = to.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--to");
        args.push(peer);
    }
    if stop {
        args.push("--stop");
    } else {
        args.push("--duration");
        args.push(&secs);
    }
    daemon_command(&args).map(|_| ())
}

pub fn rename_peer(id: &str, name: &str) -> Result<(), String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Device name cannot be empty".into());
    }
    daemon_command(&["peer", "rename", id, clean]).map(|_| ())
}

pub fn clear_clipboard_history() -> Result<(), String> {
    daemon_command(&["clipboard", "clear"]).map(|_| ())
}

pub fn remove_clipboard_item(id: &str) -> Result<(), String> {
    daemon_command(&["clipboard", "remove", id]).map(|_| ())
}

#[allow(dead_code)]
pub fn elevated_status() -> Result<(), String> {
    daemon_command(&["elevated", "status"]).map(|_| ())
}

pub fn elevated_grant() -> Result<(), String> {
    daemon_command(&["elevated", "grant"]).map(|_| ())
}

pub fn elevated_wireless_pair(endpoint: &str, code: &str) -> Result<(), String> {
    let ep = endpoint.trim();
    let digits = code.trim();
    if ep.is_empty() || digits.is_empty() {
        return Err("Enter both IP:Port and the 6-digit Wireless Debugging pairing code".into());
    }
    daemon_command(&["elevated", "wireless-pair", ep, digits]).map(|_| ())
}

pub fn elevated_wireless_connect(endpoint: &str) -> Result<(), String> {
    let ep = endpoint.trim();
    if ep.is_empty() {
        return Err("Enter the phone's Wireless Debugging IP:Port".into());
    }
    daemon_command(&["elevated", "wireless-connect", ep]).map(|_| ())
}

fn send_pipe_frame(payload: &str) -> Option<Result<(), String>> {
    let mut pipe = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(r"\\.\pipe\Conduit.Send.v1")
        .ok()?;
    let bytes = payload.as_bytes();
    pipe.write_all(&(bytes.len() as u32).to_le_bytes()).ok()?;
    pipe.write_all(bytes).ok()?;
    let _ = pipe.flush();
    let mut reply = String::new();
    pipe.take(4096).read_to_string(&mut reply).ok()?;
    if reply == "OK\n" {
        Some(Ok(()))
    } else if let Some(err) = reply.strip_prefix("ERR ") {
        Some(Err(err.trim().to_owned()))
    } else {
        None
    }
}

pub fn plugin_action(action: &str, id: &str) -> Result<(), String> {
    if !["enable", "disable", "start", "stop"].contains(&action) {
        return Err("Invalid add-on action".into());
    }
    let clean_id = id.trim();
    if clean_id.is_empty() {
        return Err("Add-on identifier is missing".into());
    }
    let frame = format!("\0plugin-action\0{action}\t{clean_id}");
    if let Some(res) = send_pipe_frame(&frame) {
        return res;
    }
    daemon_command(&["plugins", action, clean_id]).map(|_| ())
}

pub fn plugin_invoke(id: &str, subaction: &str, payload: &str) -> Result<(), String> {
    let clean_id = id.trim();
    let clean_sub = subaction.trim();
    if clean_id.is_empty() || clean_sub.is_empty() {
        return Err("Add-on command is incomplete".into());
    }
    let clean_cr = payload.replace('\r', "");
    let encoded = clean_cr.replace('\t', " ").replace('\n', "\x1f");
    let frame = format!("\0plugin-action\0invoke\t{clean_id}\t{clean_sub}\t{encoded}");
    if let Some(res) = send_pipe_frame(&frame) {
        return res;
    }
    if payload.is_empty() {
        daemon_command(&["plugins", "invoke", clean_id, clean_sub]).map(|_| ())
    } else {
        daemon_command(&["plugins", "invoke", clean_id, clean_sub, payload]).map(|_| ())
    }
}

fn parse_phone_apps(raw: &str) -> Vec<PhoneAppEntry> {
    raw.lines()
        .take(160)
        .filter_map(|line| {
            let mut cols = line.splitn(2, '\t');
            let name = cols.next()?.trim();
            let package = cols.next()?.trim();
            if name.is_empty()
                || package.is_empty()
                || !package
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            {
                return None;
            }
            Some(PhoneAppEntry {
                name: name.to_owned(),
                package: package.to_owned(),
            })
        })
        .collect()
}

fn parse_phone_state(map: &BTreeMap<String, String>) -> PhoneLiveState {
    if map.is_empty() {
        return PhoneLiveState {
            ringer_mode: "normal".into(),
            volume_pct: 50,
            call_state: "idle".into(),
            ..Default::default()
        };
    }
    let mut ringer = get(map, "ringer_mode");
    if ringer.is_empty() {
        ringer = "normal".into();
    }
    let mut call_state = get(map, "call_state");
    if call_state.is_empty() {
        call_state = "idle".into();
    }
    let raw_vol = get(map, "volume_pct").parse::<u32>().unwrap_or(50);
    PhoneLiveState {
        known: true,
        media_title: get(map, "media_title"),
        media_artist: get(map, "media_artist"),
        media_app: get(map, "media_app"),
        media_playing: get(map, "media_playing") == "true",
        torch_available: get(map, "torch_available") == "true",
        torch_on: get(map, "torch_on") == "true",
        ringer_mode: ringer,
        volume_pct: raw_vol.min(100),
        call_state,
        call_label: get(map, "call_label"),
        sms_direct: get(map, "sms_direct") == "true",
        call_direct: get(map, "call_direct") == "true",
        sms_status: get(map, "sms_status"),
    }
}

fn parse_remote_storage(raw: &str) -> RemoteStorageView {
    if raw.trim().is_empty() {
        return RemoteStorageView::default();
    }
    let mut view = RemoteStorageView {
        loaded: true,
        ..Default::default()
    };
    for line in raw.lines().take(80) {
        let cols: Vec<_> = line.split('\t').collect();
        if cols.is_empty() {
            continue;
        }
        if cols[0] == "PATH" {
            view.current_path = cols.get(1).copied().unwrap_or_default().to_owned();
            view.storage_granted = cols.get(2).copied().unwrap_or_default() == "1";
            continue;
        }
        if cols.len() >= 4 && (cols[0] == "DIR" || cols[0] == "FILE") {
            let name = cols[1].trim();
            let rel_path = cols[3].trim();
            if name.is_empty() || rel_path.is_empty() {
                continue;
            }
            view.entries.push(RemoteFileEntry {
                is_dir: cols[0] == "DIR",
                name: name.to_owned(),
                size: cols[2].trim().parse::<u64>().unwrap_or(0),
                rel_path: rel_path.to_owned(),
            });
        }
    }
    view
}

pub fn desktop_open_handoff(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() > 4 && trimmed[..4].eq_ignore_ascii_case("geo:") {
        let rest = &trimmed[4..];
        if let Some((coords, query)) = rest.split_once('?') {
            for pair in query.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    if k.eq_ignore_ascii_case("q") && !v.trim().is_empty() {
                        return format!(
                            "https://www.google.com/maps/search/?api=1&query={}",
                            v.trim()
                        );
                    }
                }
            }
            let clean = coords.split(';').next().unwrap_or(coords).trim();
            return format!("https://www.google.com/maps/search/?api=1&query={clean}");
        }
        let clean = rest.split(';').next().unwrap_or(rest).trim();
        return format!("https://www.google.com/maps/search/?api=1&query={clean}");
    }
    trimmed.to_owned()
}

pub fn send_localsend_file(target: &str, path: &Path) -> Result<(), String> {
    let path = fs::canonicalize(path).map_err(|e| format!("Resolving file: {e}"))?;
    let text = path.to_string_lossy().into_owned();
    daemon_command(&["localsend", "send", target, &text]).map(|_| ())
}

pub fn dismiss_notification(key: &str) -> Result<(), String> {
    if key.trim().is_empty() {
        return Err("Notification key is missing".into());
    }
    daemon_command(&["notifications", "dismiss", key]).map(|_| ())
}

pub fn mute_notification_app(package: &str, muted: bool) -> Result<(), String> {
    if package.trim().is_empty() {
        return Err("Notification app package is missing".into());
    }
    daemon_command(&[
        "notifications",
        if muted { "mute" } else { "unmute" },
        package,
    ])
    .map(|_| ())
}

pub fn undo_notifications() -> Result<(), String> {
    daemon_command(&["notifications", "undo"]).map(|_| ())
}

pub fn clear_history(kind: &str) -> Result<(), String> {
    if kind == "notifications" {
        // Serialize with incoming notifications and retention changes in the
        // resident process, rather than racing its read/modify/write on disk.
        return daemon_command(&["notifications", "clear"]).map(|_| ());
    }
    if kind == "transfers" {
        if daemon_running() {
            return daemon_command(&["transfers", "clear"]).map(|_| ());
        }
        let path = data_dir().join("transfers.tsv");
        if path.is_file() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let filename = match kind {
        "links" => "shared-links.tsv",
        _ => return Err("Invalid history category".into()),
    };
    let path = data_dir().join(filename);
    if path.is_file() {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn merge_config(original: &str, updates: &[(&str, String)]) -> String {
    let replacements = updates
        .iter()
        .map(|(k, v)| (*k, v))
        .collect::<BTreeMap<_, _>>();
    let mut written = BTreeSet::new();
    let mut lines = Vec::new();
    for line in original.lines() {
        if let Some((key, _)) = line.split_once('=') {
            let key = key.trim();
            if let Some(value) = replacements.get(key) {
                if written.insert(key.to_owned()) {
                    lines.push(format!("{key}={value}"));
                }
                continue;
            }
        }
        lines.push(line.to_owned());
    }
    for (key, value) in updates {
        if !written.contains(*key) {
            lines.push(format!("{key}={value}"));
        }
    }
    format!("{}\n", lines.join("\n"))
}

fn validate(settings: &Settings) -> Result<(), String> {
    if settings.relays.len() > 12
        || !["system", "direct", "manual"].contains(&settings.proxy_mode.as_str())
        || !["default", "custom", "off"].contains(&settings.relay_mode.as_str())
    {
        return Err("Invalid number of relays or proxy mode".into());
    }
    if settings.notification_retention_days > 3650 {
        return Err("Notification retention must be between 0 and 3650 days".into());
    }
    if settings.relay_mode == "custom" && settings.relays.is_empty() {
        return Err("Enter a custom Relay node, or explicitly choose Disabled".into());
    }
    if settings.relays.iter().any(|endpoint| {
        endpoint.len() > 255
            || !endpoint.is_ascii()
            || endpoint
                .chars()
                .any(|c| !(c.is_ascii_alphanumeric() || ".:-_".contains(c)))
    }) {
        return Err("Relay endpoints must be host:port".into());
    }
    if settings.manual_proxy.len() > 512
        || settings.manual_proxy.chars().any(char::is_control)
        || settings.receive_dir.len() > 1024
        || settings.receive_dir.chars().any(char::is_control)
    {
        return Err("Invalid proxy or receive folder".into());
    }
    Ok(())
}

pub fn save_settings(settings: Settings) -> Result<(), String> {
    validate(&settings)?;
    let dir = data_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Creating settings directory: {e}"))?;
    let path = dir.join("config.txt");
    let original = if path.is_file() {
        let file_size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
        if file_size > 128 * 1024 {
            return Err("Existing configuration is too large".into());
        }
        fs::read_to_string(&path).map_err(|e| e.to_string())?
    } else {
        String::new()
    };
    let mut updates = vec![
        (
            "relay_proxy",
            match settings.proxy_mode.as_str() {
                "system" => "system".into(),
                "manual" => settings.manual_proxy.trim().into(),
                _ => String::new(),
            },
        ),
        ("tray_icon", settings.tray_icon.to_string()),
        ("auto_copy_otp", settings.auto_copy_otp.to_string()),
        ("clipboard_files", settings.clipboard_files.to_string()),
        (
            "image_preview_toasts",
            settings.image_preview_toasts.to_string(),
        ),
        ("localsend_enabled", settings.localsend_enabled.to_string()),
        ("receive_dir", settings.receive_dir.trim().into()),
        (
            "notification_retention_days",
            settings.notification_retention_days.to_string(),
        ),
    ];
    let original = if settings.relay_mode == "default" {
        // An omitted key restores the daemon's defaults. A present empty value
        // intentionally disables Relay and is not equivalent.
        original
            .lines()
            .filter(|line| {
                !line
                    .split_once('=')
                    .is_some_and(|(key, _)| key.trim() == "relays")
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        updates.push((
            "relays",
            if settings.relay_mode == "off" {
                String::new()
            } else {
                settings.relays.join(";")
            },
        ));
        original
    };
    let merged = merge_config(&original, &updates);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = dir.join(format!("config.{}.{}.tmp", std::process::id(), stamp));
    let result = (|| -> std::io::Result<()> {
        let mut writer = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        writer.write_all(merged.as_bytes())?;
        writer.sync_all()?;
        drop(writer);
        fs::rename(&temp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|e| format!("Saving settings: {e}"))?;
    daemon_command(&["reload"]).map(|_| ())
}

#[cfg(windows)]
fn shell_open(target: &std::ffi::OsStr) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = target.encode_wide().chain(std::iter::once(0)).collect();
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if rc > 32 {
        Ok(())
    } else {
        Err(format!("Windows shell could not open target (code {rc})"))
    }
}

#[cfg(not(windows))]
fn shell_open(target: &std::ffi::OsStr) -> Result<(), String> {
    Command::new("explorer.exe")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn is_custom_folder_handler(command: &str) -> bool {
    let lower = command.trim().to_ascii_lowercase();
    !lower.is_empty() && !lower.contains("explorer.exe")
}

#[cfg(windows)]
fn has_custom_folder_handler() -> bool {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Classes\Folder\shell\open\command")
        .and_then(|key| key.get_value::<String, _>(""))
        .map(|cmd| is_custom_folder_handler(&cmd))
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn has_custom_folder_handler() -> bool {
    false
}

pub fn open_external(url: &str) -> Result<(), String> {
    let target = desktop_open_handoff(url);
    if target.len() > 2048
        || !url::Url::parse(&target)
            .is_ok_and(|parsed| ["http", "https"].contains(&parsed.scheme()))
    {
        return Err("Invalid web link".into());
    }
    shell_open(std::ffi::OsStr::new(&target))
}

pub fn open_folder(kind: &str) -> Result<(), String> {
    let path = if kind == "data" {
        data_dir()
    } else if kind == "plugins" {
        let dir = data_dir().join("plugins");
        let _ = fs::create_dir_all(&dir);
        dir
    } else if kind == "received" {
        receive_dir_path()
    } else {
        return Err("Invalid folder".into());
    };
    if !path.is_dir() {
        return Err("Folder does not exist".into());
    }
    shell_open(path.as_os_str())
}

#[cfg(windows)]
fn known_downloads_dir() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath};

    let mut raw: *mut u16 = std::ptr::null_mut();
    let hr =
        unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, 0, std::ptr::null_mut(), &mut raw) };
    if hr != 0 || raw.is_null() {
        return None;
    }
    let path = unsafe {
        let mut len = 0usize;
        while *raw.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(raw, len);
        let p = PathBuf::from(OsString::from_wide(slice));
        CoTaskMemFree(raw as *const _);
        p
    };
    if path.as_os_str().is_empty() {
        None
    } else {
        Some(path)
    }
}

#[cfg(not(windows))]
fn known_downloads_dir() -> Option<PathBuf> {
    None
}

fn receive_dir_path() -> PathBuf {
    if let Ok(env_dir) = env::var("CONDUIT_DOWNLOADS") {
        if !env_dir.trim().is_empty() {
            return PathBuf::from(env_dir.trim());
        }
    }
    let from_config = snapshot().settings.receive_dir;
    if !from_config.trim().is_empty() {
        return PathBuf::from(from_config.trim());
    }
    if let Some(known) = known_downloads_dir() {
        return known;
    }
    env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Downloads")
}

fn safe_received_file(name: &str) -> Result<PathBuf, String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains(['/', '\\', '\0'])
        || trimmed == "."
        || trimmed == ".."
    {
        return Err("Invalid file name".into());
    }
    let candidate = receive_dir_path().join(trimmed);
    if !candidate.is_file() {
        return Err("File no longer exists in the downloads folder".into());
    }
    Ok(candidate)
}

pub fn open_received_file(name: &str) -> Result<(), String> {
    let path = safe_received_file(name)?;
    shell_open(path.as_os_str())
}

/// Extracts a one-time verification code from notification title/body when accompanied
/// by an OTP keyword (English or Chinese). Mirrors the daemon's context-gated detector.
pub fn extract_otp_code(title: &str, body: &str) -> Option<String> {
    let combined = format!("{title}\n{body}");
    let lower = combined.to_lowercase();
    let has_keyword = [
        "otp",
        "code",
        "passcode",
        "verification",
        "verify",
        "pin",
        "2fa",
        "mfa",
        "验证码",
        "校验码",
        "动态码",
        "确认码",
        "安全码",
        "口令",
        "認証コード",
        "인증번호",
    ]
    .iter()
    .any(|kw| lower.contains(kw));
    if !has_keyword {
        return None;
    }
    for raw_token in combined.split(|c: char| !c.is_ascii_alphanumeric() && c != '-') {
        let token = raw_token.trim_matches('-');
        if token.is_empty() || token.len() > 12 {
            continue;
        }
        // Reject dates/times like 2026-11 or 12:30
        if token.len() == 4 && token.starts_with("20") && token.bytes().all(|b| b.is_ascii_digit())
        {
            continue;
        }
        let digits: String = token.chars().filter(|c| c.is_ascii_digit()).collect();
        if (4..=8).contains(&digits.len()) && token.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        {
            return Some(digits);
        }
        if let Some((prefix, rest)) = token.split_once('-') {
            if (1..=2).contains(&prefix.len())
                && prefix.bytes().all(|b| b.is_ascii_uppercase())
                && (4..=8).contains(&rest.len())
                && rest.bytes().all(|b| b.is_ascii_digit())
            {
                return Some(rest.to_owned());
            }
        }
    }
    None
}

#[cfg(windows)]
pub fn copy_to_clipboard(text: &str, private: bool) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };

    const CF_UNICODETEXT: u32 = 13;

    let crlf = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let wide: Vec<u16> = crlf.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * 2;

    unsafe {
        let mut opened = false;
        for delay_ms in [0u64, 10, 20, 40, 60, 80, 100] {
            if delay_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                opened = true;
                break;
            }
        }
        if !opened {
            return Err("Clipboard is busy".into());
        }
        let result = (|| -> Result<(), String> {
            if EmptyClipboard() == 0 {
                return Err("Could not clear clipboard".into());
            }
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if hmem.is_null() {
                return Err("Out of memory for clipboard".into());
            }
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                let _ = GlobalFree(hmem);
                return Err("Could not lock clipboard buffer".into());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            GlobalUnlock(hmem);
            if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
                let _ = GlobalFree(hmem);
                return Err("Could not write clipboard text".into());
            }
            if private {
                let zero = 0u32.to_le_bytes();
                for name in [
                    "ExcludeClipboardContentFromMonitorProcessing",
                    "CanIncludeInClipboardHistory",
                    "CanUploadToCloudClipboard",
                ] {
                    let wname: Vec<u16> = OsStr::new(name)
                        .encode_wide()
                        .chain(std::iter::once(0))
                        .collect();
                    let fmt = RegisterClipboardFormatW(wname.as_ptr());
                    if fmt != 0 {
                        let flag = GlobalAlloc(GMEM_MOVEABLE, zero.len());
                        if !flag.is_null() {
                            let fptr = GlobalLock(flag) as *mut u8;
                            if !fptr.is_null() {
                                std::ptr::copy_nonoverlapping(zero.as_ptr(), fptr, zero.len());
                                GlobalUnlock(flag);
                                if SetClipboardData(fmt, flag).is_null() {
                                    let _ = GlobalFree(flag);
                                }
                            } else {
                                let _ = GlobalFree(flag);
                            }
                        }
                    }
                }
            }
            Ok(())
        })();
        CloseClipboard();
        result
    }
}

#[cfg(not(windows))]
pub fn copy_to_clipboard(_text: &str, _private: bool) -> Result<(), String> {
    Ok(())
}

pub fn reveal_received_file(name: &str) -> Result<(), String> {
    let path = safe_received_file(name)?;
    if has_custom_folder_handler()
        && let Some(parent) = path.parent()
    {
        return shell_open(parent.as_os_str());
    }
    let mut command = Command::new("explorer.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .arg(format!("/select,{}", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod folder_handler_tests {
    use super::is_custom_folder_handler;

    #[test]
    fn detects_custom_default_file_manager_commands() {
        assert!(is_custom_folder_handler(
            r#""C:\Users\me\AppData\Local\rustyfiles\current\rustyfiles.exe" "%1""#
        ));
        assert!(!is_custom_folder_handler(""));
        assert!(!is_custom_folder_handler(
            r#"%SystemRoot%\Explorer.exe /idlist,%I,%L"#
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_history_preserves_timestamp_package_and_stable_identity() {
        let old = "1793888400000\tkey1\tcom.example.mail\tMail\tProject update\tReview is ready";
        let newer = "1793888460000\tkey2\tcom.example.messages\tMessages\tAvery\tThanks";
        let initial = parse_notifications(old);
        let next = parse_notifications(&format!("{newer}\n{old}\n{old}\nmalformed"));
        assert_eq!(next.len(), 2);
        assert_eq!(next[1].id, initial[0].id);
        assert_eq!(next[1].timestamp_ms, 1_793_888_400_000);
        assert_eq!(next[1].package, "com.example.mail");
        assert_eq!(next[1].app, "Mail");
        assert!(parse_notification("123\tpartial").is_none());
    }

    #[test]
    fn cached_icon_names_match_daemon_and_never_use_untrusted_paths() {
        assert_eq!(icon_cache_name("abc"), "ba7816bf8f01cfea.png");
        let unsafe_name = icon_cache_name("../../some/file");
        assert_eq!(unsafe_name.len(), 20);
        assert!(!unsafe_name.contains('/'));
        assert!(!unsafe_name.contains('\\'));
        assert!(!unsafe_name.contains(".."));
    }

    #[test]
    fn cached_images_have_bounded_decode_dimensions() {
        let mut image = vec![0u8; 33];
        image[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        image[12..16].copy_from_slice(b"IHDR");
        image[16..20].copy_from_slice(&64u32.to_be_bytes());
        image[20..24].copy_from_slice(&64u32.to_be_bytes());
        assert!(small_png(&image));
        image[16..20].copy_from_slice(&65535u32.to_be_bytes());
        assert!(!small_png(&image));
        assert!(!small_png(&[]));
    }

    #[test]
    fn missing_relays_shows_defaults_but_explicit_empty_is_disabled() {
        let mut config = BTreeMap::new();
        let (nodes, mode) = relay_preferences(&config);
        assert_eq!(mode, "default");
        assert_eq!(nodes, split_relays(DEFAULT_RELAYS));
        config.insert("relays".into(), String::new());
        assert_eq!(relay_preferences(&config), (vec![], "off".into()));
        config.insert("relays".into(), "relay.example.org:41113".into());
        assert_eq!(
            relay_preferences(&config),
            (vec!["relay.example.org:41113".into()], "custom".into())
        );
    }

    #[test]
    fn transparency_preferences_preserve_both_endpoints_and_reject_garbage() {
        assert_eq!(normalized_transparency("0"), 0);
        assert_eq!(normalized_transparency("100"), 100);
        assert_eq!(normalized_transparency("42\n"), 42);
        for invalid in ["", "-1", "101", "9999999", "NaN"] {
            assert_eq!(normalized_transparency(invalid), 30);
        }
    }

    #[test]
    fn theme_default_is_dark_without_overriding_user_choice() {
        assert_eq!(normalized_theme(""), "dark");
        assert_eq!(normalized_theme("invalid"), "dark");
        assert_eq!(normalized_theme("system\n"), "system");
        assert_eq!(normalized_theme("light"), "light");
        assert_eq!(normalized_theme("dark"), "dark");
    }

    #[test]
    fn portable_install_owns_its_daemon_and_never_infers_scoop_identity() {
        let dir = std::env::temp_dir().join(format!(
            "conduit-desktop-portable-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let app = dir.join("conduit-desktop.exe");
        let daemon = dir.join("conduit-daemon.exe");
        fs::write(&daemon, []).unwrap();
        assert_eq!(portable_daemon_for(&app), Some(daemon));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn peer_roster_rows_carry_each_devices_route_and_flags() {
        let body = "phone\tMy phone\tphone\tconnected\trelay\ttyo:41113\t1\t1\tlan\n\
                    phone2\tBackup\tphone\tconnected\tlan\t\t1\t0\tlan\t0\n\
                    studio\tStudio\tdesktop\tconnecting\tlan\t\t1\t0\t\t1\nmalformed";
        let peers = parse_peers(body);
        assert_eq!(peers.len(), 3);
        assert_eq!(peers[0].kind, "phone");
        assert!(peers[0].enabled && peers[0].selected && !peers[0].notifications_muted);
        assert_eq!(peers[0].relay, "tyo:41113");
        assert_eq!(peers[0].phone_route, "lan");
        assert!(peers[1].notifications_muted);
        assert_eq!(peers[2].state, "connecting");
        assert!(!peers[2].selected && peers[2].route == "lan" && !peers[2].notifications_muted);
        // A roster is a bounded read, not an unbounded file parse.
        let many = "id\tname\tdesktop\tconnected\tlan\t\t1\t0\t\n".repeat(20);
        assert_eq!(parse_peers(&many).len(), 8);
        assert!(parse_peer("id\tname\ttablet\tconnected\tlan\t\t1\t0\t").is_none());
        for name in [
            "peers.tsv",
            "paired-peers.tsv",
            "selected-peer.txt",
            "doctor.tsv",
            "usb-adb.txt",
            "update-status.txt",
            "battery.txt",
            "elevated-status.txt",
            "plugins.tsv",
            "capabilities.tsv",
        ] {
            assert!(OBSERVED_FILES.contains(&name), "{name} is not observed");
        }
    }

    #[test]
    fn elevated_and_plugin_parsers_round_trip_and_provide_defaults() {
        let mut map = BTreeMap::new();
        map.insert("mode".into(), "adb".into());
        map.insert("sensitive_notifications".into(), "true".into());
        map.insert("background_clipboard".into(), "true".into());
        let elev = parse_elevated_status(&map);
        assert!(elev.is_active());
        assert_eq!(elev.mode_label(), "Enhanced · USB");
        assert!(elev.sensitive_notifications && elev.background_clipboard);

        let slot = parse_plugin_slot(
            "audio-output\tPhone as Audio Output\t0.1.34\tnamed-pipe+iroh\tconduit/plugin/audio-output/1\t1\t1\t0\t1\t\\\\.\\pipe\\Conduit.Plugin.audio-output.v1\tSummary",
        )
        .unwrap();
        assert_eq!(slot.id, "audio-output");
        assert!(slot.installed && slot.enabled && !slot.running && slot.peer_ready);
        assert_eq!(default_plugin_slots().len(), 5);
        assert!(default_capabilities().len() >= 10);

        let apps = parse_phone_apps("WeChat\tcom.tencent.mm\nMail\tcom.android.email\nbad");
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "WeChat");
        assert_eq!(apps[0].package, "com.tencent.mm");

        let mut pstate = BTreeMap::new();
        pstate.insert("media_title".into(), "Midnight City".into());
        pstate.insert("media_playing".into(), "true".into());
        pstate.insert("torch_on".into(), "true".into());
        pstate.insert("volume_pct".into(), "75".into());
        let live = parse_phone_state(&pstate);
        assert!(live.known && live.media_playing && live.torch_on);
        assert_eq!(live.volume_pct, 75);
    }

    #[test]
    fn a_daemon_without_a_roster_still_reports_one_phone() {
        let dir = std::env::temp_dir().join(format!(
            "conduit-desktop-peers-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("peer.txt"), "phone-id").unwrap();
        fs::write(dir.join("peer-name.txt"), "Pixel").unwrap();
        let peer = synthetic_phone_peer(&BTreeMap::new(), &dir, true, false);
        assert_eq!(peer.id, "phone-id");
        assert_eq!(peer.name, "Pixel");
        assert_eq!(peer.kind, "phone");
        assert_eq!(peer.state, "connected");
        assert!(peer.selected);
        let paused = synthetic_phone_peer(&BTreeMap::new(), &dir, false, true);
        assert_eq!(paused.state, "paused");
        assert!(!paused.enabled);
        assert!(!peer.is_desktop());
        let mut pc = peer;
        pc.kind = "desktop".into();
        assert!(pc.is_desktop());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn shared_links_reject_non_web_addresses_before_reaching_the_daemon() {
        assert_eq!(
            share_url("", None).unwrap_err(),
            "Enter a web address to share"
        );
        assert_eq!(
            share_url("not a url", None).unwrap_err(),
            "Share a http, https, or geo: address"
        );
        assert_eq!(
            share_url("file:///C:/secret", None).unwrap_err(),
            "Share a http, https, or geo: address"
        );
        assert!(share_url(&format!("https://example.org/{}", "a".repeat(2048)), None).is_err());
    }

    #[test]
    fn recorded_shared_links_accept_geo_and_4kb_handoff_urls() {
        assert!(is_valid_recorded_shared_url(
            "geo:37.786971,-122.399677?q=Transit+Station"
        ));
        let long_https = format!("https://example.org/{}", "a".repeat(3000));
        assert!(is_valid_recorded_shared_url(&long_https));
        let too_long = format!("https://example.org/{}", "a".repeat(4090));
        assert!(!is_valid_recorded_shared_url(&too_long));
        assert!(!is_valid_recorded_shared_url("geo:"));
        assert!(!is_valid_recorded_shared_url("file:///C:/secret"));
        assert!(!is_valid_recorded_shared_url("geo:1,2\nevil"));
    }

    #[test]
    fn config_keeps_unrelated_keys_and_comments() {
        let output = merge_config(
            "# retained\none=1\ntray_icon=false\nextra=hello",
            &[
                ("tray_icon", "true".into()),
                ("relay_proxy", "system".into()),
            ],
        );
        assert!(
            output.contains("# retained\none=1\ntray_icon=true\nextra=hello\nrelay_proxy=system\n")
        );
    }

    #[test]
    fn rejects_malformed_transfer_and_paths() {
        assert!(parse_transfer("x\toutbound\t0\t1\tqueued\tfile\tdetail").is_none());
        assert!(parse_transfer("aabb\toutbound\t0\t1\tqueued\tfile\tdetail").is_some());
        assert!(
            validate(&Settings {
                relays: vec!["bad;endpoint".into()],
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            validate(&Settings {
                proxy_mode: "invalid".into(),
                ..Default::default()
            })
            .is_err()
        );
    }

    #[test]
    fn clipboard_history_decodes_base64_preview_and_preserves_legacy_plain_preview() {
        let tsv = concat!(
            "clip-1-0\t1700000000000\tin\tOnePlus 12\timage\t241664\tSW1hZ2UgKDIzNiBLQik\t\n",
            "clip-2-1\t1700000001000\tin\tOnePlus 12\timage\t512000\tU2NyZWVuc2hvdA\t\n",
            "clip-3-2\t1700000002000\tout\tLog\ttext\t11\taGVsbG8gd29ybGQ\taGVsbG8gd29ybGQ\n",
            "clip-4-3\t1700000003000\tin\tLegacy\timage\t1024\tImage (1 KB)\t\n",
        );
        let items = parse_clipboard_history(tsv);
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].preview, "Image (236 KB)");
        assert_eq!(items[1].preview, "Screenshot");
        assert_eq!(items[2].preview, "hello world");
        assert_eq!(items[2].text, "hello world");
        assert_eq!(items[3].preview, "Image (1 KB)");
    }
}

#[cfg(all(test, windows))]
mod downloads_dir_tests {
    use super::*;

    #[test]
    fn known_downloads_dir_resolves_existing_folder() {
        let dir =
            known_downloads_dir().expect("SHGetKnownFolderPath(FOLDERID_Downloads) should resolve");
        assert!(
            dir.is_dir(),
            "resolved downloads dir should exist: {}",
            dir.display()
        );
    }
}
