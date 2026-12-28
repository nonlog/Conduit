//! mDNS advertising.
//!
//! The phone browses for `_conduit._tcp` in short bursts, so this side has to be the
//! one that is always answerable. `enable_addr_auto` is why: the daemon tracks interface
//! addresses itself, so a docking station or a VPN coming up does not require a
//! re-register — and therefore does not disturb the live session at all.
//!
//! Instance names are not identities. The TXT record carries the device id and
//! fingerprint so the phone can tell two desktops apart, and pairing still verifies the
//! Noise static key; a spoofed advert only wastes one handshake.

use anyhow::{Context, Result};
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::info;

const SERVICE_TYPE: &str = "_conduit._tcp.local.";
static ADVERT_SEQ: AtomicU64 = AtomicU64::new(1);

const IGNORED_MDNS_INTERFACES: &[&str] = &[
    "Tailscale",
    "tailscale0",
    "Mihomo",
    "Clash",
    "wintun",
    "WireGuard",
];

fn is_non_lan_v4(ip: Ipv4Addr) -> bool {
    !ip.is_private()
}

fn non_lan_ipv4_addrs(host: &str) -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    if let Ok(addrs) = (host, 0u16).to_socket_addrs() {
        for addr in addrs {
            if let IpAddr::V4(ip) = addr.ip() {
                if is_non_lan_v4(ip) && !out.contains(&ip) {
                    out.push(ip);
                }
            }
        }
    }
    out
}

/// Restricts mDNS to private IPv4 LAN interfaces so virtual/VPN adapters (e.g. Tailscale
/// `100.64.0.0/10`), IPv6, and loopback cannot trigger multi-interface RFC 6762 probe loops.
fn configure_mdns_daemon(daemon: &ServiceDaemon, host: &str) {
    let _ = daemon.disable_interface(IfKind::IPv6);
    let _ = daemon.disable_interface(IfKind::LoopbackV4);
    let _ = daemon.disable_interface(IfKind::LoopbackV6);
    for name in IGNORED_MDNS_INTERFACES {
        let _ = daemon.disable_interface(IfKind::Name((*name).to_string()));
    }
    for ip in non_lan_ipv4_addrs(host) {
        let _ = daemon.disable_interface(IfKind::Addr(IpAddr::V4(ip)));
    }
}

/// Builds a Conduit-exclusive `.local.` SRV target hostname so `mdns-sd` never claims the OS
/// hostname (e.g. `Log.local.`) owned by Windows `Dnscache` or other local mDNS responders.
fn mdns_hostname(host: &str, device_id: &str) -> String {
    let id_slug: String = device_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if !id_slug.is_empty() {
        return format!("conduit-{id_slug}.local.");
    }
    let host_slug: String = host
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(24)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let trimmed = host_slug.trim_matches('-');
    if trimmed.is_empty() {
        "conduit-desktop.local.".to_string()
    } else {
        format!("conduit-{trimmed}.local.")
    }
}

fn next_instance_nonce() -> String {
    let seq = ADVERT_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{:x}-{:x}-{:x}", std::process::id(), nanos, seq)
}

/// Keeps the registration alive. Dropping it deregisters and stops the daemon thread.
pub struct Advert {
    daemon: ServiceDaemon,
    instance_nonce: String,
}

impl Advert {
    pub fn start(port: u16, device_id: &str, fingerprint: &str) -> Result<Self> {
        let host = hostname();
        let mdns_host = mdns_hostname(&host, device_id);
        let instance_nonce = next_instance_nonce();
        let properties = HashMap::from([
            ("id".to_string(), device_id.to_string()),
            ("fp".to_string(), fingerprint.to_string()),
            ("inst".to_string(), instance_nonce.clone()),
            ("v".to_string(), "1".to_string()),
        ]);

        // Empty address list plus addr_auto: the daemon fills in and maintains LAN IPv4 addresses
        // while `configure_mdns_daemon` excludes Tailscale/VPN, IPv6, and loopback interfaces.
        let service = ServiceInfo::new(
            SERVICE_TYPE,
            &host,
            &mdns_host,
            (),
            port,
            properties,
        )
        .context("building the mDNS service record")?
        .enable_addr_auto();

        let daemon = ServiceDaemon::new().context("starting the mDNS daemon")?;
        configure_mdns_daemon(&daemon, &host);
        daemon.register(service).context("registering over mDNS")?;
        info!(%host, %mdns_host, port, "advertising {SERVICE_TYPE}");
        Ok(Self {
            daemon,
            instance_nonce,
        })
    }

    pub fn instance_nonce(&self) -> &str {
        &self.instance_nonce
    }
}

impl Drop for Advert {
    fn drop(&mut self) {
        // Best effort: a goodbye packet is polite, but the phone's own read deadline is
        // what it actually relies on.
        let _ = self.daemon.shutdown();
        info!("mDNS advert withdrawn");
    }
}

/// Finds a paired peer's LAN socket by its device id.
///
/// One bounded browse, started and torn down per call: the mDNS daemon thread is shut down as
/// soon as the peer is found or the deadline passes, so an idle desktop runs no discovery at all.
/// A stale or spoofed advert only yields an address whose Noise handshake then fails.
pub async fn discover_lan_peer(target_id: &str, timeout: Duration) -> Option<SocketAddr> {
    let daemon = ServiceDaemon::new().ok()?;
    configure_mdns_daemon(&daemon, &hostname());
    let receiver = daemon.browse(SERVICE_TYPE).ok()?;
    let target = target_id.to_owned();
    let found = tokio::task::spawn_blocking(move || {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            match receiver.recv_timeout(remaining) {
                Ok(ServiceEvent::ServiceResolved(info)) => {
                    if info.get_property_val_str("id") != Some(target.as_str()) {
                        continue;
                    }
                    let address = info
                        .get_addresses()
                        .iter()
                        .map(|addr| addr.to_ip_addr())
                        .find(|ip| matches!(ip, std::net::IpAddr::V4(v4) if v4.is_private()))
                        .or_else(|| {
                            info.get_addresses()
                                .iter()
                                .next()
                                .map(|addr| addr.to_ip_addr())
                        })?;
                    return Some(SocketAddr::new(address, info.get_port()));
                }
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten();
    let _ = daemon.shutdown();
    found
}

fn normalize_mdns_host(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('.');
    let lower = trimmed.to_ascii_lowercase();
    lower
        .strip_suffix(".local")
        .unwrap_or(&lower)
        .trim()
        .to_string()
}

fn foreign_duplicate_host(
    own_device_id: &str,
    own_host: &str,
    own_instance_nonce: Option<&str>,
    remote_device_id: Option<&str>,
    remote_instance_nonce: Option<&str>,
    remote_hostname: &str,
    remote_fullname: &str,
) -> Option<String> {
    if remote_device_id != Some(own_device_id) {
        return None;
    }
    if let (Some(mine), Some(theirs)) = (own_instance_nonce, remote_instance_nonce) {
        if mine == theirs {
            return None;
        }
    }
    let own_norm = normalize_mdns_host(own_host);
    let own_mdns_norm = normalize_mdns_host(&mdns_hostname(own_host, own_device_id));
    let host_norm = normalize_mdns_host(remote_hostname);
    let raw_instance = remote_fullname.split('.').next().unwrap_or("").trim();
    let inst_norm = raw_instance.to_ascii_lowercase();
    if !host_norm.is_empty() && host_norm != own_norm && host_norm != own_mdns_norm {
        let label = if !raw_instance.is_empty() {
            raw_instance
        } else {
            remote_hostname.trim().trim_end_matches('.')
        };
        return Some(label.to_string());
    }
    if !inst_norm.is_empty() && inst_norm != own_norm {
        return Some(raw_instance.to_string());
    }
    None
}

/// Detects whether another desktop on the LAN is advertising this computer's exact `device_id`.
///
/// Used when starting a pairing session so a cloned data directory automatically rotates its
/// local identity without disturbing the other computer.
pub async fn detect_duplicate_lan_id(
    own_device_id: &str,
    own_instance_nonce: Option<&str>,
    timeout: Duration,
) -> Option<String> {
    let daemon = ServiceDaemon::new().ok()?;
    let own_host = hostname();
    configure_mdns_daemon(&daemon, &own_host);
    let receiver = daemon.browse(SERVICE_TYPE).ok()?;
    let target = own_device_id.to_owned();
    let own_nonce = own_instance_nonce.map(str::to_owned);
    let found = tokio::task::spawn_blocking(move || {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            match receiver.recv_timeout(remaining) {
                Ok(ServiceEvent::ServiceResolved(info)) => {
                    if let Some(other) = foreign_duplicate_host(
                        &target,
                        &own_host,
                        own_nonce.as_deref(),
                        info.get_property_val_str("id"),
                        info.get_property_val_str("inst"),
                        info.get_hostname(),
                        info.get_fullname(),
                    ) {
                        return Some(other);
                    }
                }
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten();
    let _ = daemon.shutdown();
    found
}

/// The Windows device name shown on the phone. Not a security boundary.
///
/// Do not rely on `COMPUTERNAME`: service/AgentDock/WMI launch paths can omit that environment
/// variable, which previously made a real machine advertise itself as `conduit-desktop`.
/// `conduit-desktop`. ActiveComputerName is the same system identity Windows exposes in Settings.
pub fn hostname() -> String {
    // TCP/IP's Hostname preserves the casing chosen in Windows Settings (for example `Log`).
    // ActiveComputerName is the NetBIOS form and Windows commonly normalises it to `LOG`.
    windows_registry::LOCAL_MACHINE
        .open(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters")
        .ok()
        .and_then(|key| key.get_string("Hostname").ok())
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .or_else(|| {
            windows_registry::LOCAL_MACHINE
                .open(r"SYSTEM\CurrentControlSet\Control\ComputerName\ActiveComputerName")
                .ok()
                .and_then(|key| key.get_string("ComputerName").ok())
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty())
        })
        .or_else(|| {
            std::env::var("COMPUTERNAME")
                .ok()
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty())
        })
        .unwrap_or_else(|| "conduit-desktop".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn discovery_is_bounded_and_returns_nothing_for_an_absent_peer() {
        let started = Instant::now();
        let found = discover_lan_peer(&"Z".repeat(43), Duration::from_millis(150)).await;
        assert!(found.is_none());
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "a failed discovery must stay bounded, took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn foreign_duplicate_host_detects_other_pc_and_ignores_self() {
        let id = "udl2sZ0ZNnbx2nBbTmAKhDOYEQP64qVYt4AcA0pH-6k";
        assert_eq!(
            foreign_duplicate_host(
                id,
                "Log",
                Some("mine-1"),
                Some(id),
                None,
                "www.local.",
                "www._conduit._tcp.local.",
            ),
            Some("www".to_string())
        );
        assert_eq!(
            foreign_duplicate_host(
                id,
                "Log",
                Some("mine-1"),
                Some(id),
                Some("mine-1"),
                "www.local.",
                "www._conduit._tcp.local.",
            ),
            None
        );
        assert_eq!(
            foreign_duplicate_host(
                id,
                "Log",
                Some("mine-1"),
                Some(id),
                None,
                "log.local.",
                "Log._conduit._tcp.local.",
            ),
            None
        );
        assert_eq!(
            foreign_duplicate_host(
                id,
                "Log",
                Some("mine-1"),
                Some("different-id"),
                None,
                "www.local.",
                "www._conduit._tcp.local.",
            ),
            None
        );
        assert_eq!(
            foreign_duplicate_host(
                id,
                "Log",
                Some("mine-1"),
                Some(id),
                None,
                &mdns_hostname("Log", id),
                "Log._conduit._tcp.local.",
            ),
            None
        );
    }

    #[test]
    fn mdns_hostname_uses_conduit_namespace_and_excludes_non_lan_v4() {
        let host = mdns_hostname("Log", "udl2sZ0ZNnbx2nBbTmAKhDOYEQP64qVYt4AcA0pH-6k");
        assert_eq!(host, "conduit-udl2sz0znnbx.local.");
        assert_ne!(host, "Log.local.");
        assert_eq!(mdns_hostname("Log", "---"), "conduit-log.local.");
        assert_eq!(mdns_hostname("!!!", ""), "conduit-desktop.local.");

        assert!(is_non_lan_v4(Ipv4Addr::new(100, 74, 12, 90)));
        assert!(is_non_lan_v4(Ipv4Addr::new(169, 254, 1, 2)));
        assert!(is_non_lan_v4(Ipv4Addr::new(127, 0, 0, 1)));
        assert!(!is_non_lan_v4(Ipv4Addr::new(192, 168, 31, 10)));
        assert!(!is_non_lan_v4(Ipv4Addr::new(10, 0, 0, 5)));
        assert!(!is_non_lan_v4(Ipv4Addr::new(172, 16, 1, 2)));
    }
}
