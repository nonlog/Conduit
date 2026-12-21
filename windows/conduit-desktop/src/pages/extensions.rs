//! Extensions & Studio page: grouped companion add-ons with clean ToggleSwitch
//! and icon-first Phone Studio controls with native hover tooltips.

#![cfg(windows)]

use crate::d2d::{TextAlign, VAlign};
use crate::icons;
use crate::model::{Action, FieldId, Model, StudioTab};
use crate::pages::DrawCtx;
use crate::ui::{self, ButtonStyle, RectF};

pub fn draw(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let start_y = y;
    let mut cur_y = y;

    // Section 1: Companion add-ons in one unified grouped surface.
    ui::draw_section_label(ctx.r, &ctx.paint, x, cur_y, w, &ui::t("Companion add-ons"));
    cur_y += 24.0;

    if model.snap.plugins.is_empty() {
        ui::draw_empty_state(
            ctx.r,
            &ctx.paint,
            RectF::new(x, cur_y, w, 124.0),
            &icons::BLOCKS,
            &ui::t("Companion add-ons"),
            &ui::t("Standby"),
        );
        cur_y += 136.0;
    } else {
        let row_h = 56.0;
        let total_h = model.snap.plugins.len() as f32 * row_h;
        ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, total_h));

        for (idx, plugin) in model.snap.plugins.iter().enumerate() {
            let ry = cur_y + idx as f32 * row_h;
            if idx > 0 {
                ui::draw_row_divider(ctx.r, &ctx.paint, x + 48.0, ry, w - 64.0);
            }
            let icon = match plugin.id.as_str() {
                "audio-output" | "audio" => &icons::VOLUME_2,
                "virtual-webcam" | "camera" => &icons::CAMERA,
                "telephony-sms" => &icons::PHONE,
                "remote-input" | "input" => &icons::MOUSE_POINTER,
                "cloud-files" | "storage" => &icons::FOLDER,
                "screen" => &icons::CAST,
                _ => &icons::BLOCKS,
            };
            let icon_col = if plugin.running {
                ctx.paint.accent
            } else if plugin.enabled {
                ctx.paint.text
            } else {
                ctx.paint.subdued
            };
            ctx.r
                .draw_icon(icon, x + 16.0, ry + (row_h - 16.0) * 0.5, 16.0, icon_col);

            let subtitle = if !plugin.summary.trim().is_empty() {
                plugin.summary.clone()
            } else if plugin.running {
                format!("{} · {}", ui::t("Running"), plugin.transport)
            } else if plugin.peer_ready {
                ui::t("Ready on phone")
            } else {
                ui::t("Standby")
            };
            ui::draw_settings_row_text(
                ctx.r,
                &ctx.paint,
                x + 48.0,
                ry,
                (w - 140.0).max(100.0),
                row_h,
                &ui::t(&plugin.name),
                &subtitle,
            );

            let dot_col = if plugin.running {
                ctx.paint.green
            } else if plugin.enabled {
                ctx.paint.accent
            } else {
                ctx.paint.faint
            };
            ui::draw_status_dot(ctx.r, x + w - 72.0, ry + row_h * 0.5, dot_col);

            ctx.toggle(
                x + w - 54.0,
                ry + (row_h - 20.0) * 0.5,
                plugin.enabled,
                false,
                Action::TogglePlugin(plugin.id.clone(), !plugin.enabled),
            );
        }
        cur_y += total_h + 22.0;
    }

    // Section 2: Phone studio segmented switcher + active studio surface.
    ui::draw_section_label(ctx.r, &ctx.paint, x, cur_y, w, &ui::t("Phone studio"));
    cur_y += 24.0;

    let tabs: Vec<(String, bool, Action)> = StudioTab::ALL
        .iter()
        .map(|tab| {
            (
                ui::t(tab.label()),
                model.studio_tab == *tab,
                Action::SetStudioTab(*tab),
            )
        })
        .collect();
    let tab_refs: Vec<(&str, bool, Action)> = tabs
        .iter()
        .map(|(l, a, act)| (l.as_str(), *a, act.clone()))
        .collect();
    ctx.segmented(x, cur_y, 32.0, &tab_refs);
    cur_y += 44.0;

    let tab_h = match model.studio_tab {
        StudioTab::Audio => draw_audio_tab(ctx, model, x, cur_y, w),
        StudioTab::Control => draw_control_tab(ctx, model, x, cur_y, w),
        StudioTab::Camera => draw_camera_tab(ctx, model, x, cur_y, w),
        StudioTab::Messages => draw_messages_tab(ctx, model, x, cur_y, w),
        StudioTab::Storage => draw_storage_tab(ctx, model, x, cur_y, w),
        StudioTab::Elevated => draw_elevated_tab(ctx, model, x, cur_y, w),
    };
    cur_y += tab_h;

    cur_y - start_y
}

fn draw_wrapped_header_text(
    ctx: &mut DrawCtx<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    title: &str,
    subtitle: &str,
) {
    ctx.r.draw_text(
        title,
        x,
        y + 8.0,
        w,
        20.0,
        13.5,
        600,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    ctx.r.draw_text(
        subtitle,
        x,
        y + 30.0,
        w,
        (h - 34.0).max(20.0),
        12.0,
        400,
        ctx.paint.subdued,
        TextAlign::Left,
        VAlign::Top,
        true,
    );
}

fn draw_audio_tab(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let h = 76.0;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, y, w, h));
    ctx.r
        .draw_icon(&icons::VOLUME_2, x + 16.0, y + 30.0, 16.0, ctx.paint.accent);
    draw_wrapped_header_text(
        ctx,
        x + 46.0,
        y + 4.0,
        (w - 148.0).max(120.0),
        h - 8.0,
        &ui::t("Stream PC audio to phone"),
        &ui::t("Route Windows system audio to your phone over LAN using the Conduit Audio add-on."),
    );
    let linked = model.snap.connection.linked;
    ctx.icon_button(
        RectF::new(x + w - 88.0, y + 22.0, 32.0, 32.0),
        &icons::PLAY,
        &ui::t("Start audio stream"),
        ButtonStyle::Accent,
        Action::AudioStart,
        !linked,
    );
    ctx.icon_button(
        RectF::new(x + w - 48.0, y + 22.0, 32.0, 32.0),
        &icons::SQUARE,
        &ui::t("Stop stream"),
        ButtonStyle::Standard,
        Action::AudioStop,
        false,
    );
    h + 12.0
}

fn draw_control_tab(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let start_y = y;
    let mut cur_y = y;
    let ps = &model.snap.phone_state;

    // Grouped surface: media transport rail + remote keyboard & torch row.
    let media_h = 104.0;
    let input_h = 84.0;
    let total_h = media_h + input_h;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, total_h));

    let media_title = if ps.media_title.is_empty() {
        ui::t("No active media session")
    } else {
        ps.media_title.clone()
    };
    let media_sub = if ps.media_artist.is_empty() && ps.media_app.is_empty() {
        format!(
            "{} {}% · {}",
            ui::t("Volume"),
            ps.volume_pct,
            if ps.ringer_mode.is_empty() {
                "normal"
            } else {
                &ps.ringer_mode
            }
        )
    } else {
        format!(
            "{} · {} · {}%",
            ps.media_artist, ps.media_app, ps.volume_pct
        )
    };
    ui::draw_settings_row_text(
        ctx.r,
        &ctx.paint,
        x + 16.0,
        cur_y + 4.0,
        w - 32.0,
        52.0,
        &media_title,
        &media_sub,
    );

    // Pure icon-only media & volume transport dock
    let mut bx = x + 16.0;
    let by = cur_y + 60.0;
    let controls: [(&str, &icons::Icon, &'static str, bool); 6] = [
        ("Prev", &icons::SKIP_BACK, "prev", false),
        (
            if ps.media_playing { "Pause" } else { "Play" },
            if ps.media_playing {
                &icons::PAUSE
            } else {
                &icons::PLAY
            },
            "play_pause",
            true,
        ),
        ("Next", &icons::SKIP_FORWARD, "next", false),
        ("Vol -", &icons::VOLUME_1, "vol_down", false),
        ("Vol +", &icons::VOLUME_2, "vol_up", false),
        ("Mute", &icons::VOLUME_X, "mute", false),
    ];
    for (idx, (tip, icon, cmd, primary)) in controls.iter().enumerate() {
        if idx == 3 {
            ctx.r.draw_line(
                bx + 2.0,
                by + 6.0,
                bx + 2.0,
                by + 26.0,
                1.0,
                ctx.paint.divider,
            );
            bx += 12.0;
        }
        ctx.icon_button(
            RectF::new(bx, by, 34.0, 32.0),
            icon,
            &ui::t(tip),
            if *primary {
                ButtonStyle::Accent
            } else {
                ButtonStyle::Standard
            },
            Action::MediaCommand(cmd),
            false,
        );
        bx += 40.0;
    }

    // Row 2: Remote keyboard input + icon-only Send & Torch toggle
    let row2_y = cur_y + media_h;
    ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, row2_y, w - 32.0);
    ctx.r.draw_text(
        &ui::t("Type on phone & quick toggles"),
        x + 16.0,
        row2_y + 10.0,
        w - 32.0,
        20.0,
        12.5,
        600,
        ctx.paint.subdued,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    let input_w = (w - 112.0).max(160.0);
    ctx.text_box(
        RectF::new(x + 16.0, row2_y + 38.0, input_w, 32.0),
        FieldId::PhoneType,
        &model.phone_type_input,
        &ui::t("Text to send to phone keyboard..."),
    );
    ctx.icon_button(
        RectF::new(x + 24.0 + input_w, row2_y + 38.0, 32.0, 32.0),
        &icons::SEND,
        &ui::t("Send text"),
        ButtonStyle::Accent,
        Action::SendPhoneType,
        model.phone_type_input.value.trim().is_empty(),
    );
    ctx.icon_button(
        RectF::new(x + 62.0 + input_w, row2_y + 38.0, 32.0, 32.0),
        &icons::FLASHLIGHT,
        &ui::t(if ps.torch_on {
            "Torch: On"
        } else {
            "Torch: Off"
        }),
        if ps.torch_on {
            ButtonStyle::Accent
        } else {
            ButtonStyle::Standard
        },
        Action::ToggleTorch,
        false,
    );

    cur_y += total_h + 12.0;
    cur_y - start_y
}

fn draw_camera_tab(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let h = 76.0;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, y, w, h));
    ctx.r.draw_icon(
        &icons::CAMERA_STILL,
        x + 16.0,
        y + 30.0,
        16.0,
        ctx.paint.accent,
    );
    draw_wrapped_header_text(
        ctx,
        x + 46.0,
        y + 4.0,
        (w - 148.0).max(120.0),
        h - 8.0,
        &ui::t("Remote shutter & phone screenshot"),
        &ui::t("Capture a photo or screenshot from your phone directly into your received folder."),
    );
    let linked = model.snap.connection.linked;
    ctx.icon_button(
        RectF::new(x + w - 88.0, y + 22.0, 32.0, 32.0),
        &icons::CAMERA_STILL,
        &ui::t("Snap photo"),
        ButtonStyle::Accent,
        Action::SnapPhoto,
        !linked,
    );
    ctx.icon_button(
        RectF::new(x + w - 48.0, y + 22.0, 32.0, 32.0),
        &icons::SMARTPHONE,
        &ui::t("Phone screenshot"),
        ButtonStyle::Standard,
        Action::PhoneScreenshot,
        !linked,
    );
    h + 12.0
}

fn draw_messages_tab(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let has_status = !model.snap.phone_state.sms_status.is_empty();
    let h = if has_status { 142.0 } else { 120.0 };
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, y, w, h));
    ctx.r.draw_text(
        &ui::t("Calls & SMS from desktop"),
        x + 16.0,
        y + 10.0,
        w - 32.0,
        20.0,
        12.5,
        600,
        ctx.paint.subdued,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    let field_w = (w - 72.0).max(160.0);
    ctx.text_box(
        RectF::new(x + 16.0, y + 36.0, field_w, 32.0),
        FieldId::DialNumber,
        &model.dial_number,
        &ui::t("Phone number (e.g. +1 555 0100)"),
    );
    ctx.icon_button(
        RectF::new(x + 24.0 + field_w, y + 36.0, 32.0, 32.0),
        &icons::PHONE,
        &ui::t("Dial phone"),
        ButtonStyle::Standard,
        Action::DialPhone,
        model.dial_number.value.trim().is_empty(),
    );
    ctx.text_box(
        RectF::new(x + 16.0, y + 76.0, field_w, 32.0),
        FieldId::SmsBody,
        &model.sms_body,
        &ui::t("SMS message body..."),
    );
    ctx.icon_button(
        RectF::new(x + 24.0 + field_w, y + 76.0, 32.0, 32.0),
        &icons::SEND,
        &ui::t("Send SMS"),
        ButtonStyle::Accent,
        Action::SendSms,
        model.dial_number.value.trim().is_empty() || model.sms_body.value.trim().is_empty(),
    );
    if has_status {
        ctx.r.draw_text(
            &model.snap.phone_state.sms_status,
            x + 16.0,
            y + 114.0,
            w - 32.0,
            18.0,
            11.5,
            400,
            ctx.paint.subdued,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
    }
    h + 12.0
}

fn draw_storage_tab(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let start_y = y;
    let mut cur_y = y;
    let rs = &model.snap.remote_storage;

    // Toolbar card: path + pure icon actions (Up, Load, New folder)
    let bar_h = 84.0;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, bar_h));
    let cur_path = if rs.current_path.is_empty() {
        "/"
    } else {
        rs.current_path.as_str()
    };
    ctx.r.draw_text(
        &format!("{} {}", ui::t("Path:"), cur_path),
        x + 16.0,
        cur_y + 10.0,
        (w - 112.0).max(100.0),
        26.0,
        12.5,
        600,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    ctx.icon_button(
        RectF::new(x + w - 84.0, cur_y + 8.0, 30.0, 28.0),
        &icons::ARROW_UP,
        &ui::t("Up"),
        ButtonStyle::Standard,
        Action::StorageUp,
        rs.current_path.is_empty() || rs.current_path == "/",
    );
    ctx.icon_button(
        RectF::new(x + w - 46.0, cur_y + 8.0, 30.0, 28.0),
        &icons::REFRESH,
        &ui::t("Load"),
        ButtonStyle::Accent,
        Action::StorageList(rs.current_path.clone()),
        false,
    );
    let nf_w = (w - 72.0).max(140.0);
    ctx.text_box(
        RectF::new(x + 16.0, cur_y + 44.0, nf_w, 30.0),
        FieldId::NewFolder,
        &model.new_folder_input,
        &ui::t("New folder name..."),
    );
    ctx.icon_button(
        RectF::new(x + 24.0 + nf_w, cur_y + 44.0, 32.0, 30.0),
        &icons::FOLDER_PLUS,
        &ui::t("New folder"),
        ButtonStyle::Standard,
        Action::StorageCreateFolder,
        model.new_folder_input.value.trim().is_empty(),
    );
    cur_y += bar_h + 12.0;

    if rs.entries.is_empty() {
        ui::draw_empty_state(
            ctx.r,
            &ctx.paint,
            RectF::new(x, cur_y, w, 140.0),
            &icons::FOLDER,
            &ui::t("Storage"),
            &ui::t("Click Load to browse files on your paired phone."),
        );
        cur_y += 152.0;
        return cur_y - start_y;
    }

    let shown = rs.entries.len().min(40);
    let row_h = 44.0;
    let list_h = shown as f32 * row_h;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, list_h));
    for (idx, entry) in rs.entries.iter().take(shown).enumerate() {
        let ry = cur_y + idx as f32 * row_h;
        if idx > 0 {
            ui::draw_row_divider(ctx.r, &ctx.paint, x + 44.0, ry, w - 60.0);
        }
        let icon = if entry.is_dir {
            &icons::FOLDER
        } else {
            &icons::FILE_TEXT
        };
        ctx.r.draw_icon(
            icon,
            x + 16.0,
            ry + 14.0,
            16.0,
            if entry.is_dir {
                ctx.paint.accent
            } else {
                ctx.paint.subdued
            },
        );
        ctx.r.draw_text(
            &entry.name,
            x + 44.0,
            ry,
            (w - 100.0).max(100.0),
            row_h,
            13.0,
            if entry.is_dir { 600 } else { 400 },
            ctx.paint.text,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        if entry.is_dir {
            ctx.icon_button(
                RectF::new(x + w - 44.0, ry + 8.0, 28.0, 28.0),
                &icons::CHEVRON_RIGHT,
                &ui::t("Open"),
                ButtonStyle::Ghost,
                Action::StorageList(entry.rel_path.clone()),
                false,
            );
        } else {
            ctx.icon_button(
                RectF::new(x + w - 44.0, ry + 8.0, 28.0, 28.0),
                &icons::DOWNLOAD,
                &ui::t("Download"),
                ButtonStyle::Standard,
                Action::StoragePull(entry.rel_path.clone()),
                false,
            );
        }
    }
    cur_y += list_h + 12.0;
    cur_y - start_y
}

fn draw_elevated_tab(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let start_y = y;
    let mut cur_y = y;
    let el = &model.snap.elevated;

    let head_h = 74.0;
    let wire_h = if model.wireless_open { 76.0 } else { 0.0 };
    let total_h = head_h + wire_h;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, total_h));

    let dot_col = if el.is_active() {
        ctx.paint.green
    } else {
        ctx.paint.faint
    };
    ui::draw_status_dot(ctx.r, x + 20.0, cur_y + 24.0, dot_col);
    let status_word = ui::t(if el.is_active() { "Active" } else { "Standard" });
    let title_line = format!("{} · {}", ui::t(el.mode_label()), status_word);
    let summary = if el.summary.is_empty() {
        ui::t("Grant sensitive notifications and background clipboard via USB or Wireless ADB.")
    } else {
        el.summary.clone()
    };
    draw_wrapped_header_text(
        ctx,
        x + 34.0,
        cur_y + 4.0,
        (w - 136.0).max(120.0),
        head_h - 8.0,
        &title_line,
        &summary,
    );

    ctx.icon_button(
        RectF::new(x + w - 88.0, cur_y + 21.0, 32.0, 32.0),
        &icons::SHIELD,
        &ui::t("Grant via ADB"),
        ButtonStyle::Accent,
        Action::GrantElevated,
        false,
    );
    ctx.icon_button(
        RectF::new(x + w - 48.0, cur_y + 21.0, 32.0, 32.0),
        &icons::WIFI,
        &ui::t("Wireless ADB"),
        if model.wireless_open {
            ButtonStyle::AccentGhost
        } else {
            ButtonStyle::Standard
        },
        Action::ToggleWirelessAdb,
        false,
    );

    if model.wireless_open {
        let wy = cur_y + head_h;
        ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, wy, w - 32.0);
        ctx.r.draw_text(
            &ui::t("Wireless ADB pairing & connect"),
            x + 16.0,
            wy + 8.0,
            w - 32.0,
            18.0,
            12.0,
            600,
            ctx.paint.subdued,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        let ep_w = (w - 228.0).max(120.0);
        ctx.text_box(
            RectF::new(x + 16.0, wy + 34.0, ep_w, 32.0),
            FieldId::WirelessEndpoint,
            &model.wireless_endpoint,
            &ui::t("192.168.1.x:port"),
        );
        ctx.text_box(
            RectF::new(x + 24.0 + ep_w, wy + 34.0, 106.0, 32.0),
            FieldId::WirelessCode,
            &model.wireless_code,
            &ui::t("6-digit code"),
        );
        ctx.icon_button(
            RectF::new(x + 138.0 + ep_w, wy + 34.0, 32.0, 32.0),
            &icons::LINK,
            &ui::t("Pair"),
            ButtonStyle::Standard,
            Action::WirelessAdbPair,
            model.wireless_endpoint.value.trim().is_empty()
                || model.wireless_code.value.trim().is_empty(),
        );
        ctx.icon_button(
            RectF::new(x + 176.0 + ep_w, wy + 34.0, 32.0, 32.0),
            &icons::ZAP,
            &ui::t("Connect"),
            ButtonStyle::Accent,
            Action::WirelessAdbConnect,
            model.wireless_endpoint.value.trim().is_empty(),
        );
    }

    cur_y += total_h + 12.0;
    cur_y - start_y
}
