//! Passive phone battery snapshot & threshold alert hysteresis.
//!
//! Receives event-driven `DeviceBattery` frames from Android (zero polling) and persists the
//! latest snapshot atomically to `battery.txt` for `conduit-desktop` and CLI inspection.

#![allow(dead_code)]

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "battery.txt";
pub const DEFAULT_LOW_THRESHOLD: u32 = 15;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub level: u32,
    pub charging: bool,
    pub plugged: String,
    pub temperature_tenths_c: i32,
    pub updated_at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryAlert {
    Low { level: u32 },
    Full,
}

#[derive(Clone, Debug, Default)]
pub struct AlertTracker {
    low_alerted: bool,
    full_alerted: bool,
}

impl AlertTracker {
    pub fn evaluate(
        &mut self,
        snap: &Snapshot,
        alerts_enabled: bool,
        low_threshold: u32,
        full_alert_enabled: bool,
    ) -> Option<BatteryAlert> {
        if !alerts_enabled || snap.level > 100 {
            return None;
        }
        let low_t = low_threshold.clamp(5, 50);
        if snap.charging || snap.level >= low_t.saturating_add(5) {
            self.low_alerted = false;
        }
        if !snap.charging || snap.level <= 95 {
            self.full_alerted = false;
        }
        if !snap.charging && snap.level <= low_t && !self.low_alerted {
            self.low_alerted = true;
            return Some(BatteryAlert::Low { level: snap.level });
        }
        if full_alert_enabled && snap.charging && snap.level >= 100 && !self.full_alerted {
            self.full_alerted = true;
            return Some(BatteryAlert::Full);
        }
        None
    }
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

pub fn write(dir: &Path, snap: &Snapshot) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let ts = if snap.updated_at_ms == 0 {
        now_ms()
    } else {
        snap.updated_at_ms
    };
    let plugged = sanitize_plugged(&snap.plugged);
    let body = format!(
        "level={}\ncharging={}\nplugged={plugged}\ntemperature_tenths_c={}\nupdated_at_ms={ts}\n",
        snap.level.min(100),
        snap.charging,
        snap.temperature_tenths_c,
    );
    let target = path(dir);
    let tmp = dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, body).with_context(|| format!("writing {}", tmp.display()))?;
    if let Err(err) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&target);
        std::fs::rename(&tmp, &target)
            .with_context(|| format!("replacing {} ({err})", target.display()))?;
    }
    Ok(())
}

pub fn read(dir: &Path) -> Option<Snapshot> {
    let body = std::fs::read_to_string(path(dir)).ok()?;
    let mut snap = Snapshot::default();
    let mut saw_level = false;
    for line in body.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "level" => {
                if let Ok(n) = v.trim().parse::<u32>() {
                    snap.level = n.min(100);
                    saw_level = true;
                }
            }
            "charging" => snap.charging = v.trim() == "true",
            "plugged" => snap.plugged = sanitize_plugged(v).to_owned(),
            "temperature_tenths_c" => {
                snap.temperature_tenths_c = v.trim().parse().unwrap_or(0);
            }
            "updated_at_ms" => {
                snap.updated_at_ms = v.trim().parse().unwrap_or(0);
            }
            _ => {}
        }
    }
    saw_level.then_some(snap)
}

pub fn sanitize_plugged(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "ac" => "ac",
        "usb" => "usb",
        "wireless" => "wireless",
        "dock" => "dock",
        _ => "none",
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hysteresis_fires_once_per_cycle() {
        let mut t = AlertTracker::default();
        let s = |level, charging| Snapshot {
            level,
            charging,
            plugged: if charging { "usb" } else { "none" }.into(),
            temperature_tenths_c: 310,
            updated_at_ms: 1,
        };
        assert_eq!(t.evaluate(&s(20, false), true, 15, true), None);
        assert_eq!(
            t.evaluate(&s(15, false), true, 15, true),
            Some(BatteryAlert::Low { level: 15 })
        );
        assert_eq!(t.evaluate(&s(14, false), true, 15, true), None);
        assert_eq!(t.evaluate(&s(18, false), true, 15, true), None);
        // Recharges past hysteresis (+5%) then drops again.
        assert_eq!(t.evaluate(&s(21, false), true, 15, true), None);
        assert_eq!(
            t.evaluate(&s(12, false), true, 15, true),
            Some(BatteryAlert::Low { level: 12 })
        );
        // Full charge fires once until unplugged or <= 95%.
        assert_eq!(
            t.evaluate(&s(100, true), true, 15, true),
            Some(BatteryAlert::Full)
        );
        assert_eq!(t.evaluate(&s(100, true), true, 15, true), None);
        assert_eq!(t.evaluate(&s(99, false), true, 15, true), None);
        assert_eq!(
            t.evaluate(&s(100, true), true, 15, true),
            Some(BatteryAlert::Full)
        );
    }

    #[test]
    fn round_trips_battery_file() {
        let dir =
            std::env::temp_dir().join(format!("conduit-bat-{}-{}", std::process::id(), now_ms()));
        let snap = Snapshot {
            level: 84,
            charging: true,
            plugged: "usb".into(),
            temperature_tenths_c: 325,
            updated_at_ms: 12345,
        };
        write(&dir, &snap).unwrap();
        assert_eq!(read(&dir), Some(snap));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
