//! Tiny user-owned daemon configuration.
//!
//! No watcher, no reload thread and no registry maze: the daemon reads this once at startup.
//! Environment variables remain explicit development/backward-compatible overrides.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

const FILE: &str = "config.txt";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    /// `None`: not configured in the file. `Some("")`: explicitly disable Relay parking.
    pub relays: Option<String>,
    /// Empty means direct Relay dial.
    pub relay_proxy: Option<String>,
    /// `None` preserves the product default (shown). The tray is event-driven and adds no poll.
    pub tray_icon: Option<bool>,
    /// Empty or absent means the Windows Downloads known folder.
    pub receive_dir: Option<String>,
    /// Zero disables age cleanup; the bounded record count still applies.
    pub notification_retention_days: Option<u32>,
    /// `None` defaults to `true`: automatically copy detected OTP codes to the PC clipboard.
    pub auto_copy_otp: Option<bool>,
    /// `None` defaults to `true`: enable iroh QUIC WAN transport (hole-punching + iroh relays).
    pub iroh_enabled: Option<bool>,
    /// Optional custom HTTP/HTTPS iroh relay URLs (semicolon/comma separated).
    pub iroh_relays: Option<String>,
    /// `None` defaults to `false`: opt-in Windows Ctrl+C (CF_HDROP) file clipboard bridge.
    pub clipboard_files: Option<bool>,
    /// `None` defaults to `false`: opt-in LocalSend v2.1 LAN interop (UDP/HTTP 53317).
    pub localsend_enabled: Option<bool>,
    /// `None` defaults to `true`: show passive low/full phone battery alerts on Windows.
    pub battery_alerts: Option<bool>,
    /// Low battery alert threshold percentage (default 15, clamped 5..=50).
    pub battery_low_threshold: Option<u32>,
    /// `None` defaults to `true`: notify once when phone reaches 100% while charging.
    pub battery_full_alert: Option<bool>,
    /// Semicolon-separated enabled out-of-process add-on slot IDs.
    pub enabled_plugins: Option<String>,
    /// `None` defaults to `true`: show a Conduit Hero preview toast when another desktop syncs an image.
    pub image_preview_toasts: Option<bool>,
}

impl Config {
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        parse(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn save(&self, dir: &Path) -> Result<PathBuf> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let path = dir.join(FILE);
        let mut body = String::new();
        if let Some(value) = &self.relays {
            body.push_str("relays=");
            body.push_str(value);
            body.push('\n');
        }
        if let Some(value) = &self.relay_proxy {
            body.push_str("relay_proxy=");
            body.push_str(value);
            body.push('\n');
        }
        if let Some(value) = self.tray_icon {
            body.push_str("tray_icon=");
            body.push_str(if value { "true" } else { "false" });
            body.push('\n');
        }
        if let Some(value) = &self.receive_dir {
            body.push_str("receive_dir=");
            body.push_str(value);
            body.push('\n');
        }
        if let Some(days) = self.notification_retention_days {
            body.push_str(&format!("notification_retention_days={days}\n"));
        }
        if let Some(value) = self.auto_copy_otp {
            body.push_str("auto_copy_otp=");
            body.push_str(if value { "true" } else { "false" });
            body.push('\n');
        }
        if let Some(value) = self.iroh_enabled {
            body.push_str("iroh_enabled=");
            body.push_str(if value { "true" } else { "false" });
            body.push('\n');
        }
        if let Some(value) = &self.iroh_relays {
            body.push_str("iroh_relays=");
            body.push_str(value);
            body.push('\n');
        }
        if let Some(value) = self.clipboard_files {
            body.push_str("clipboard_files=");
            body.push_str(if value { "true" } else { "false" });
            body.push('\n');
        }
        if let Some(value) = self.localsend_enabled {
            body.push_str("localsend_enabled=");
            body.push_str(if value { "true" } else { "false" });
            body.push('\n');
        }
        if let Some(value) = self.battery_alerts {
            body.push_str("battery_alerts=");
            body.push_str(if value { "true" } else { "false" });
            body.push('\n');
        }
        if let Some(value) = self.battery_low_threshold {
            body.push_str(&format!("battery_low_threshold={value}\n"));
        }
        if let Some(value) = self.battery_full_alert {
            body.push_str("battery_full_alert=");
            body.push_str(if value { "true" } else { "false" });
            body.push('\n');
        }
        if let Some(value) = &self.enabled_plugins {
            body.push_str("enabled_plugins=");
            body.push_str(value);
            body.push('\n');
        }
        if let Some(value) = self.image_preview_toasts {
            body.push_str("image_preview_toasts=");
            body.push_str(if value { "true" } else { "false" });
            body.push('\n');
        }
        static SAVE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let seq = SAVE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = dir.join(format!("config.{}.{}.tmp", std::process::id(), seq));
        std::fs::write(&tmp, body).with_context(|| format!("writing {}", tmp.display()))?;
        if let Err(err) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err).with_context(|| format!("publishing {}", path.display()));
        }
        Ok(path)
    }

    pub fn resolved_relays(&self, default: &str) -> Vec<String> {
        let source = match std::env::var("CONDUIT_RELAYS") {
            Ok(value) => value,
            Err(_) => match &self.relays {
                Some(value) => value.clone(),
                None => std::env::var("CONDUIT_RELAY").unwrap_or_else(|_| default.to_string()),
            },
        };
        let relays = split_relays(&source);
        if legacy_default_relays(&relays) {
            split_relays(default)
        } else {
            relays
        }
    }

    pub fn resolved_proxy(&self) -> Option<String> {
        let value = std::env::var("CONDUIT_RELAY_PROXY")
            .ok()
            .or_else(|| self.relay_proxy.clone())?;
        let value = value.trim();
        if value.is_empty() {
            None
        } else if value.eq_ignore_ascii_case("system") {
            system_socks5_proxy()
        } else {
            Some(value.to_owned())
        }
    }

    /// Resolves an HTTP/HTTPS proxy URL suitable for `iroh` (which uses HTTP CONNECT
    /// rather than SOCKS5). Windows system proxy mixed ports (e.g. `127.0.0.1:7890`)
    /// are mapped to `http://127.0.0.1:7890`.
    pub fn resolved_http_proxy(&self) -> Option<String> {
        let value = std::env::var("CONDUIT_RELAY_PROXY")
            .ok()
            .or_else(|| self.relay_proxy.clone())?;
        let value = value.trim();
        if value.is_empty() {
            None
        } else if value.eq_ignore_ascii_case("system") {
            system_http_proxy()
        } else if value.starts_with("http://") || value.starts_with("https://") {
            Some(value.to_owned())
        } else {
            None
        }
    }

    pub fn show_tray_icon(&self) -> bool {
        self.tray_icon.unwrap_or(true)
    }

    pub fn retention_days(&self) -> u32 {
        self.notification_retention_days
            .unwrap_or(crate::notification_history::DEFAULT_RETENTION_DAYS)
    }

    pub fn auto_copy_otp(&self) -> bool {
        self.auto_copy_otp.unwrap_or(true)
    }

    pub fn iroh_enabled(&self) -> bool {
        self.iroh_enabled.unwrap_or(true)
    }

    pub fn clipboard_files(&self) -> bool {
        self.clipboard_files.unwrap_or(false)
    }

    pub fn battery_alerts(&self) -> bool {
        self.battery_alerts.unwrap_or(true)
    }

    pub fn battery_low_threshold(&self) -> u32 {
        self.battery_low_threshold
            .unwrap_or(crate::battery::DEFAULT_LOW_THRESHOLD)
            .clamp(5, 50)
    }

    pub fn battery_full_alert(&self) -> bool {
        self.battery_full_alert.unwrap_or(true)
    }

    pub fn localsend_enabled(&self) -> bool {
        self.localsend_enabled.unwrap_or(false)
    }

    pub fn image_preview_toasts(&self) -> bool {
        self.image_preview_toasts.unwrap_or(true)
    }

    pub fn resolved_enabled_plugins(&self) -> Vec<String> {
        self.enabled_plugins
            .as_deref()
            .map(split_relays)
            .unwrap_or_default()
    }

    pub fn resolved_iroh_relays(&self) -> Vec<String> {
        let source = std::env::var("CONDUIT_IROH_RELAYS")
            .ok()
            .or_else(|| self.iroh_relays.clone())
            .unwrap_or_default();
        split_relays(&source)
    }

    pub fn publish_effective(&self, dir: &Path, default_relays: &str) -> Result<()> {
        let source = if std::env::var("CONDUIT_RELAYS").is_ok()
            || self.relays.is_none() && std::env::var("CONDUIT_RELAY").is_ok()
        {
            "environment"
        } else if self.relays.is_some() {
            "config"
        } else {
            "default"
        };
        // Never include proxy credentials, private keys or unrelated configuration.
        let relays = self
            .resolved_relays(default_relays)
            .join(";")
            .replace(['\r', '\n'], "");
        static EFF_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let seq = EFF_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let temporary = dir.join(format!(
            "effective-settings.{}.{}.tmp",
            std::process::id(),
            seq
        ));
        std::fs::write(
            &temporary,
            format!(
                "relays={relays}\nrelays_source={source}\nnotification_retention_days={}\nauto_copy_otp={}\niroh_enabled={}\nclipboard_files={}\nlocalsend_enabled={}\nimage_preview_toasts={}\n",
                self.retention_days(),
                self.auto_copy_otp(),
                self.iroh_enabled(),
                self.clipboard_files(),
                self.localsend_enabled(),
                self.image_preview_toasts()
            ),
        )?;
        if let Err(err) = std::fs::rename(&temporary, dir.join("effective-settings.txt")) {
            let _ = std::fs::remove_file(&temporary);
            return Err(err.into());
        }
        Ok(())
    }
}

fn legacy_default_relays(_relays: &[String]) -> bool {
    false
}

fn system_socks5_proxy() -> Option<String> {
    let key = windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    if key.get_u32("ProxyEnable").ok().unwrap_or(0) == 0 {
        return None;
    }
    let server = key.get_string("ProxyServer").ok()?;
    parse_system_proxy_server(&server)
}

fn system_http_proxy() -> Option<String> {
    let key = windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    if key.get_u32("ProxyEnable").ok().unwrap_or(0) == 0 {
        return None;
    }
    let server = key.get_string("ProxyServer").ok()?;
    parse_system_http_proxy_server(&server)
}

fn parse_system_http_proxy_server(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let endpoint = if value.contains('=') {
        value.split(';').find_map(|part| {
            let (scheme, endpoint) = part.trim().split_once('=')?;
            matches!(
                scheme.trim().to_ascii_lowercase().as_str(),
                "https" | "http"
            )
            .then_some(endpoint.trim())
        })?
    } else {
        value
    };
    if endpoint.is_empty() {
        return None;
    }
    Some(
        if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
            endpoint.to_owned()
        } else {
            format!("http://{endpoint}")
        },
    )
}

fn parse_system_proxy_server(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let endpoint = if value.contains('=') {
        value.split(';').find_map(|part| {
            let (scheme, endpoint) = part.trim().split_once('=')?;
            matches!(
                scheme.trim().to_ascii_lowercase().as_str(),
                "socks" | "socks5"
            )
            .then_some(endpoint.trim())
        })?
    } else {
        value
    };
    if endpoint.is_empty() {
        return None;
    }
    Some(if endpoint.starts_with("socks5://") {
        endpoint.to_owned()
    } else {
        format!("socks5://{endpoint}")
    })
}

fn parse(text: &str) -> Result<Config> {
    let mut config = Config::default();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .with_context(|| format!("line {} has no '='", index + 1))?;
        let value = value.trim().to_string();
        match key.trim() {
            "relays" => config.relays = Some(value),
            "relay_proxy" => config.relay_proxy = Some(value),
            "tray_icon" => {
                config.tray_icon = Some(match value.to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => true,
                    "false" | "0" | "no" | "off" => false,
                    _ => bail!("invalid tray_icon value {value:?} on line {}", index + 1),
                })
            }
            "receive_dir" => config.receive_dir = Some(value),
            "notification_retention_days" => {
                let days: u32 = value
                    .parse()
                    .context("notification retention must be a whole number of days")?;
                if days > 3650 {
                    bail!("notification retention must be 0..3650 days");
                }
                config.notification_retention_days = Some(days);
            }
            "auto_copy_otp" => {
                config.auto_copy_otp = Some(match value.to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => true,
                    "false" | "0" | "no" | "off" => false,
                    _ => bail!(
                        "invalid auto_copy_otp value {value:?} on line {}",
                        index + 1
                    ),
                })
            }
            "iroh_enabled" => {
                config.iroh_enabled = Some(match value.to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => true,
                    "false" | "0" | "no" | "off" => false,
                    _ => bail!("invalid iroh_enabled value {value:?} on line {}", index + 1),
                })
            }
            "iroh_relays" => config.iroh_relays = Some(value),
            "clipboard_files" => {
                config.clipboard_files = Some(match value.to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => true,
                    "false" | "0" | "no" | "off" => false,
                    _ => bail!(
                        "invalid clipboard_files value {value:?} on line {}",
                        index + 1
                    ),
                })
            }
            "localsend_enabled" => {
                config.localsend_enabled = Some(match value.to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => true,
                    "false" | "0" | "no" | "off" => false,
                    _ => bail!(
                        "invalid localsend_enabled value {value:?} on line {}",
                        index + 1
                    ),
                })
            }
            "battery_alerts" => {
                config.battery_alerts = Some(match value.to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => true,
                    "false" | "0" | "no" | "off" => false,
                    _ => bail!(
                        "invalid battery_alerts value {value:?} on line {}",
                        index + 1
                    ),
                })
            }
            "battery_low_threshold" => {
                let parsed: u32 = value.parse().with_context(|| {
                    format!(
                        "invalid battery_low_threshold value {value:?} on line {}",
                        index + 1
                    )
                })?;
                config.battery_low_threshold = Some(parsed.clamp(5, 50));
            }
            "battery_full_alert" => {
                config.battery_full_alert = Some(match value.to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => true,
                    "false" | "0" | "no" | "off" => false,
                    _ => bail!(
                        "invalid battery_full_alert value {value:?} on line {}",
                        index + 1
                    ),
                })
            }
            "enabled_plugins" => config.enabled_plugins = Some(value),
            "image_preview_toasts" => {
                config.image_preview_toasts = Some(match value.to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => true,
                    "false" | "0" | "no" | "off" => false,
                    _ => bail!(
                        "invalid image_preview_toasts value {value:?} on line {}",
                        index + 1
                    ),
                })
            }
            other => bail!("unknown configuration key {other:?} on line {}", index + 1),
        }
    }
    Ok(config)
}

fn split_relays(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for endpoint in source
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !out.iter().any(|seen| seen == endpoint) {
            out.push(endpoint.to_owned());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_parser_is_small_strict_and_preserves_explicit_empty_values() {
        let config = parse(
            "# Conduit\nrelays=wa.example:41113;tyo.example:41113\nrelay_proxy=socks5://127.0.0.1:7891\n",
        )
        .unwrap();
        assert_eq!(
            config.relays.as_deref(),
            Some("wa.example:41113;tyo.example:41113")
        );
        assert_eq!(
            config.relay_proxy.as_deref(),
            Some("socks5://127.0.0.1:7891")
        );
        assert!(config.show_tray_icon());
        assert!(config.image_preview_toasts());
        assert!(!parse("tray_icon=false\n").unwrap().show_tray_icon());
        assert!(!parse("image_preview_toasts=false\n")
            .unwrap()
            .image_preview_toasts());
        assert_eq!(
            parse("receive_dir=D:\\Received\n")
                .unwrap()
                .receive_dir
                .as_deref(),
            Some(r"D:\Received")
        );
        assert!(parse("mystery=yes\n").is_err());
        assert_eq!(parse("relays=\n").unwrap().relays.as_deref(), Some(""));
    }

    #[test]
    fn relay_list_is_ordered_and_deduplicated() {
        assert_eq!(split_relays(" wa:1;tyo:2, wa:1 "), vec!["wa:1", "tyo:2"]);
    }

    #[test]
    fn notification_policy_rejects_bad_values_and_preserves_disabled() {
        assert_eq!(Config::default().retention_days(), 30);
        assert_eq!(
            parse("notification_retention_days=0")
                .unwrap()
                .retention_days(),
            0
        );
        assert_eq!(
            parse("notification_retention_days=3650")
                .unwrap()
                .retention_days(),
            3650
        );
        for value in ["-1", "3651", "1.5", "bad"] {
            assert!(parse(&format!("notification_retention_days={value}")).is_err());
        }
    }

    #[test]
    fn configured_relays_override_default_fleet() {
        let config = Config {
            relays: Some("relay-a.example.com:41113;relay-b.example.com:41113".into()),
            ..Config::default()
        };
        assert_eq!(
            config.resolved_relays("relay-default.example.com:41113"),
            vec!["relay-a.example.com:41113", "relay-b.example.com:41113",]
        );
    }

    #[test]
    fn windows_proxy_strings_choose_socks_without_guessing_http_ports() {
        assert_eq!(
            parse_system_proxy_server("127.0.0.1:7890").as_deref(),
            Some("socks5://127.0.0.1:7890")
        );
        assert_eq!(
            parse_system_proxy_server("http=127.0.0.1:8080;socks=127.0.0.1:1080").as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
        assert_eq!(parse_system_proxy_server("http=127.0.0.1:8080"), None);
        assert_eq!(parse_system_proxy_server(""), None);
    }
}
