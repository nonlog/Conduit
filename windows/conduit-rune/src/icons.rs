//! Vector navigation and action icons using Lucide's 24px stroke conventions.
//! Rendered directly by Rune's SVG glyph atlas: no emoji, icon fonts, or WebView.
//! Lucide icons: https://lucide.dev/ (ISC License).

use rune::Icon;

/// Shared native brand mark; theme color is supplied by Rune, never a bitmap tile.
pub static CONDUIT: Icon = Icon {
    name: "conduit-link-mark",
    view: 24.0,
    body: include_str!("../../conduit-daemon/assets/conduit-mark.fragment.svg"),
};

macro_rules! lucide {
    ($name:ident, $label:literal, $body:literal) => {
        pub static $name: Icon = Icon {
            name: $label,
            view: 24.0,
            body: $body,
        };
    };
}

lucide!(
    HOME,
    "lucide-house",
    r#"<path d="m3 10 9-7 9 7v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V10Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/><path d="M9 22v-8h6v8" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    TRANSFER,
    "lucide-file-up",
    r#"<path d="M14 2v6h6M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8l-6-6Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/><path d="m12 18 0-7m-3 3 3-3 3 3" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    BELL,
    "lucide-bell",
    r#"<path d="M18 8a6 6 0 0 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9ZM10 21h4" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    BELL_OFF,
    "lucide-bell-off",
    r#"<path d="M8.7 3A6 6 0 0 1 18 8a21.3 21.3 0 0 0 .6 5M17 17H3s3-2 3-9a4.67 4.67 0 0 1 .3-1.7M10.3 21a1.94 1.94 0 0 0 3.4 0M2 2l20 20" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    LINK,
    "lucide-link",
    r#"<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    QR_CODE,
    "lucide-qr-code",
    r#"<rect x="3" y="3" width="7" height="7" rx="1" fill="none" stroke="currentColor" stroke-width="1.75"/><rect x="14" y="3" width="7" height="7" rx="1" fill="none" stroke="currentColor" stroke-width="1.75"/><rect x="3" y="14" width="7" height="7" rx="1" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M14 14h3v3h-3ZM21 14v3M17 21h4M14 18v3" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    SETTINGS,
    "lucide-settings",
    r#"<path d="M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8Z" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06-2 2-.06-.06A1.65 1.65 0 0 0 16 18.5a1.65 1.65 0 0 0-1.2 1.5V21h-5.6v-1a1.65 1.65 0 0 0-1.2-1.5 1.65 1.65 0 0 0-1.73.32l-.06.06-2-2 .06-.06A1.65 1.65 0 0 0 4.6 15a1.65 1.65 0 0 0-1.6-1.15H2v-3.7h1A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06 2-2 .06.06A1.65 1.65 0 0 0 8 5.5 1.65 1.65 0 0 0 9.2 4V3h5.6v1A1.65 1.65 0 0 0 16 5.5a1.65 1.65 0 0 0 1.73-.32l.06-.06 2 2-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.6 1.15h1v3.7h-1A1.65 1.65 0 0 0 19.4 15Z" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    INFO,
    "lucide-info",
    r#"<circle cx="12" cy="12" r="10" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M12 11v5M12 8h.01" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#
);
lucide!(
    SMARTPHONE,
    "lucide-smartphone",
    r#"<rect x="5" y="2" width="14" height="20" rx="2" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M11 18h2" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>"#
);
lucide!(
    MONITOR,
    "lucide-monitor",
    r#"<rect x="2" y="3" width="20" height="14" rx="2" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M8 21h8M12 17v4" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>"#
);
lucide!(
    SEND,
    "lucide-send",
    r#"<path d="m22 2-7 20-4-9-9-4 20-7ZM22 2 11 13" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    ARROW_UP_RIGHT,
    "lucide-arrow-up-right",
    r#"<path d="M7 17 17 7M7 7h10v10" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    CHECK,
    "lucide-check",
    r#"<path d="m5 12 4 4L19 6" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    FOLDER,
    "lucide-folder",
    r#"<path d="M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/>"#
);

lucide!(
    FILE_IMAGE,
    "file-image",
    r#"<rect x="3" y="3" width="18" height="18" rx="3" fill="none" stroke="currentColor" stroke-width="1.7"/><circle cx="8" cy="8" r="1.5" fill="currentColor"/><path d="m3 16 5-5 4 4 3-3 6 6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>"#
);
lucide!(
    FILE_ARCHIVE,
    "file-archive",
    r#"<rect x="4" y="3" width="16" height="18" rx="2" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M12 3v11m-2 3h4v3h-4zM10 6h4m-4 4h4" fill="none" stroke="currentColor" stroke-width="1.7"/>"#
);
lucide!(
    FILE_VIDEO,
    "file-video",
    r#"<rect x="3" y="4" width="18" height="16" rx="3" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="m10 8 6 4-6 4z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>"#
);
lucide!(
    FILE_AUDIO,
    "file-audio",
    r#"<path d="M9 18V5l11-2v13M9 9l11-2" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><ellipse cx="6" cy="18" rx="3" ry="3" fill="none" stroke="currentColor" stroke-width="1.7"/><ellipse cx="17" cy="16" rx="3" ry="3" fill="none" stroke="currentColor" stroke-width="1.7"/>"#
);
lucide!(
    FILE_TEXT,
    "file-text",
    r#"<path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9l-6-6zm0 0v6h6M8 13h8M8 17h5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    CLOSE,
    "close",
    r#"<path d="m6 6 12 12M18 6 6 18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>"#
);
lucide!(
    SHIELD,
    "lucide-shield-check",
    r#"<path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/><path d="m9 12 2 2 4-4" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    BLOCKS,
    "lucide-blocks",
    r#"<rect x="14" y="3" width="7" height="7" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M10 21V8a1 1 0 0 0-1-1H4a1 1 0 0 0-1 1v12a1 1 0 0 0 1 1h15a1 1 0 0 0 1-1v-5a1 1 0 0 0-1-1H3" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    ZAP,
    "lucide-zap",
    r#"<path d="M13 2 3 14h8l-1 8 10-12h-8l1-8Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    CAST,
    "lucide-cast",
    r#"<path d="M2 8V6a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-6M2 12a9 9 0 0 1 8 8M2 16a5 5 0 0 1 4 4" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/><circle cx="2.5" cy="19.5" r="1" fill="currentColor"/>"#
);
lucide!(
    CAMERA,
    "lucide-video",
    r#"<rect x="2" y="6" width="14" height="12" rx="2" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="m16 10 6-3v10l-6-3v-4Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/>"#
);
lucide!(
    MESSAGE_SQUARE,
    "lucide-message-square",
    r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v10Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    MOUSE_POINTER,
    "lucide-mouse-pointer",
    r#"<path d="m4 4 7.07 17 2.51-7.39L21 11.07 4 4Zm9.58 9.58 6.42 6.42" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    WIFI,
    "lucide-wifi",
    r#"<path d="M2 8.82a15 15 0 0 1 20 0M5 12.85a10 10 0 0 1 14 0M8.5 16.43a5 5 0 0 1 7 0" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="20" r="1.2" fill="currentColor"/>"#
);
lucide!(
    SEARCH,
    "lucide-search",
    r#"<circle cx="11" cy="11" r="7" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="m21 21-4.35-4.35" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    LAYERS,
    "lucide-layers",
    r#"<path d="m12 2 10 5-10 5L2 7l10-5ZM2 12l10 5 10-5M2 17l10 5 10-5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    POWER,
    "lucide-power",
    r#"<path d="M12 2v10M18.4 6.6a9 9 0 1 1-12.77.04" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    REFRESH,
    "lucide-refresh-cw",
    r#"<path d="M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8M3 3v5h5M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16M16 16h5v5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    EXTERNAL_LINK,
    "lucide-external-link",
    r#"<path d="M15 3h6v6M10 14 21 3M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    CHEVRON_RIGHT,
    "lucide-chevron-right",
    r#"<path d="m9 18 6-6-6-6" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    PLAY,
    "lucide-play",
    r#"<path d="m6 4 14 8-14 8V4Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    PAUSE,
    "lucide-pause",
    r#"<rect x="6" y="4" width="4" height="16" rx="1" fill="none" stroke="currentColor" stroke-width="1.75"/><rect x="14" y="4" width="4" height="16" rx="1" fill="none" stroke="currentColor" stroke-width="1.75"/>"#
);
lucide!(
    SKIP_BACK,
    "lucide-skip-back",
    r#"<path d="M19 20 9 12l10-8v16ZM5 19V5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    SKIP_FORWARD,
    "lucide-skip-forward",
    r#"<path d="m5 4 10 8-10 8V4ZM19 5v14" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    FLASHLIGHT,
    "lucide-flashlight",
    r#"<path d="M18 6c0 2-2 2-2 4v10a2 2 0 0 1-2 2h-4a2 2 0 0 1-2-2V10c0-2-2-2-2-4V2h12v4ZM6 6h12M12 12v2" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    VOLUME_2,
    "lucide-volume-2",
    r#"<path d="M11 5 6 9H2v6h4l5 4V5ZM15.54 8.46a5 5 0 0 1 0 7.07M19.07 4.93a10 10 0 0 1 0 14.14" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    VOLUME_1,
    "lucide-volume-1",
    r#"<path d="M11 5 6 9H2v6h4l5 4V5ZM15.54 8.46a5 5 0 0 1 0 7.07" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    VOLUME_X,
    "lucide-volume-x",
    r#"<path d="M11 5 6 9H2v6h4l5 4V5ZM22 9l-6 6M16 9l6 6" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    VIBRATE,
    "lucide-vibrate",
    r#"<rect x="8" y="5" width="8" height="14" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="m2 8 2 2-2 2 2 2-2 2M22 8l-2 2 2 2-2 2 2 2" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    CAMERA_STILL,
    "lucide-camera",
    r#"<path d="M14.5 4h-5L7 7H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-3l-2.5-3Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="13" r="3" fill="none" stroke="currentColor" stroke-width="1.75"/>"#
);
lucide!(
    EYE_OFF,
    "lucide-eye-off",
    r#"<path d="M9.88 9.88a3 3 0 1 0 4.24 4.24M10.73 5.08A10.43 10.43 0 0 1 12 5c7 0 10 7 10 7a13.16 13.16 0 0 1-1.67 2.68M6.61 6.61A13.526 13.526 0 0 0 2 12s3 7 10 7a9.74 9.74 0 0 0 5.39-1.61M2 2l20 20" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    SQUARE,
    "lucide-square",
    r#"<rect x="5" y="5" width="14" height="14" rx="2" fill="none" stroke="currentColor" stroke-width="1.75"/>"#
);
lucide!(
    KEYBOARD,
    "lucide-keyboard",
    r#"<rect x="2" y="5" width="20" height="14" rx="2" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M6 9h.01M10 9h.01M14 9h.01M18 9h.01M8 13h.01M12 13h.01M16 13h.01M7 16h10" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>"#
);
lucide!(
    ARROW_LEFT,
    "lucide-arrow-left",
    r#"<path d="m12 19-7-7 7-7M19 12H5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    ARROW_UP,
    "lucide-arrow-up",
    r#"<path d="m5 12 7-7 7 7M12 19V5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    LOCK,
    "lucide-lock",
    r#"<rect x="4" y="11" width="16" height="10" rx="2" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M7 11V7a5 5 0 0 1 10 0v4" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    PHONE,
    "lucide-phone",
    r#"<path d="M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6 19.79 19.79 0 0 1-3.07-8.67A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72c.127.96.361 1.903.7 2.81a2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45c.907.339 1.85.573 2.81.7A2 2 0 0 1 22 16.92Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    PHONE_OFF,
    "lucide-phone-off",
    r#"<path d="M10.68 13.31a16 16 0 0 0 3.41 2.6l1.27-1.27a2 2 0 0 1 2.11-.45c.907.339 1.85.573 2.81.7A2 2 0 0 1 22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07M14.5 2.5 2 15M6.59 6.59A19.79 19.79 0 0 1 2 4.18 2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72c.127.96.361 1.903.7 2.81" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    DOWNLOAD,
    "lucide-download",
    r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5M12 15V3" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    FOLDER_PLUS,
    "lucide-folder-plus",
    r#"<path d="M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/><path d="M12 11v6M9 14h6" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>"#
);
lucide!(
    TRASH,
    "lucide-trash-2",
    r#"<path d="M3 6h18M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2M10 11v6M14 11v6" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    COPY,
    "lucide-copy",
    r#"<rect x="9" y="9" width="13" height="13" rx="2" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    ALERT_CIRCLE,
    "lucide-alert-circle",
    r#"<circle cx="12" cy="12" r="10" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M12 8v4M12 16h.01" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#
);
lucide!(
    ROTATE_CCW,
    "lucide-rotate-ccw",
    r#"<path d="M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
lucide!(
    PLUS,
    "lucide-plus",
    r#"<path d="M12 5v14M5 12h14" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_brand_mark_keeps_both_link_interiors_hollow() {
        // Rune's glyph parser does not inherit attributes from SVG groups.
        // Compare actual coverage inside each loop, not just nonempty pixels.
        let alpha = rune::text::icon_coverage(&CONDUIT, 48);
        assert_eq!(alpha.len(), 48 * 48);
        assert!(alpha.iter().any(|value| *value > 128));
        for (x, y) in [(32, 14), (16, 34)] {
            assert!(alpha[y * 48 + x] < 32, "link interior is filled at {x},{y}");
        }
    }

    #[test]
    fn every_sidebar_icon_has_visible_strokes() {
        for icon in [
            &CONDUIT,
            &HOME,
            &TRANSFER,
            &BELL,
            &BELL_OFF,
            &LINK,
            &QR_CODE,
            &SETTINGS,
            &INFO,
            &FILE_IMAGE,
            &FILE_ARCHIVE,
            &FILE_VIDEO,
            &FILE_AUDIO,
            &FILE_TEXT,
            &MONITOR,
            &CLOSE,
            &SHIELD,
            &BLOCKS,
            &ZAP,
            &CAST,
            &CAMERA,
            &MESSAGE_SQUARE,
            &MOUSE_POINTER,
            &WIFI,
            &SEARCH,
            &LAYERS,
            &POWER,
            &REFRESH,
            &EXTERNAL_LINK,
            &CHEVRON_RIGHT,
            &PLAY,
            &PAUSE,
            &SKIP_BACK,
            &SKIP_FORWARD,
            &FLASHLIGHT,
            &VOLUME_2,
            &VOLUME_1,
            &VOLUME_X,
            &VIBRATE,
            &CAMERA_STILL,
            &EYE_OFF,
            &SQUARE,
            &KEYBOARD,
            &ARROW_LEFT,
            &ARROW_UP,
            &LOCK,
            &PHONE,
            &PHONE_OFF,
            &DOWNLOAD,
            &FOLDER_PLUS,
            &TRASH,
            &COPY,
            &ALERT_CIRCLE,
            &ROTATE_CCW,
            &PLUS,
        ] {
            assert!(
                rune::text::icon_coverage(icon, 24)
                    .iter()
                    .any(|alpha| *alpha > 0),
                "{} is blank",
                icon.name
            );
        }
    }
}
