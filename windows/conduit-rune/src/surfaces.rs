use crate::bridge;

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
pub enum PaletteAction {
    Navigate(&'static str),
    OpenStudio(&'static str),
    StartAudioOutput,
    StopAudioOutput,
    SendFile,
    SendFolder,
    RingPhone,
    StopRingPhone,
    GrantElevated,
    OpenReceivedFolder,
    ToggleConnection,
    RunDoctor,
    CheckUpdates,
    SnapPhoto,
    PhoneScreenshot,
    MediaCommand(&'static str),
    OpenUrl(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PaletteItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub keywords: String,
    pub shortcut: &'static str,
    pub action: PaletteAction,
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
    let audio_running = snap
        .plugins
        .iter()
        .any(|p| p.id == "audio-output" && p.running);
    let mut items = vec![
        PaletteItem {
            id: "cmd-send-file".into(),
            title: "Send file to device".into(),
            subtitle: "Pick a file to transfer now".into(),
            keywords: "file transfer share upload send".into(),
            shortcut: "",
            action: PaletteAction::SendFile,
        },
        PaletteItem {
            id: "cmd-send-folder".into(),
            title: "Send folder to device".into(),
            subtitle: "Archive and transfer a folder".into(),
            keywords: "folder directory files transfer share".into(),
            shortcut: "",
            action: PaletteAction::SendFolder,
        },
        PaletteItem {
            id: "cmd-audio-output".into(),
            title: if audio_running {
                "Stop PC audio on phone".into()
            } else {
                "Play PC audio on phone".into()
            },
            subtitle: "Stream this PC's sound to your phone speaker or headphones".into(),
            keywords: "audio output speaker headphones sound music stream pc phone".into(),
            shortcut: "",
            action: if audio_running {
                PaletteAction::StopAudioOutput
            } else {
                PaletteAction::StartAudioOutput
            },
        },
        PaletteItem {
            id: "cmd-studio-audio".into(),
            title: "Audio Output · Companion studio".into(),
            subtitle: "Configure Phone as Audio Output".into(),
            keywords: "audio speaker sound mic output headphones extensions studio".into(),
            shortcut: "",
            action: PaletteAction::OpenStudio("audio"),
        },
        PaletteItem {
            id: "cmd-studio-control".into(),
            title: "Remote Control & Media · Companion studio".into(),
            subtitle: "Control phone keyboard, trackpad, volume, ringer, and playback".into(),
            keywords:
                "control remote input keyboard mouse trackpad media volume torch flashlight ringer"
                    .into(),
            shortcut: "",
            action: PaletteAction::OpenStudio("input"),
        },
        PaletteItem {
            id: "cmd-studio-sms".into(),
            title: "SMS & Calls · Companion studio".into(),
            subtitle: "Send text messages and dial numbers from your PC".into(),
            keywords: "sms text message messages call calls dial telephony phone".into(),
            shortcut: "",
            action: PaletteAction::OpenStudio("messages"),
        },
        PaletteItem {
            id: "cmd-studio-camera".into(),
            title: "Camera & Snap · Companion studio".into(),
            subtitle: "Use phone camera or snap a photo directly to PC".into(),
            keywords: "camera webcam video photo snap picture torch".into(),
            shortcut: "",
            action: PaletteAction::OpenStudio("camera"),
        },
        PaletteItem {
            id: "cmd-studio-storage".into(),
            title: "Browse Phone Storage · Companion studio".into(),
            subtitle: "Explore folders and pull files from your phone".into(),
            keywords: "files storage folders browse explorer cloud phone".into(),
            shortcut: "",
            action: PaletteAction::OpenStudio("storage"),
        },
        PaletteItem {
            id: "cmd-media-play-pause".into(),
            title: "Play / Pause phone media".into(),
            subtitle: "Toggle media playback on the connected phone".into(),
            keywords: "media music play pause audio control".into(),
            shortcut: "",
            action: PaletteAction::MediaCommand("play_pause"),
        },
        PaletteItem {
            id: "cmd-vol-up".into(),
            title: "Phone volume up".into(),
            subtitle: "Raise media volume on the paired phone".into(),
            keywords: "volume louder audio sound control".into(),
            shortcut: "",
            action: PaletteAction::MediaCommand("vol_up"),
        },
        PaletteItem {
            id: "cmd-vol-down".into(),
            title: "Phone volume down".into(),
            subtitle: "Lower media volume on the paired phone".into(),
            keywords: "volume quieter audio sound control".into(),
            shortcut: "",
            action: PaletteAction::MediaCommand("vol_down"),
        },
        PaletteItem {
            id: "cmd-snap-photo".into(),
            title: "Snap photo on phone".into(),
            subtitle: "Open phone camera and sync the captured photo back to PC".into(),
            keywords: "camera photo snap picture capture".into(),
            shortcut: "",
            action: PaletteAction::SnapPhoto,
        },
        PaletteItem {
            id: "cmd-phone-screenshot".into(),
            title: "Take phone screenshot".into(),
            subtitle: "Capture the phone screen and sync it to PC".into(),
            keywords: "screenshot screen capture image control".into(),
            shortcut: "",
            action: PaletteAction::PhoneScreenshot,
        },
        PaletteItem {
            id: "cmd-ring-phone".into(),
            title: "Find My Phone (Ring phone)".into(),
            subtitle: "Play an audible alarm on the paired phone".into(),
            keywords: "find ring phone alarm locate sound control".into(),
            shortcut: "",
            action: PaletteAction::RingPhone,
        },
        PaletteItem {
            id: "cmd-stop-ring".into(),
            title: "Stop ringing phone".into(),
            subtitle: "Silence an active Find My Phone alarm".into(),
            keywords: "stop silence quiet ring alarm phone".into(),
            shortcut: "",
            action: PaletteAction::StopRingPhone,
        },
        PaletteItem {
            id: "cmd-nav-extensions".into(),
            title: "Go to Extensions".into(),
            subtitle: "Enhanced phone access and Companion studio".into(),
            keywords: "extensions plugins addons studio audio camera sms control".into(),
            shortcut: "Ctrl+9",
            action: PaletteAction::Navigate("extensions"),
        },
        PaletteItem {
            id: "cmd-grant-elevated".into(),
            title: "Unlock Enhanced phone access".into(),
            subtitle: "Enable verification codes and background clipboard without root".into(),
            keywords: "elevated enhanced shizuku sui otp clipboard permissions adb".into(),
            shortcut: "",
            action: PaletteAction::GrantElevated,
        },
        PaletteItem {
            id: "cmd-nav-timeline".into(),
            title: "Go to Timeline".into(),
            subtitle: "Unified searchable feed of notifications, transfers, and links".into(),
            keywords: "timeline history activity feed search".into(),
            shortcut: "Ctrl+8",
            action: PaletteAction::Navigate("timeline"),
        },
        PaletteItem {
            id: "cmd-nav-overview".into(),
            title: "Go to Overview".into(),
            subtitle: "Connection summary, battery, and paired devices".into(),
            keywords: "home overview status battery connection devices".into(),
            shortcut: "Ctrl+1",
            action: PaletteAction::Navigate("overview"),
        },
        PaletteItem {
            id: "cmd-nav-transfers".into(),
            title: "Go to Transfers".into(),
            subtitle: "Active and completed file transfers".into(),
            keywords: "transfers files downloads uploads queue".into(),
            shortcut: "Ctrl+2",
            action: PaletteAction::Navigate("transfers"),
        },
        PaletteItem {
            id: "cmd-nav-notifications".into(),
            title: "Go to Notifications".into(),
            subtitle: "Mirrored phone notifications and verification codes".into(),
            keywords: "notifications alerts otp sms messages reply".into(),
            shortcut: "Ctrl+3",
            action: PaletteAction::Navigate("notifications"),
        },
        PaletteItem {
            id: "cmd-nav-links".into(),
            title: "Go to Shared links".into(),
            subtitle: "Handoff URLs, maps, and video timestamps".into(),
            keywords: "links urls browser handoff maps".into(),
            shortcut: "Ctrl+4",
            action: PaletteAction::Navigate("links"),
        },
        PaletteItem {
            id: "cmd-open-received".into(),
            title: "Open received files folder".into(),
            subtitle: "Show downloads in Explorer".into(),
            keywords: "downloads received folder explorer files".into(),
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
            keywords: "connect disconnect pause resume network".into(),
            shortcut: "",
            action: PaletteAction::ToggleConnection,
        },
        PaletteItem {
            id: "cmd-doctor".into(),
            title: "Run Connection Doctor".into(),
            subtitle: "Inspect route, LAN, USB, and relay health".into(),
            keywords: "doctor diagnostics troubleshoot network lan relay usb".into(),
            shortcut: "",
            action: PaletteAction::RunDoctor,
        },
        PaletteItem {
            id: "cmd-updates".into(),
            title: "Check for updates".into(),
            subtitle: "Query GitHub Releases for a newer version".into(),
            keywords: "update upgrade release version".into(),
            shortcut: "",
            action: PaletteAction::CheckUpdates,
        },
        PaletteItem {
            id: "cmd-nav-pairing".into(),
            title: "Go to Pairing".into(),
            subtitle: "Pair a phone or another PC".into(),
            keywords: "pair qr device phone computer".into(),
            shortcut: "Ctrl+5",
            action: PaletteAction::Navigate("pairing"),
        },
        PaletteItem {
            id: "cmd-nav-settings".into(),
            title: "Go to Settings".into(),
            subtitle: "Relays, folders, notifications, and Windows integration".into(),
            keywords: "settings preferences theme appearance relay folder autostart".into(),
            shortcut: "Ctrl+6",
            action: PaletteAction::Navigate("settings"),
        },
    ];

    if !needle.is_empty() {
        for link in &snap.links {
            items.push(PaletteItem {
                id: format!("cmd-link-{}", link.id),
                title: format!("Open: {}", link.title),
                subtitle: link.url.clone(),
                keywords: format!("link url {}", link.source),
                shortcut: "",
                action: PaletteAction::OpenUrl(link.url.clone()),
            });
        }
        for n in snap.notifications.iter().take(24) {
            let title = if !n.title.is_empty() {
                &n.title
            } else {
                &n.app
            };
            items.push(PaletteItem {
                id: format!("cmd-notif-{}", n.id),
                title: format!("Notification · {}: {}", n.app, title),
                subtitle: n.body.clone(),
                keywords: format!("notification {} {}", n.app, n.package),
                shortcut: "",
                action: PaletteAction::Navigate("notifications"),
            });
        }
        for t in snap.transfers.iter().take(24) {
            items.push(PaletteItem {
                id: format!("cmd-transfer-{}", t.id),
                title: format!("Transfer · {}", t.name),
                subtitle: format!("{} · {}", t.direction, t.state),
                keywords: format!("file transfer {} {}", t.direction, t.detail),
                shortcut: "",
                action: PaletteAction::Navigate("transfers"),
            });
        }
    }

    let tokens: Vec<&str> = needle.split_whitespace().collect();
    let mut matched: Vec<(u8, PaletteItem)> = items
        .into_iter()
        .filter_map(|item| {
            if tokens.is_empty() {
                return Some((0, item));
            }
            let title_l = item.title.to_lowercase();
            let sub_l = item.subtitle.to_lowercase();
            let kw_l = item.keywords.to_lowercase();
            let all_hit = tokens
                .iter()
                .all(|tok| title_l.contains(tok) || sub_l.contains(tok) || kw_l.contains(tok));
            if !all_hit {
                return None;
            }
            let rank = if tokens.iter().all(|tok| title_l.contains(tok)) {
                0
            } else if tokens.iter().all(|tok| sub_l.contains(tok)) {
                1
            } else {
                2
            };
            Some((rank, item))
        })
        .collect();
    matched.sort_by_key(|(rank, _)| *rank);
    matched.into_iter().map(|(_, item)| item).take(10).collect()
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
    fn command_palette_matches_audio_control_sms_and_live_items() {
        let mut snap = bridge::Snapshot::default();
        snap.links.push(bridge::SharedLink {
            id: "l1".into(),
            timestamp_ms: 1000,
            title: "Rust docs".into(),
            url: "https://doc.rust-lang.org".into(),
            source: "Phone".into(),
        });
        snap.notifications.push(bridge::Notification {
            id: "n1".into(),
            timestamp_ms: 2000,
            app: "Messages".into(),
            title: "Bank OTP".into(),
            body: "Your code is 482910".into(),
            ..Default::default()
        });
        let ring = palette_items("ring", &snap);
        assert!(ring.iter().any(|i| i.action == PaletteAction::RingPhone));
        let audio = palette_items("audio", &snap);
        assert!(
            audio
                .iter()
                .any(|i| i.action == PaletteAction::StartAudioOutput)
        );
        let control = palette_items("control", &snap);
        assert!(
            control
                .iter()
                .any(|i| i.action == PaletteAction::OpenStudio("input"))
        );
        let sms = palette_items("sms", &snap);
        assert!(
            sms.iter()
                .any(|i| i.action == PaletteAction::OpenStudio("messages"))
        );
        let docs = palette_items("rust-lang", &snap);
        assert!(
            docs.iter()
                .any(|i| matches!(&i.action, PaletteAction::OpenUrl(u) if u.contains("rust-lang")))
        );
        let notif = palette_items("482910", &snap);
        assert!(
            notif
                .iter()
                .any(|i| i.action == PaletteAction::Navigate("notifications"))
        );
    }
}
