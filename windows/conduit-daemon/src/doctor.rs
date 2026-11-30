//! On-demand Connection Doctor for Windows.
//!
//! Runs once when explicitly requested via CLI (`conduit-daemon doctor`) or the Rune UI.
//! Zero periodic polling, zero background timers.

use anyhow::{Context, Result};
use std::net::TcpListener;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use crate::{config, pairing, usb_adb};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DOCTOR_FILE: &str = "doctor.tsv";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Ok,
    Warn,
    Fail,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub id: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub hint: String,
}

#[derive(Clone, Debug, Default)]
struct WindowsNetProbe {
    available: bool,
    profiles: Vec<(String, String)>,
    firewall_rules: Vec<(String, String)>,
    vpn_adapters: Vec<String>,
}

fn one_line(value: &str) -> String {
    value.replace(['\t', '\r', '\n'], " ").trim().to_owned()
}

fn probe_windows_network(port: u16) -> WindowsNetProbe {
    let script = format!(
        "$ErrorActionPreference='SilentlyContinue'; Get-NetConnectionProfile | ForEach-Object {{ Write-Output ('PROFILE|' + $_.InterfaceAlias + '|' + $_.NetworkCategory) }}; Get-NetFirewallRule -Direction Inbound -Enabled True | ForEach-Object {{   $matched = ($_.DisplayName -match 'Conduit');   if (-not $matched) {{     $pf = $_ | Get-NetFirewallPortFilter;     if ($pf -and ($pf.LocalPort -contains '{port}')) {{ $matched = $true }}   }};   if ($matched) {{ Write-Output ('FW|' + $_.DisplayName + '|' + $_.Action) }} }}; Get-NetAdapter | Where-Object {{ $_.Status -eq 'Up' }} | ForEach-Object {{   if ($_.Name -match 'VPN|WireGuard|Tailscale|Wintun|TUN|TAP|Mihomo|Clash|ZeroTier|Sing' -or $_.InterfaceDescription -match 'VPN|WireGuard|Tailscale|Wintun|TUN|TAP|Mihomo|Clash|ZeroTier|Sing') {{     Write-Output ('ADAPTER|' + $_.Name + ' (' + $_.InterfaceDescription + ')')   }} }}"
    );
    let Ok(output) = Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
    else {
        return WindowsNetProbe::default();
    };
    if !output.status.success() {
        return WindowsNetProbe::default();
    }
    parse_windows_probe(&String::from_utf8_lossy(&output.stdout))
}

fn parse_windows_probe(stdout: &str) -> WindowsNetProbe {
    let mut probe = WindowsNetProbe {
        available: true,
        ..Default::default()
    };
    for raw in stdout.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("PROFILE|") {
            if let Some((iface, cat)) = rest.split_once('|') {
                probe
                    .profiles
                    .push((iface.trim().to_owned(), cat.trim().to_owned()));
            }
        } else if let Some(rest) = line.strip_prefix("FW|") {
            if let Some((name, action)) = rest.split_once('|') {
                probe
                    .firewall_rules
                    .push((name.trim().to_owned(), action.trim().to_owned()));
            }
        } else if let Some(rest) = line.strip_prefix("ADAPTER|") {
            let adapter = rest.trim();
            if !adapter.is_empty() {
                probe.vpn_adapters.push(adapter.to_owned());
            }
        }
    }
    probe
}

fn classify_network_profiles(probe: &WindowsNetProbe) -> Check {
    if !probe.available {
        return Check {
            id: "net_profile".into(),
            severity: Severity::Warn,
            title: "Network profile".into(),
            detail: "Could not query Windows network profile".into(),
            hint: "Ensure your Wi-Fi or Ethernet profile is set to Private for LAN discovery"
                .into(),
        };
    }
    if probe.profiles.is_empty() {
        return Check {
            id: "net_profile".into(),
            severity: Severity::Warn,
            title: "Network profile".into(),
            detail: "No active network profile detected".into(),
            hint: "Connect to Wi-Fi/Ethernet or use USB ADB tunnel".into(),
        };
    }
    let has_private = probe.profiles.iter().any(|(_, cat)| {
        cat.eq_ignore_ascii_case("Private") || cat.eq_ignore_ascii_case("DomainAuthenticated")
    });
    let summary = probe
        .profiles
        .iter()
        .map(|(iface, cat)| format!("{iface}: {cat}"))
        .collect::<Vec<_>>()
        .join(", ");
    if has_private {
        Check {
            id: "net_profile".into(),
            severity: Severity::Ok,
            title: "Network profile".into(),
            detail: summary,
            hint: String::new(),
        }
    } else {
        Check {
            id: "net_profile".into(),
            severity: Severity::Warn,
            title: "Network profile".into(),
            detail: format!("{summary} (Public)"),
            hint: "Switch Windows network profile to Private so mDNS and TCP 41112 are reachable on LAN".into(),
        }
    }
}

fn classify_firewall(probe: &WindowsNetProbe, port: u16) -> Check {
    if !probe.available {
        return Check {
            id: "firewall".into(),
            severity: Severity::Warn,
            title: "Windows Firewall".into(),
            detail: "Could not inspect Windows Firewall rules".into(),
            hint: format!("Allow conduit-daemon.exe inbound on TCP {port} if LAN sync fails"),
        };
    }
    let allowed: Vec<&str> = probe
        .firewall_rules
        .iter()
        .filter(|(_, action)| action.eq_ignore_ascii_case("Allow"))
        .map(|(name, _)| name.as_str())
        .collect();
    let blocked: Vec<&str> = probe
        .firewall_rules
        .iter()
        .filter(|(_, action)| action.eq_ignore_ascii_case("Block"))
        .map(|(name, _)| name.as_str())
        .collect();
    if !blocked.is_empty() {
        Check {
            id: "firewall".into(),
            severity: Severity::Fail,
            title: "Windows Firewall".into(),
            detail: format!("Blocking inbound rule found: {}", blocked.join(", ")),
            hint: format!("Remove or change the blocking rule for conduit-daemon / TCP {port}"),
        }
    } else if !allowed.is_empty() {
        Check {
            id: "firewall".into(),
            severity: Severity::Ok,
            title: "Windows Firewall".into(),
            detail: format!("Inbound allow rule active ({})", allowed.join(", ")),
            hint: String::new(),
        }
    } else {
        Check {
            id: "firewall".into(),
            severity: Severity::Warn,
            title: "Windows Firewall".into(),
            detail: format!("No explicit inbound allow rule matched Conduit or TCP {port}"),
            hint: format!("Add an inbound allow rule for conduit-daemon.exe (TCP {port}) if phone cannot reach LAN"),
        }
    }
}

fn classify_vpn_and_proxy(probe: &WindowsNetProbe, cfg: &config::Config) -> Check {
    let proxy = cfg.resolved_proxy().or_else(|| cfg.resolved_http_proxy());
    if !probe.vpn_adapters.is_empty() {
        let adapters = probe.vpn_adapters.join(", ");
        Check {
            id: "vpn_proxy".into(),
            severity: Severity::Warn,
            title: "VPN / TUN & proxy".into(),
            detail: format!("Active virtual tunnel detected: {adapters}"),
            hint: "Enable LAN bypass in your VPN/TUN client if direct LAN connection falls back to Relay".into(),
        }
    } else if let Some(proxy) = proxy {
        Check {
            id: "vpn_proxy".into(),
            severity: Severity::Ok,
            title: "VPN / TUN & proxy".into(),
            detail: format!("Relay proxy active ({proxy}); no TUN adapter interference"),
            hint: String::new(),
        }
    } else {
        Check {
            id: "vpn_proxy".into(),
            severity: Severity::Ok,
            title: "VPN / TUN & proxy".into(),
            detail: "No VPN/TUN adapter interference detected".into(),
            hint: String::new(),
        }
    }
}

pub fn run(dir: &Path, port: u16, default_relays: &str) -> Result<Vec<Check>> {
    let mut checks = Vec::new();
    let daemon_running = TcpListener::bind(("0.0.0.0", port)).is_err();
    checks.push(if daemon_running {
        Check {
            id: "daemon_lan".into(),
            severity: Severity::Ok,
            title: "LAN listener".into(),
            detail: format!("Resident daemon is listening on 0.0.0.0:{port}"),
            hint: String::new(),
        }
    } else {
        Check {
            id: "daemon_lan".into(),
            severity: Severity::Fail,
            title: "LAN listener".into(),
            detail: format!("Port {port} is not bound — Conduit daemon appears stopped"),
            hint: "Start conduit-daemon.exe or toggle Link on in Conduit".into(),
        }
    });

    let probe = probe_windows_network(port);
    checks.push(classify_firewall(&probe, port));
    checks.push(classify_network_profiles(&probe));

    let cfg = config::Config::load(dir).unwrap_or_default();
    checks.push(classify_vpn_and_proxy(&probe, &cfg));

    let relays = cfg.resolved_relays(default_relays);
    let iroh_on = cfg.iroh_enabled();
    checks.push(if !relays.is_empty() || iroh_on {
        Check {
            id: "relay_config".into(),
            severity: Severity::Ok,
            title: "WAN fallback".into(),
            detail: format!(
                "{} Relay node(s) configured; iroh QUIC {}",
                relays.len(),
                if iroh_on { "enabled" } else { "disabled" }
            ),
            hint: String::new(),
        }
    } else {
        Check {
            id: "relay_config".into(),
            severity: Severity::Warn,
            title: "WAN fallback".into(),
            detail: "Relay and iroh are both disabled".into(),
            hint: "Enable default Relay nodes or iroh if you need sync away from LAN".into(),
        }
    });

    let paired_count = pairing::peers(dir).len();
    checks.push(if paired_count > 0 {
        Check {
            id: "pairing".into(),
            severity: Severity::Ok,
            title: "Paired devices".into(),
            detail: format!("{paired_count} paired device(s) configured"),
            hint: String::new(),
        }
    } else {
        Check {
            id: "pairing".into(),
            severity: Severity::Warn,
            title: "Paired devices".into(),
            detail: "No paired devices yet".into(),
            hint: "Pair your Android phone from the Devices screen".into(),
        }
    });

    let usb = usb_adb::inspect(dir, port);
    checks.push(if usb.reverse_active {
        Check {
            id: "usb_adb".into(),
            severity: Severity::Ok,
            title: "USB ADB tunnel".into(),
            detail: usb.summary,
            hint: String::new(),
        }
    } else if !usb.active_serial.is_empty() {
        Check {
            id: "usb_adb".into(),
            severity: Severity::Warn,
            title: "USB ADB tunnel".into(),
            detail: usb.summary,
            hint: "Run 'conduit-daemon usb setup' or click Setup USB tunnel for zero-radio direct sync".into(),
        }
    } else {
        Check {
            id: "usb_adb".into(),
            severity: Severity::Ok,
            title: "USB ADB tunnel".into(),
            detail: usb.summary,
            hint: "Optional: connect a phone over USB with debugging enabled for offline direct sync".into(),
        }
    });

    write_report(dir, &checks)?;
    Ok(checks)
}

pub fn format_tsv(checks: &[Check]) -> String {
    checks
        .iter()
        .map(|c| {
            format!(
                "{}\t{}\t{}\t{}\t{}\n",
                one_line(&c.id),
                c.severity.as_str(),
                one_line(&c.title),
                one_line(&c.detail),
                one_line(&c.hint),
            )
        })
        .collect()
}

pub fn write_report(dir: &Path, checks: &[Check]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(DOCTOR_FILE);
    let temp = dir.join("doctor.tsv.tmp");
    std::fs::write(&temp, format_tsv(checks))
        .with_context(|| format!("writing {}", temp.display()))?;
    std::fs::rename(&temp, &path)
        .with_context(|| format!("moving {} to {}", temp.display(), path.display()))
}

pub fn format_cli_report(checks: &[Check]) -> String {
    let mut out = String::new();
    for c in checks {
        let badge = match c.severity {
            Severity::Ok => "OK  ",
            Severity::Warn => "WARN",
            Severity::Fail => "FAIL",
        };
        out.push_str(&format!("[{badge}] {}: {}\n", c.title, c.detail));
        if !c.hint.is_empty() {
            out.push_str(&format!("       Hint: {}\n", c.hint));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_probe_and_classifies_firewall_profile_and_vpn() {
        let probe = parse_windows_probe(
            "PROFILE|Wi-Fi|Public\nFW|Conduit Daemon|Block\nADAPTER|Meta (Mihomo TUN)\n",
        );
        assert!(probe.available);
        assert_eq!(classify_network_profiles(&probe).severity, Severity::Warn);
        assert_eq!(classify_firewall(&probe, 41112).severity, Severity::Fail);
        assert_eq!(
            classify_vpn_and_proxy(&probe, &config::Config::default()).severity,
            Severity::Warn
        );

        let clean = parse_windows_probe("PROFILE|Ethernet|Private\nFW|Conduit|Allow\n");
        assert_eq!(classify_network_profiles(&clean).severity, Severity::Ok);
        assert_eq!(classify_firewall(&clean, 41112).severity, Severity::Ok);
        assert_eq!(
            classify_vpn_and_proxy(&clean, &config::Config::default()).severity,
            Severity::Ok
        );
    }

    #[test]
    fn serialises_doctor_tsv_one_line_per_check() {
        let tsv = format_tsv(&[Check {
            id: "fw".into(),
            severity: Severity::Warn,
            title: "Firewall".into(),
            detail: "Line 1\nLine 2".into(),
            hint: "Allow\tTCP 41112".into(),
        }]);
        assert_eq!(tsv.lines().count(), 1);
        assert!(tsv.starts_with("fw\twarn\tFirewall\tLine 1 Line 2\tAllow TCP 41112"));
    }
}
