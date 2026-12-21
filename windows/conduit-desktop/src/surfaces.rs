use crate::bridge;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum ClipboardFilter {
    #[default]
    All,
    Text,
    Images,
}

impl ClipboardFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Text, Self::Images];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Text => "Text",
            Self::Images => "Images",
        }
    }

    #[allow(dead_code)]
    pub fn key(self) -> &'static str {
        match self {
            Self::All => "clipboard-filter-all",
            Self::Text => "clipboard-filter-text",
            Self::Images => "clipboard-filter-images",
        }
    }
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

#[allow(dead_code)]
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

#[allow(dead_code)]
pub fn battery_is_low(battery: &bridge::BatteryStatus) -> bool {
    battery.known && battery.level <= 20 && !battery.charging
}

pub fn clipboard_entries(
    snap: &bridge::Snapshot,
    filter: ClipboardFilter,
    query: &str,
) -> Vec<bridge::ClipboardItem> {
    let needle = query.trim().to_lowercase();
    snap.clipboard
        .iter()
        .filter(|item| match filter {
            ClipboardFilter::All => true,
            ClipboardFilter::Text => item.kind == "text",
            ClipboardFilter::Images => item.kind == "image",
        })
        .filter(|item| {
            needle.is_empty()
                || item.preview.to_lowercase().contains(&needle)
                || item.text.to_lowercase().contains(&needle)
                || item.peer_name.to_lowercase().contains(&needle)
        })
        .cloned()
        .collect()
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
            id: "cmd-nav-clipboard".into(),
            title: "Go to Clipboard".into(),
            subtitle: "Synced clipboard text and image history".into(),
            keywords: "clipboard history copy paste text image sync".into(),
            shortcut: "Ctrl+8",
            action: PaletteAction::Navigate("clipboard"),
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
    fn clipboard_entries_filter_by_kind_and_query() {
        let mut snap = bridge::Snapshot::default();
        snap.clipboard.push(bridge::ClipboardItem {
            id: "c1".into(),
            timestamp_ms: 2000,
            direction: "in".into(),
            peer_name: "waffle".into(),
            kind: "text".into(),
            bytes: 11,
            preview: "hello world".into(),
            text: "hello world".into(),
        });
        snap.clipboard.push(bridge::ClipboardItem {
            id: "c2".into(),
            timestamp_ms: 1000,
            direction: "out".into(),
            peer_name: "marble".into(),
            kind: "image".into(),
            bytes: 4096,
            preview: "Screenshot".into(),
            text: String::new(),
        });
        assert_eq!(clipboard_entries(&snap, ClipboardFilter::All, "").len(), 2);
        assert_eq!(
            clipboard_entries(&snap, ClipboardFilter::Text, "hello").len(),
            1
        );
        assert_eq!(
            clipboard_entries(&snap, ClipboardFilter::Images, "marble").len(),
            1
        );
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
