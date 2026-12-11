//! On-demand USB ADB loopback tunnel helper for zero-radio direct sync.
//!
//! Reuses the resident daemon's existing Noise XX listener on `127.0.0.1:41112` via
//! `adb reverse tcp:41112 tcp:41112`. Never spawns a background polling loop or a second
//! transport surface.

use anyhow::{bail, Context, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STATUS_FILE: &str = "usb-adb.txt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
    pub model: String,
    pub is_usb: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsbAdbSnapshot {
    pub adb_found: bool,
    pub adb_path: String,
    pub devices: Vec<AdbDevice>,
    pub active_serial: String,
    pub active_model: String,
    pub reverse_active: bool,
    pub port: u16,
    pub summary: String,
    pub updated_ms: u64,
}

pub fn find_adb() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("CONDUIT_ADB") {
        let path = PathBuf::from(explicit.trim());
        if path.is_file() {
            return Some(path);
        }
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for entry in std::env::split_paths(&path_env) {
            let candidate = entry.join("adb.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let mut fallbacks = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        fallbacks.push(
            PathBuf::from(local)
                .join("Android")
                .join("Sdk")
                .join("platform-tools")
                .join("adb.exe"),
        );
    }
    if let Ok(home) = std::env::var("USERPROFILE") {
        let home = PathBuf::from(home);
        fallbacks.push(home.join("scoop").join("shims").join("adb.exe"));
        fallbacks.push(
            home.join("scoop")
                .join("apps")
                .join("adb")
                .join("current")
                .join("platform-tools")
                .join("adb.exe"),
        );
    }
    fallbacks.push(PathBuf::from(
        r"C:\Program Files\Android\platform-tools\adb.exe",
    ));
    fallbacks.into_iter().find(|path| path.is_file())
}

pub fn parse_devices_output(text: &str) -> Vec<AdbDevice> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };
        let mut model = String::new();
        for token in parts {
            if let Some(value) = token.strip_prefix("model:") {
                model = value.replace('_', " ");
            }
        }
        // Exclude TCP/mDNS wireless ADB serials so USB tunnel setup targets wired devices.
        let is_usb = !serial.contains(':') && !serial.contains("._adb");
        out.push(AdbDevice {
            serial: serial.to_owned(),
            state: state.to_owned(),
            model,
            is_usb,
        });
    }
    out
}

pub fn parse_reverse_list(text: &str, port: u16) -> bool {
    let needle = format!("tcp:{port}");
    text.lines().any(|line| {
        let mut matches = line.split_whitespace().filter(|tok| *tok == needle);
        matches.next().is_some() && matches.next().is_some()
    })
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

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn one_line(value: &str) -> String {
    value.replace(['\t', '\r', '\n'], " ").trim().to_owned()
}

pub fn write_snapshot(dir: &Path, snap: &UsbAdbSnapshot) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let usb_count = snap.devices.iter().filter(|d| d.is_usb).count();
    let body = format!(
        "adb_found={}\nadb_path={}\ndevice_count={}\nactive_serial={}\nactive_model={}\nreverse_active={}\nport={}\nsummary={}\nupdated_ms={}\n",
        snap.adb_found,
        one_line(&snap.adb_path),
        usb_count,
        one_line(&snap.active_serial),
        one_line(&snap.active_model),
        snap.reverse_active,
        snap.port,
        one_line(&snap.summary),
        snap.updated_ms,
    );
    let path = dir.join(STATUS_FILE);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!("usb-adb.{}.{}.tmp", std::process::id(), seq));
    std::fs::write(&temp, body).with_context(|| format!("writing {}", temp.display()))?;
    if let Err(err) = std::fs::rename(&temp, &path) {
        let _ = std::fs::remove_file(&temp);
        return Err(err)
            .with_context(|| format!("moving {} to {}", temp.display(), path.display()));
    }
    Ok(())
}

fn select_target<'a>(devices: &'a [AdbDevice], explicit: Option<&str>) -> Result<&'a AdbDevice> {
    if let Some(serial) = explicit {
        let serial = serial.trim();
        let dev = devices
            .iter()
            .find(|d| d.serial == serial)
            .with_context(|| format!("ADB device {serial:?} was not found"))?;
        if dev.state != "device" {
            bail!(
                "ADB device {} is {} — unlock the phone and accept USB debugging",
                dev.serial,
                dev.state
            );
        }
        return Ok(dev);
    }
    if let Some(dev) = devices.iter().find(|d| d.is_usb && d.state == "device") {
        return Ok(dev);
    }
    if let Some(dev) = devices.iter().find(|d| d.is_usb) {
        bail!(
            "USB device {} is {} — unlock the phone and approve USB debugging",
            dev.serial,
            dev.state
        );
    }
    bail!("No USB Android device detected — connect via USB and enable USB debugging")
}

fn pick_inspected_device<'a>(
    devices: &'a [AdbDevice],
    mut has_tunnel: impl FnMut(&str) -> bool,
) -> Option<(&'a AdbDevice, bool)> {
    let mut first_ready_usb = None;
    for dev in devices.iter().filter(|d| d.is_usb && d.state == "device") {
        if first_ready_usb.is_none() {
            first_ready_usb = Some(dev);
        }
        if has_tunnel(&dev.serial) {
            return Some((dev, true));
        }
    }
    for dev in devices.iter().filter(|d| !d.is_usb && d.state == "device") {
        if has_tunnel(&dev.serial) {
            return Some((dev, true));
        }
    }
    first_ready_usb.map(|dev| (dev, false))
}

pub fn inspect(dir: &Path, port: u16) -> UsbAdbSnapshot {
    let updated_ms = now_ms();
    let Some(adb) = find_adb() else {
        let snap = UsbAdbSnapshot {
            adb_found: false,
            port,
            summary: "adb.exe not found (install Android platform-tools or set CONDUIT_ADB)"
                .to_owned(),
            updated_ms,
            ..Default::default()
        };
        let _ = write_snapshot(dir, &snap);
        return snap;
    };
    let adb_path = adb.display().to_string();
    let devices = match run_adb(&adb, &["devices", "-l"]) {
        Ok(out) => parse_devices_output(&out),
        Err(err) => {
            let snap = UsbAdbSnapshot {
                adb_found: true,
                adb_path,
                port,
                summary: format!("adb devices failed: {err}"),
                updated_ms,
                ..Default::default()
            };
            let _ = write_snapshot(dir, &snap);
            return snap;
        }
    };
    let chosen = pick_inspected_device(&devices, |serial| {
        run_adb(&adb, &["-s", serial, "reverse", "--list"])
            .map(|out| parse_reverse_list(&out, port))
            .unwrap_or(false)
    });
    let (active_serial, active_model, reverse_active, summary) = if let Some((dev, active)) = chosen
    {
        let label = if dev.model.is_empty() {
            dev.serial.clone()
        } else {
            format!("{} ({})", dev.model, dev.serial)
        };
        let summary = if active && dev.is_usb {
            format!("Connected to {label} over USB cable")
        } else if active {
            format!("Connected to {label} over ADB tunnel")
        } else {
            format!("{label} detected over USB · Ready to link")
        };
        (dev.serial.clone(), dev.model.clone(), active, summary)
    } else if let Some(unauth) = devices.iter().find(|d| d.is_usb) {
        (
            unauth.serial.clone(),
            unauth.model.clone(),
            false,
            format!(
                "USB device {} is {} — approve USB debugging on the phone",
                unauth.serial, unauth.state
            ),
        )
    } else {
        (
            String::new(),
            String::new(),
            false,
            "No USB Android device connected".to_owned(),
        )
    };
    let snap = UsbAdbSnapshot {
        adb_found: true,
        adb_path,
        devices,
        active_serial,
        active_model,
        reverse_active,
        port,
        summary,
        updated_ms,
    };
    let _ = write_snapshot(dir, &snap);
    snap
}

pub fn setup(dir: &Path, serial: Option<&str>, port: u16) -> Result<UsbAdbSnapshot> {
    let adb = find_adb().context(
        "adb.exe was not found on PATH or standard SDK locations; install Android platform-tools",
    )?;
    let devices = parse_devices_output(&run_adb(&adb, &["devices", "-l"])?);
    let target = select_target(&devices, serial)?;
    let spec = format!("tcp:{port}");
    run_adb(&adb, &["-s", &target.serial, "reverse", &spec, &spec])?;
    Ok(inspect(dir, port))
}

pub fn clear(dir: &Path, serial: Option<&str>, port: u16) -> Result<UsbAdbSnapshot> {
    let adb = find_adb().context("adb.exe was not found")?;
    let devices = parse_devices_output(&run_adb(&adb, &["devices", "-l"])?);
    let spec = format!("tcp:{port}");
    if let Some(serial) = serial {
        let _ = run_adb(&adb, &["-s", serial.trim(), "reverse", "--remove", &spec]);
    } else {
        for dev in devices.iter().filter(|d| d.state == "device") {
            let _ = run_adb(&adb, &["-s", &dev.serial, "reverse", "--remove", &spec]);
        }
    }
    Ok(inspect(dir, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_usb_and_excludes_wireless_adb_entries() {
        let raw = "* daemon not running; starting now at tcp:5037\nList of devices attached\n1A2B3C4D               device product:panther model:Pixel_7 device:panther transport_id:2\n192.168.1.50:5555      device product:panther model:Pixel_7 transport_id:3\nadb-XYZ._adb-tls-connect._tcp device model:OnePlus_13\n99887766               unauthorized transport_id:4\n";
        let devices = parse_devices_output(raw);
        assert_eq!(devices.len(), 4);
        assert!(devices[0].is_usb);
        assert_eq!(devices[0].model, "Pixel 7");
        assert_eq!(devices[0].state, "device");
        assert!(!devices[1].is_usb);
        assert!(!devices[2].is_usb);
        assert!(devices[3].is_usb);
        assert_eq!(devices[3].state, "unauthorized");
    }

    #[test]
    fn detects_matching_reverse_port_mapping() {
        let list = "UsbFfs tcp:41112 tcp:41112\nUsbFfs tcp:8080 tcp:8080\n";
        assert!(parse_reverse_list(list, 41112));
        assert!(!parse_reverse_list(list, 41113));
        assert!(!parse_reverse_list("UsbFfs tcp:41112 tcp:9000\n", 41112));
    }

    #[test]
    fn writes_atomic_usb_adb_status_file() {
        let dir = std::env::temp_dir().join(format!(
            "conduit-usb-adb-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let snap = UsbAdbSnapshot {
            adb_found: true,
            adb_path: r"C:Androidadb.exe".into(),
            devices: vec![AdbDevice {
                serial: "ABC123".into(),
                state: "device".into(),
                model: "OnePlus 13".into(),
                is_usb: true,
            }],
            active_serial: "ABC123".into(),
            active_model: "OnePlus 13".into(),
            reverse_active: true,
            port: 41112,
            summary: "USB tunnel active".into(),
            updated_ms: 12345,
        };
        write_snapshot(&dir, &snap).unwrap();
        let text = std::fs::read_to_string(dir.join(STATUS_FILE)).unwrap();
        assert!(text.contains("adb_found=true\n"));
        assert!(text.contains("reverse_active=true\n"));
        assert!(text.contains("active_serial=ABC123\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn picks_second_usb_or_explicit_wireless_device_with_active_tunnel() {
        let devices = vec![
            AdbDevice {
                serial: "USB-A".into(),
                state: "device".into(),
                model: "Pixel 7".into(),
                is_usb: true,
            },
            AdbDevice {
                serial: "USB-B".into(),
                state: "device".into(),
                model: "OnePlus 13".into(),
                is_usb: true,
            },
            AdbDevice {
                serial: "192.168.1.50:5555".into(),
                state: "device".into(),
                model: "Pixel Wireless".into(),
                is_usb: false,
            },
        ];
        let (dev, active) = pick_inspected_device(&devices, |s| s == "USB-B").unwrap();
        assert_eq!(dev.serial, "USB-B");
        assert!(active);

        let (wdev, wactive) =
            pick_inspected_device(&devices, |s| s == "192.168.1.50:5555").unwrap();
        assert_eq!(wdev.serial, "192.168.1.50:5555");
        assert!(wactive);

        let (idle, iactive) = pick_inspected_device(&devices, |serial| serial.is_empty()).unwrap();
        assert_eq!(idle.serial, "USB-A");
        assert!(!iactive);
        assert!(pick_inspected_device(&devices[2..], |serial| serial.is_empty()).is_none());
    }
}
