//! On-demand non-root Elevated mode helper (USB ADB, Wireless Debugging, and Shizuku detection).
//!
//! Grants Android AppOps and power exemptions (`RECEIVE_SENSITIVE_NOTIFICATIONS`,
//! `READ_CLIPBOARD_IN_BACKGROUND`, Doze whitelist, and Accessibility clipboard service)
//! for `com.conduit.sync` in a single explicit user-triggered pass. Zero background polling.

use anyhow::{bail, Context, Result};
use std::collections::BTreeMap;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::usb_adb::{self, AdbDevice};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const STATUS_FILE: &str = "elevated-status.txt";
const ANDROID_PACKAGE: &str = "com.conduit.sync";
const ACCESSIBILITY_COMPONENT: &str =
    "com.conduit.sync/com.conduit.sync.ClipboardAccessibilityService";
const SHIZUKU_PACKAGE: &str = "moe.shizuku.privileged.api";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ElevatedSnapshot {
    pub adb_found: bool,
    pub target_serial: String,
    pub target_model: String,
    /// `"none"`, `"adb"`, `"wireless_adb"`, `"shizuku"`, or `"lsposed"`.
    pub mode: String,
    pub sensitive_notifications: bool,
    pub background_clipboard: bool,
    pub accessibility_enabled: bool,
    pub doze_whitelisted: bool,
    pub shizuku_installed: bool,
    pub summary: String,
    pub updated_ms: u64,
}

impl ElevatedSnapshot {
    pub fn is_elevated(&self) -> bool {
        !self.mode.is_empty() && self.mode != "none"
    }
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

fn run_adb(adb: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new(adb)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .with_context(|| format!("running {} {}", adb.display(), args.join(" ")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        bail!(
            "adb {} failed: {}",
            args.join(" "),
            if detail.is_empty() {
                "unknown error".to_owned()
            } else {
                detail
            }
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn validate_wireless_endpoint(endpoint: &str) -> Result<String> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.chars().any(char::is_control) {
        bail!("Enter Wireless Debugging address as host:port (for example 192.168.1.25:38945)");
    }
    let (host, port_str) = trimmed
        .rsplit_once(':')
        .context("Wireless Debugging endpoint must include :port")?;
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-'))
    {
        bail!("Invalid Wireless Debugging host {host:?}");
    }
    let port: u16 = port_str
        .trim()
        .parse()
        .context("Wireless Debugging port must be 1..65535")?;
    if port == 0 {
        bail!("Wireless Debugging port must not be 0");
    }
    Ok(trimmed.to_owned())
}

pub fn validate_pairing_code(code: &str) -> Result<String> {
    let digits: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() != 6 {
        bail!("Wireless Debugging pairing code must be 6 digits");
    }
    Ok(digits)
}

pub fn parse_appops_allowed(output: &str) -> bool {
    output.lines().any(|line| {
        let lower = line.trim().to_ascii_lowercase();
        lower.contains(": allow") || lower.ends_with("allow")
    })
}

pub fn merge_accessibility_services(existing: &str, component: &str) -> String {
    let cleaned = existing.trim();
    if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("null") {
        return component.to_owned();
    }
    let mut parts: Vec<&str> = cleaned
        .split(':')
        .map(str::trim)
        .filter(|entry| !entry.is_empty() && !entry.eq_ignore_ascii_case("null"))
        .collect();
    if !parts.contains(&component) {
        parts.push(component);
    }
    parts.join(":")
}

fn select_any_device<'a>(
    devices: &'a [AdbDevice],
    explicit: Option<&str>,
) -> Result<&'a AdbDevice> {
    if let Some(serial) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        let found = devices
            .iter()
            .find(|d| d.serial == serial)
            .with_context(|| format!("ADB device {serial:?} not found"))?;
        if found.state != "device" {
            bail!(
                "ADB device {} is {} — approve debugging on your phone first",
                found.serial,
                found.state
            );
        }
        return Ok(found);
    }
    if let Some(usb) = devices.iter().find(|d| d.is_usb && d.state == "device") {
        return Ok(usb);
    }
    if let Some(wireless) = devices.iter().find(|d| d.state == "device") {
        return Ok(wireless);
    }
    if let Some(pending) = devices.first() {
        bail!(
            "ADB device {} is {} — unlock your phone and approve debugging",
            pending.serial,
            pending.state
        );
    }
    bail!(
        "No Android device connected over USB or Wireless Debugging — connect USB or pair Wireless Debugging first"
    )
}

pub fn write_snapshot(dir: &Path, snap: &ElevatedSnapshot) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let body = format!(
        "adb_found={}\ntarget_serial={}\ntarget_model={}\nmode={}\nsensitive_notifications={}\nbackground_clipboard={}\naccessibility_enabled={}\ndoze_whitelisted={}\nshizuku_installed={}\nsummary={}\nupdated_ms={}\n",
        snap.adb_found,
        one_line(&snap.target_serial),
        one_line(&snap.target_model),
        one_line(&snap.mode),
        snap.sensitive_notifications,
        snap.background_clipboard,
        snap.accessibility_enabled,
        snap.doze_whitelisted,
        snap.shizuku_installed,
        one_line(&snap.summary),
        snap.updated_ms,
    );
    let path = dir.join(STATUS_FILE);
    let temp = dir.join("elevated-status.txt.tmp");
    std::fs::write(&temp, body).with_context(|| format!("writing {}", temp.display()))?;
    std::fs::rename(&temp, &path)
        .with_context(|| format!("moving {} to {}", temp.display(), path.display()))
}

pub fn read_cached(dir: &Path) -> ElevatedSnapshot {
    let Ok(text) = std::fs::read_to_string(dir.join(STATUS_FILE)) else {
        return ElevatedSnapshot {
            mode: "none".to_owned(),
            ..Default::default()
        };
    };
    parse_snapshot(&text)
}

pub fn parse_snapshot(text: &str) -> ElevatedSnapshot {
    let map: BTreeMap<&str, &str> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect();
    let get = |k: &str| map.get(k).copied().unwrap_or_default().to_owned();
    let flag = |k: &str| matches!(map.get(k).copied(), Some("true" | "1"));
    let mode = {
        let m = get("mode");
        if m.is_empty() {
            "none".to_owned()
        } else {
            m
        }
    };
    ElevatedSnapshot {
        adb_found: flag("adb_found"),
        target_serial: get("target_serial"),
        target_model: get("target_model"),
        mode,
        sensitive_notifications: flag("sensitive_notifications"),
        background_clipboard: flag("background_clipboard"),
        accessibility_enabled: flag("accessibility_enabled"),
        doze_whitelisted: flag("doze_whitelisted"),
        shizuku_installed: flag("shizuku_installed"),
        summary: get("summary"),
        updated_ms: get("updated_ms").parse().unwrap_or(0),
    }
}

pub fn record_peer_elevated(
    dir: &Path,
    peer_mode: &str,
    background_clipboard: bool,
    sensitive_notifications: bool,
) {
    let mut snap = read_cached(dir);
    let cleaned = match peer_mode.trim() {
        "adb" | "wireless_adb" | "shizuku" | "lsposed" => peer_mode.trim(),
        _ => "none",
    };
    if cleaned != "none" || snap.mode == "none" {
        snap.mode = cleaned.to_owned();
    }
    snap.background_clipboard |= background_clipboard;
    snap.sensitive_notifications |= sensitive_notifications;
    if snap.summary.is_empty() || cleaned != "none" {
        snap.summary = if cleaned != "none" {
            "Enhanced access is active on your phone for verification codes and clipboard."
                .to_owned()
        } else {
            "Standard phone access is active.".to_owned()
        };
    }
    snap.updated_ms = now_ms();
    let _ = write_snapshot(dir, &snap);
}

pub fn inspect(dir: &Path) -> ElevatedSnapshot {
    let updated_ms = now_ms();
    let previous = read_cached(dir);
    let Some(adb) = usb_adb::find_adb() else {
        let snap = ElevatedSnapshot {
            adb_found: false,
            mode: previous.mode,
            sensitive_notifications: previous.sensitive_notifications,
            background_clipboard: previous.background_clipboard,
            summary:
                "adb.exe not found — install Android platform-tools (`scoop install adb`) for one-click Elevated unlock"
                    .to_owned(),
            updated_ms,
            ..Default::default()
        };
        let _ = write_snapshot(dir, &snap);
        return snap;
    };
    let devices = match run_adb(&adb, &["devices", "-l"]) {
        Ok(out) => usb_adb::parse_devices_output(&out),
        Err(err) => {
            let snap = ElevatedSnapshot {
                adb_found: true,
                mode: previous.mode,
                summary: format!("Could not query ADB devices: {err}"),
                updated_ms,
                ..previous
            };
            let _ = write_snapshot(dir, &snap);
            return snap;
        }
    };
    let Ok(target) = select_any_device(&devices, None) else {
        let detail = if let Some(unauth) = devices.first() {
            format!(
                "ADB device {} is {} — approve debugging on your phone",
                unauth.serial, unauth.state
            )
        } else if previous.is_elevated() {
            "Enhanced access stays active on your phone — no cable needed until restart.".to_owned()
        } else {
            "Connect your phone once over USB or Wi-Fi to unlock verification codes and clipboard."
                .to_owned()
        };
        let snap = ElevatedSnapshot {
            adb_found: true,
            summary: detail,
            updated_ms,
            ..previous
        };
        let _ = write_snapshot(dir, &snap);
        return snap;
    };

    let s = target.serial.as_str();
    let sensitive_notifications = run_adb(
        &adb,
        &[
            "-s",
            s,
            "shell",
            "cmd",
            "appops",
            "get",
            ANDROID_PACKAGE,
            "RECEIVE_SENSITIVE_NOTIFICATIONS",
        ],
    )
    .map(|out| parse_appops_allowed(&out))
    .unwrap_or(false);

    let background_clipboard = run_adb(
        &adb,
        &[
            "-s",
            s,
            "shell",
            "cmd",
            "appops",
            "get",
            ANDROID_PACKAGE,
            "READ_CLIPBOARD_IN_BACKGROUND",
        ],
    )
    .map(|out| parse_appops_allowed(&out))
    .unwrap_or(false);

    let accessibility_enabled = run_adb(
        &adb,
        &[
            "-s",
            s,
            "shell",
            "settings",
            "get",
            "secure",
            "enabled_accessibility_services",
        ],
    )
    .map(|out| out.contains(ACCESSIBILITY_COMPONENT))
    .unwrap_or(false);

    let doze_whitelisted = run_adb(
        &adb,
        &["-s", s, "shell", "dumpsys", "deviceidle", "whitelist"],
    )
    .map(|out| out.contains(ANDROID_PACKAGE))
    .unwrap_or(false);

    let shizuku_installed = run_adb(&adb, &["-s", s, "shell", "pm", "path", SHIZUKU_PACKAGE])
        .map(|out| out.contains("package:"))
        .unwrap_or(false);

    let any_elevated = sensitive_notifications || background_clipboard;
    let mode = if any_elevated {
        if target.is_usb {
            "adb".to_owned()
        } else {
            "wireless_adb".to_owned()
        }
    } else if shizuku_installed {
        "shizuku".to_owned()
    } else {
        "none".to_owned()
    };

    let label = if target.model.is_empty() {
        "connected phone".to_owned()
    } else {
        target.model.replace('_', " ")
    };
    let summary = if any_elevated {
        format!(
            "Enhanced access is active on {label} — verification codes and background clipboard unlocked."
        )
    } else {
        format!("Connected to {label} — click Unlock phone access to enable enhanced sync.")
    };

    let snap = ElevatedSnapshot {
        adb_found: true,
        target_serial: target.serial.clone(),
        target_model: target.model.clone(),
        mode,
        sensitive_notifications,
        background_clipboard,
        accessibility_enabled,
        doze_whitelisted,
        shizuku_installed,
        summary,
        updated_ms,
    };
    let _ = write_snapshot(dir, &snap);
    snap
}

pub fn grant(dir: &Path, explicit_serial: Option<&str>) -> Result<ElevatedSnapshot> {
    let adb = usb_adb::find_adb().context(
        "adb.exe was not found on PATH or standard SDK/Scoop locations; install Android platform-tools first",
    )?;
    let devices = usb_adb::parse_devices_output(&run_adb(&adb, &["devices", "-l"])?);
    let target = select_any_device(&devices, explicit_serial)?;
    let s = target.serial.as_str();

    // Verify Conduit is installed on the target phone before mutating AppOps.
    let pkg_out = run_adb(&adb, &["-s", s, "shell", "pm", "path", ANDROID_PACKAGE]);
    let pkg_check = pkg_out.unwrap_or_default();
    if !pkg_check.contains("package:") {
        bail!("Conduit (`{ANDROID_PACKAGE}`) is not installed on {s}");
    }

    // 1. Android 15+ sensitive OTP / notification content mirror unlock.
    let _ = run_adb(
        &adb,
        &[
            "-s",
            s,
            "shell",
            "cmd",
            "appops",
            "set",
            ANDROID_PACKAGE,
            "RECEIVE_SENSITIVE_NOTIFICATIONS",
            "allow",
        ],
    );

    // 2. Background clipboard read AppOp + All-files storage access for Remote Storage Browse.
    let _ = run_adb(
        &adb,
        &[
            "-s",
            s,
            "shell",
            "cmd",
            "appops",
            "set",
            ANDROID_PACKAGE,
            "READ_CLIPBOARD_IN_BACKGROUND",
            "allow",
        ],
    );
    let _ = run_adb(
        &adb,
        &[
            "-s",
            s,
            "shell",
            "cmd",
            "appops",
            "set",
            ANDROID_PACKAGE,
            "MANAGE_EXTERNAL_STORAGE",
            "allow",
        ],
    );

    // 3. Runtime notification, telephony, SMS & camera permissions + Doze battery whitelist.
    for perm in [
        "android.permission.POST_NOTIFICATIONS",
        "android.permission.READ_MEDIA_IMAGES",
        "android.permission.CALL_PHONE",
        "android.permission.READ_PHONE_STATE",
        "android.permission.ANSWER_PHONE_CALLS",
        "android.permission.SEND_SMS",
        "android.permission.CAMERA",
    ] {
        let _ = run_adb(
            &adb,
            &["-s", s, "shell", "pm", "grant", ANDROID_PACKAGE, perm],
        );
    }
    let _ = run_adb(
        &adb,
        &[
            "-s",
            s,
            "shell",
            "cmd",
            "appops",
            "set",
            ANDROID_PACKAGE,
            "SEND_SMS",
            "allow",
        ],
    );
    let _ = run_adb(
        &adb,
        &[
            "-s",
            s,
            "shell",
            "dumpsys",
            "deviceidle",
            "whitelist",
            &format!("+{ANDROID_PACKAGE}"),
        ],
    );

    // 4. Preserve existing Accessibility services while enabling Conduit's lightweight fallback.
    if let Ok(existing) = run_adb(
        &adb,
        &[
            "-s",
            s,
            "shell",
            "settings",
            "get",
            "secure",
            "enabled_accessibility_services",
        ],
    ) {
        let merged = merge_accessibility_services(&existing, ACCESSIBILITY_COMPONENT);
        let _ = run_adb(
            &adb,
            &[
                "-s",
                s,
                "shell",
                "settings",
                "put",
                "secure",
                "enabled_accessibility_services",
                &merged,
            ],
        );
        let _ = run_adb(
            &adb,
            &[
                "-s",
                s,
                "shell",
                "settings",
                "put",
                "secure",
                "accessibility_enabled",
                "1",
            ],
        );
    }

    Ok(inspect(dir))
}

pub fn wireless_pair(dir: &Path, endpoint: &str, code: &str) -> Result<String> {
    let endpoint = validate_wireless_endpoint(endpoint)?;
    let code = validate_pairing_code(code)?;
    let adb = usb_adb::find_adb().context("adb.exe not found")?;
    let out = run_adb(&adb, &["pair", &endpoint, &code])?;
    let _ = inspect(dir);
    Ok(one_line(&out))
}

pub fn wireless_connect(dir: &Path, endpoint: &str) -> Result<ElevatedSnapshot> {
    let endpoint = validate_wireless_endpoint(endpoint)?;
    let adb = usb_adb::find_adb().context("adb.exe not found")?;
    let _ = run_adb(&adb, &["connect", &endpoint])?;
    Ok(inspect(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_accessibility_services_idempotently() {
        assert_eq!(
            merge_accessibility_services("null\n", ACCESSIBILITY_COMPONENT),
            ACCESSIBILITY_COMPONENT
        );
        assert_eq!(
            merge_accessibility_services("", ACCESSIBILITY_COMPONENT),
            ACCESSIBILITY_COMPONENT
        );
        let existing = "com.example.other/.Svc";
        let merged = merge_accessibility_services(existing, ACCESSIBILITY_COMPONENT);
        assert_eq!(
            merged,
            format!("com.example.other/.Svc:{ACCESSIBILITY_COMPONENT}")
        );
        assert_eq!(
            merge_accessibility_services(&merged, ACCESSIBILITY_COMPONENT),
            merged
        );
    }

    #[test]
    fn parses_appops_allow_modes_strictly() {
        assert!(parse_appops_allowed(
            "Uid mode: RECEIVE_SENSITIVE_NOTIFICATIONS: allow\n"
        ));
        assert!(parse_appops_allowed(
            "READ_CLIPBOARD_IN_BACKGROUND: allow; time=+2m10s ago\n"
        ));
        assert!(!parse_appops_allowed(
            "READ_CLIPBOARD_IN_BACKGROUND: ignore\n"
        ));
        assert!(!parse_appops_allowed("No operations.\n"));
    }

    #[test]
    fn validates_wireless_endpoints_and_pairing_codes() {
        assert_eq!(
            validate_wireless_endpoint(" 192.168.1.42:39123 ").unwrap(),
            "192.168.1.42:39123"
        );
        assert!(validate_wireless_endpoint("192.168.1.42").is_err());
        assert!(validate_wireless_endpoint("192.168.1.42:0").is_err());
        assert!(validate_wireless_endpoint("bad host:5555").is_err());
        assert_eq!(validate_pairing_code("123-456").unwrap(), "123456");
        assert!(validate_pairing_code("12345").is_err());
    }

    #[test]
    fn round_trips_elevated_status_file() {
        let dir = std::env::temp_dir().join(format!(
            "conduit-elevated-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let snap = ElevatedSnapshot {
            adb_found: true,
            target_serial: "192.168.1.42:40555".into(),
            target_model: "OnePlus 13".into(),
            mode: "wireless_adb".into(),
            sensitive_notifications: true,
            background_clipboard: true,
            accessibility_enabled: true,
            doze_whitelisted: true,
            shizuku_installed: true,
            summary: "Elevated permissions active".into(),
            updated_ms: 99_123,
        };
        write_snapshot(&dir, &snap).unwrap();
        let loaded = read_cached(&dir);
        assert_eq!(loaded, snap);
        assert!(loaded.is_elevated());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
