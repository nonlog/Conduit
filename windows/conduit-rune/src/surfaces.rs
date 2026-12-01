use crate::bridge;
use std::path::PathBuf;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum TimelineFilter {
    #[default]
    All,
    Notifications,
    Transfers,
    Links,
}

impl TimelineFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Notifications, Self::Transfers, Self::Links];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Notifications => "Notifications",
            Self::Transfers => "Transfers",
            Self::Links => "Links",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::All => "timeline-filter-all",
            Self::Notifications => "timeline-filter-notifications",
            Self::Transfers => "timeline-filter-transfers",
            Self::Links => "timeline-filter-links",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TimelineKind {
    Notification,
    Transfer,
    Link,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TimelineEntry {
    pub id: String,
    pub kind: TimelineKind,
    pub timestamp_ms: u64,
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub url: Option<String>,
    pub transfer_name: Option<String>,
    pub transfer_done: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ShelfItem {
    File(PathBuf),
    Link(String),
}

impl ShelfItem {
    pub fn label(&self) -> String {
        match self {
            Self::File(path) => path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned)
                .unwrap_or_else(|| path.display().to_string()),
            Self::Link(url) => url.clone(),
        }
    }

    pub fn subtitle(&self) -> String {
        match self {
            Self::File(path) => {
                if path.is_dir() {
                    format!("Folder · {}", path.display())
                } else {
                    path.parent()
                        .map(|p| p.display().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "File".into())
                }
            }
            Self::Link(url) => {
                if url.to_ascii_lowercase().starts_with("geo:") {
                    "Map pin (geo:)".into()
                } else {
                    "Web link".into()
                }
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PaletteAction {
    Navigate(&'static str),
    SendFile,
    SendFolder,
    RingPhone,
    StopRingPhone,
    GrantElevated,
    ToggleShelf,
    OpenReceivedFolder,
    ToggleConnection,
    RunDoctor,
    CheckUpdates,
    OpenUrl(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PaletteItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub shortcut: &'static str,
    pub action: PaletteAction,
}

pub fn is_supported_handoff_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.chars().any(char::is_control) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("geo:") {
        let body = &trimmed[4..];
        let coords = body.split('?').next().unwrap_or_default();
        let mut parts = coords.split(',');
        let Some(lat) = parts.next().and_then(|v| v.trim().parse::<f64>().ok()) else {
            return false;
        };
        let Some(lon) = parts.next().and_then(|v| v.trim().parse::<f64>().ok()) else {
            return false;
        };
        return lat.is_finite()
            && lon.is_finite()
            && (-90.0..=90.0).contains(&lat)
            && (-180.0..=180.0).contains(&lon);
    }
    url::Url::parse(trimmed).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
}

pub fn stage_files(items: &mut Vec<ShelfItem>, paths: &[PathBuf]) -> usize {
    let mut added = 0usize;
    for path in paths {
        let candidate = ShelfItem::File(path.clone());
        if !items.contains(&candidate) {
            items.push(candidate);
            added += 1;
        }
    }
    added
}

pub fn stage_link(items: &mut Vec<ShelfItem>, raw: &str) -> Result<bool, String> {
    let trimmed = raw.trim();
    if !is_supported_handoff_url(trimmed) {
        return Err("Enter a valid http://, https://, or geo: address.".into());
    }
    let candidate = ShelfItem::Link(trimmed.to_owned());
    if items.contains(&candidate) {
        return Ok(false);
    }
    items.push(candidate);
    Ok(true)
}

pub fn battery_badge_text(battery: &bridge::BatteryStatus) -> Option<String> {
    if !battery.known || battery.level > 100 {
        return None;
    }
    let mut label = format!("{}%", battery.level);
    if battery.charging {
        label.push_str(" · Charging");
    } else if battery.level >= 100 {
        label.push_str(" · Full");
    } else if battery.level <= 20 {
        label.push_str(" · Low");
    }
    Some(label)
}

pub fn battery_is_low(battery: &bridge::BatteryStatus) -> bool {
    battery.known && battery.level <= 20 && !battery.charging
}

pub fn timeline_entries(
    snap: &bridge::Snapshot,
    filter: TimelineFilter,
    query: &str,
) -> Vec<TimelineEntry> {
    let needle = query.trim().to_lowercase();
    let matches_query = |fields: &[&str]| -> bool {
        needle.is_empty()
            || fields
                .iter()
                .any(|field| field.to_lowercase().contains(&needle))
    };

    let mut out = Vec::new();

    if matches!(filter, TimelineFilter::All | TimelineFilter::Notifications) {
        for n in &snap.notifications {
            let title = if !n.title.is_empty() {
                n.title.clone()
            } else {
                n.app.clone()
            };
            let subtitle = if !n.body.is_empty() {
                format!("{} · {}", n.app, n.body)
            } else {
                n.app.clone()
            };
            if matches_query(&[&n.app, &n.title, &n.body, &n.package]) {
                out.push(TimelineEntry {
                    id: format!("n-{}", n.id),
                    kind: TimelineKind::Notification,
                    timestamp_ms: n.timestamp_ms,
                    title,
                    subtitle,
                    badge: "Notification".into(),
                    url: None,
                    transfer_name: None,
                    transfer_done: false,
                });
            }
        }
    }

    if matches!(filter, TimelineFilter::All | TimelineFilter::Links) {
        for l in &snap.links {
            if matches_query(&[&l.title, &l.url, &l.source]) {
                out.push(TimelineEntry {
                    id: format!("l-{}", l.id),
                    kind: TimelineKind::Link,
                    timestamp_ms: l.timestamp_ms,
                    title: l.title.clone(),
                    subtitle: format!("{} · {}", l.source, l.url),
                    badge: if l.url.to_ascii_lowercase().starts_with("geo:") {
                        "Map".into()
                    } else {
                        "Link".into()
                    },
                    url: Some(l.url.clone()),
                    transfer_name: None,
                    transfer_done: false,
                });
            }
        }
    }

    if matches!(filter, TimelineFilter::All | TimelineFilter::Transfers) {
        let newest_ts = out.iter().map(|e| e.timestamp_ms).max().unwrap_or(0);
        for (idx, t) in snap.transfers.iter().enumerate() {
            let dir_label = if t.direction == "inbound" {
                "Received"
            } else {
                "Sent"
            };
            let subtitle = if !t.detail.is_empty() {
                format!("{dir_label} · {} · {}", t.state, t.detail)
            } else {
                format!("{dir_label} · {}", t.state)
            };
            if matches_query(&[&t.name, &t.direction, &t.state, &t.detail]) {
                // Active transfers float to the top; completed transfers sit in order.
                let synthetic_ts = if !t.terminal {
                    newest_ts
                        .saturating_add(1_000_000)
                        .saturating_sub(idx as u64)
                } else {
                    newest_ts.saturating_sub(1 + idx as u64)
                };
                out.push(TimelineEntry {
                    id: format!("t-{}", t.id),
                    kind: TimelineKind::Transfer,
                    timestamp_ms: synthetic_ts,
                    title: t.name.clone(),
                    subtitle,
                    badge: dir_label.into(),
                    url: None,
                    transfer_name: Some(t.name.clone()),
                    transfer_done: t.direction == "inbound" && t.state == "completed",
                });
            }
        }
    }

    out.sort_by(|a, b| {
        b.timestamp_ms
            .cmp(&a.timestamp_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

pub fn palette_items(query: &str, snap: &bridge::Snapshot) -> Vec<PaletteItem> {
    let needle = query.trim().to_lowercase();
    let mut items = vec![
        PaletteItem {
            id: "cmd-send-file".into(),
            title: "Send file to device".into(),
            subtitle: "Pick a file to transfer now".into(),
            shortcut: "",
            action: PaletteAction::SendFile,
        },
        PaletteItem {
            id: "cmd-send-folder".into(),
            title: "Send folder to device".into(),
            subtitle: "Archive and transfer a folder".into(),
            shortcut: "",
            action: PaletteAction::SendFolder,
        },
        PaletteItem {
            id: "cmd-ring-phone".into(),
            title: "Find My Phone (Ring phone)".into(),
            subtitle: "Play an audible alarm on the paired phone".into(),
            shortcut: "",
            action: PaletteAction::RingPhone,
        },
        PaletteItem {
            id: "cmd-stop-ring".into(),
            title: "Stop ringing phone".into(),
            subtitle: "Silence an active Find My Phone alarm".into(),
            shortcut: "",
            action: PaletteAction::StopRingPhone,
        },
        PaletteItem {
            id: "cmd-toggle-shelf".into(),
            title: "Toggle Slide-out Shelf".into(),
            subtitle: "Stage files, folders, and links for batch send".into(),
            shortcut: "Ctrl+Alt+S",
            action: PaletteAction::ToggleShelf,
        },
        PaletteItem {
            id: "cmd-nav-extensions".into(),
            title: "Go to Extensions & Elevated mode".into(),
            subtitle: "Non-root ADB/Shizuku unlock, capability matrix, and QUIC add-ons".into(),
            shortcut: "Ctrl+9",
            action: PaletteAction::Navigate("extensions"),
        },
        PaletteItem {
            id: "cmd-grant-elevated".into(),
            title: "Grant Elevated permissions via ADB".into(),
            subtitle: "Unlock Android 15+ sensitive OTP & background clipboard without root".into(),
            shortcut: "",
            action: PaletteAction::GrantElevated,
        },
        PaletteItem {
            id: "cmd-nav-timeline".into(),
            title: "Go to Timeline".into(),
            subtitle: "Unified searchable feed of notifications, transfers, and links".into(),
            shortcut: "Ctrl+8",
            action: PaletteAction::Navigate("timeline"),
        },
        PaletteItem {
            id: "cmd-nav-overview".into(),
            title: "Go to Overview".into(),
            subtitle: "Connection summary, battery, and paired devices".into(),
            shortcut: "Ctrl+1",
            action: PaletteAction::Navigate("overview"),
        },
        PaletteItem {
            id: "cmd-nav-transfers".into(),
            title: "Go to Transfers".into(),
            subtitle: "Active and completed file transfers".into(),
            shortcut: "Ctrl+2",
            action: PaletteAction::Navigate("transfers"),
        },
        PaletteItem {
            id: "cmd-nav-notifications".into(),
            title: "Go to Notifications".into(),
            subtitle: "Mirrored phone notifications".into(),
            shortcut: "Ctrl+3",
            action: PaletteAction::Navigate("notifications"),
        },
        PaletteItem {
            id: "cmd-nav-links".into(),
            title: "Go to Shared links".into(),
            subtitle: "Handoff URLs, maps, and video timestamps".into(),
            shortcut: "Ctrl+4",
            action: PaletteAction::Navigate("links"),
        },
        PaletteItem {
            id: "cmd-open-received".into(),
            title: "Open received files folder".into(),
            subtitle: "Show downloads in Explorer".into(),
            shortcut: "",
            action: PaletteAction::OpenReceivedFolder,
        },
        PaletteItem {
            id: "cmd-toggle-conn".into(),
            title: if snap.connection.paused {
                "Reconnect Conduit".into()
            } else {
                "Pause / Disconnect Conduit".into()
            },
            subtitle: "Toggle the active daemon connection".into(),
            shortcut: "",
            action: PaletteAction::ToggleConnection,
        },
        PaletteItem {
            id: "cmd-doctor".into(),
            title: "Run Connection Doctor".into(),
            subtitle: "Inspect route, LAN, USB, and relay health".into(),
            shortcut: "",
            action: PaletteAction::RunDoctor,
        },
        PaletteItem {
            id: "cmd-updates".into(),
            title: "Check for updates".into(),
            subtitle: "Query GitHub Releases for a newer version".into(),
            shortcut: "",
            action: PaletteAction::CheckUpdates,
        },
        PaletteItem {
            id: "cmd-nav-pairing".into(),
            title: "Go to Pairing".into(),
            subtitle: "Pair a phone or another PC".into(),
            shortcut: "Ctrl+5",
            action: PaletteAction::Navigate("pairing"),
        },
        PaletteItem {
            id: "cmd-nav-settings".into(),
            title: "Go to Settings".into(),
            subtitle: "Relays, folders, notifications, and Windows integration".into(),
            shortcut: "Ctrl+6",
            action: PaletteAction::Navigate("settings"),
        },
    ];

    if !needle.is_empty() {
        for link in snap.links.iter().take(6) {
            items.push(PaletteItem {
                id: format!("cmd-link-{}", link.id),
                title: format!("Open: {}", link.title),
                subtitle: link.url.clone(),
                shortcut: "",
                action: PaletteAction::OpenUrl(link.url.clone()),
            });
        }
    }

    items
        .into_iter()
        .filter(|item| {
            needle.is_empty()
                || item.title.to_lowercase().contains(&needle)
                || item.subtitle.to_lowercase().contains(&needle)
        })
        .take(10)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_badge_formats_charging_low_and_hidden_states() {
        assert_eq!(
            battery_badge_text(&bridge::BatteryStatus {
                known: false,
                ..Default::default()
            }),
            None
        );
        assert_eq!(
            battery_badge_text(&bridge::BatteryStatus {
                known: true,
                level: 78,
                charging: true,
                ..Default::default()
            })
            .as_deref(),
            Some("78% · Charging")
        );
        assert_eq!(
            battery_badge_text(&bridge::BatteryStatus {
                known: true,
                level: 14,
                charging: false,
                ..Default::default()
            })
            .as_deref(),
            Some("14% · Low")
        );
        assert!(battery_is_low(&bridge::BatteryStatus {
            known: true,
            level: 14,
            charging: false,
            ..Default::default()
        }));
        assert!(!battery_is_low(&bridge::BatteryStatus {
            known: true,
            level: 14,
            charging: true,
            ..Default::default()
        }));
    }

    #[test]
    fn shelf_stages_deduplicates_and_validates_files_and_links() {
        let mut items = Vec::new();
        let added = stage_files(
            &mut items,
            &[PathBuf::from("a.txt"), PathBuf::from("a.txt")],
        );
        assert_eq!(added, 1);
        assert_eq!(items.len(), 1);
        assert!(stage_link(&mut items, "https://example.com/watch?t=90").unwrap());
        assert!(!stage_link(&mut items, "https://example.com/watch?t=90").unwrap());
        assert!(stage_link(&mut items, "geo:35.6812,139.7671?q=Tokyo").unwrap());
        assert!(stage_link(&mut items, "javascript:alert(1)").is_err());
        assert_eq!(items.len(), 3);
    }

    #[test]
    fn timeline_aggregates_and_filters_entries() {
        let mut snap = bridge::Snapshot::default();
        snap.notifications.push(bridge::Notification {
            id: "n1".into(),
            timestamp_ms: 1000,
            app: "Messages".into(),
            title: "Alex".into(),
            body: "Meet at station".into(),
            ..Default::default()
        });
        snap.links.push(bridge::SharedLink {
            id: "l1".into(),
            timestamp_ms: 2000,
            title: "Tokyo Station".into(),
            url: "geo:35.6812,139.7671".into(),
            source: "Phone".into(),
        });
        snap.transfers.push(bridge::Transfer {
            id: "t1".into(),
            name: "slides.pdf".into(),
            direction: "inbound".into(),
            state: "completed".into(),
            terminal: true,
            ..Default::default()
        });
        let all = timeline_entries(&snap, TimelineFilter::All, "");
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].kind, TimelineKind::Link);
        let only_links = timeline_entries(&snap, TimelineFilter::Links, "tokyo");
        assert_eq!(only_links.len(), 1);
        assert_eq!(only_links[0].badge, "Map");
        let only_transfers = timeline_entries(&snap, TimelineFilter::Transfers, "slides");
        assert_eq!(only_transfers.len(), 1);
        assert!(only_transfers[0].transfer_done);
    }

    #[test]
    fn command_palette_filters_commands_and_matching_links() {
        let mut snap = bridge::Snapshot::default();
        snap.links.push(bridge::SharedLink {
            id: "l1".into(),
            timestamp_ms: 1000,
            title: "Rust docs".into(),
            url: "https://doc.rust-lang.org".into(),
            source: "Phone".into(),
        });
        let ring = palette_items("ring", &snap);
        assert!(ring.iter().any(|i| i.action == PaletteAction::RingPhone));
        let docs = palette_items("rust-lang", &snap);
        assert!(
            docs.iter()
                .any(|i| matches!(&i.action, PaletteAction::OpenUrl(u) if u.contains("rust-lang")))
        );
    }
}
