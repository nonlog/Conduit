//! Overview page: Hero Phone Hub with single focal CTA, pure icon-only quick dock, and zero-pill metadata.

#![cfg(windows)]

use crate::d2d::{TextAlign, VAlign};
use crate::icons;
use crate::model::{Action, Model, Page};
use crate::notification_time;
use crate::pages::DrawCtx;
use crate::ui::{self, ButtonStyle, RectF};

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn draw(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let start_y = y;
    let mut cur_y = y;

    // 1. Hero Device Hub (clean single-elevation surface)
    let hub_h = 186.0;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, hub_h));

    let selected = model.selected_peer();
    let selected_is_desktop = selected.is_some_and(crate::bridge::PeerDevice::is_desktop);
    let peer_wp_key = selected
        .map(|p| {
            let mut key = String::from("peer_wp_");
            key.push_str(&p.id);
            key
        })
        .filter(|k| ctx.r.has_image(k));
    let wp_key: Option<&str> = peer_wp_key
        .as_deref()
        .or_else(|| (!selected_is_desktop && ctx.r.has_image("wallpaper")).then_some("wallpaper"));
    let bezel_col = if ctx.paint.dark {
        crate::theme::Rgba::from_rgb(0x0b0d11)
    } else {
        crate::theme::Rgba::from_rgb(0x1f2430)
    };
    let hero_x = x + 20.0;
    let hero_w = if selected_is_desktop {
        // Sleek widescreen desktop monitor silhouette
        let mon_w = 104.0;
        let mon_h = 72.0;
        let mon_y = cur_y + (hub_h - (mon_h + 18.0)) * 0.5;
        ctx.r
            .fill_rounded_rect(hero_x, mon_y, mon_w, mon_h, 10.0, bezel_col);
        ctx.r
            .stroke_rounded_rect(hero_x, mon_y, mon_w, mon_h, 10.0, 1.5, ctx.paint.line);
        let scr_x = hero_x + 4.0;
        let scr_y = mon_y + 4.0;
        let scr_w = mon_w - 8.0;
        let scr_h = mon_h - 8.0;
        if !wp_key.is_some_and(|key| {
            ctx.r
                .draw_image_rounded(key, scr_x, scr_y, scr_w, scr_h, 6.5, true, false)
        }) {
            ctx.r
                .fill_rounded_rect(scr_x, scr_y, scr_w, scr_h, 6.5, ctx.paint.card_secondary);
            ctx.r.draw_icon(
                &icons::MONITOR,
                scr_x + (scr_w - 26.0) * 0.5,
                scr_y + (scr_h - 26.0) * 0.5,
                26.0,
                ctx.paint.accent,
            );
        }
        let neck_w = 14.0;
        let neck_h = 12.0;
        ctx.r.fill_rect(
            hero_x + (mon_w - neck_w) * 0.5,
            mon_y + mon_h,
            neck_w,
            neck_h,
            bezel_col,
        );
        let base_w = 46.0;
        let base_h = 4.5;
        ctx.r.fill_rounded_rect(
            hero_x + (mon_w - base_w) * 0.5,
            mon_y + mon_h + neck_h - 1.0,
            base_w,
            base_h,
            2.2,
            bezel_col,
        );
        mon_w
    } else {
        // Sleek 9:19.5 live wallpaper phone silhouette
        let phone_w = 72.0;
        let phone_h = 148.0;
        let phone_y = cur_y + (hub_h - phone_h) * 0.5;
        ctx.r
            .fill_rounded_rect(hero_x, phone_y, phone_w, phone_h, 14.0, bezel_col);
        ctx.r
            .stroke_rounded_rect(hero_x, phone_y, phone_w, phone_h, 14.0, 1.5, ctx.paint.line);
        let scr_x = hero_x + 3.5;
        let scr_y = phone_y + 3.5;
        let scr_w = phone_w - 7.0;
        let scr_h = phone_h - 7.0;
        if !wp_key.is_some_and(|key| {
            ctx.r
                .draw_image_rounded(key, scr_x, scr_y, scr_w, scr_h, 10.5, true, false)
        }) {
            ctx.r
                .fill_rounded_rect(scr_x, scr_y, scr_w, scr_h, 10.5, ctx.paint.card_secondary);
            ctx.r.draw_icon(
                &icons::SMARTPHONE,
                scr_x + (scr_w - 22.0) * 0.5,
                scr_y + (scr_h - 22.0) * 0.5,
                22.0,
                ctx.paint.faint,
            );
        }
        ctx.r.fill_circle(
            hero_x + phone_w * 0.5,
            scr_y + 6.5,
            1.8,
            crate::theme::Rgba::BLACK.alpha(0.55),
        );
        ctx.r.fill_rounded_rect(
            hero_x + phone_w * 0.5 - 12.0,
            scr_y + scr_h - 6.0,
            24.0,
            2.2,
            1.1,
            crate::theme::Rgba::WHITE.alpha(0.65),
        );
        phone_w
    };

    // Right side: device title + zero-pill inline metadata + focal action rail
    let info_x = hero_x + hero_w + 24.0;
    let info_w = (w - (info_x - x) - 22.0).max(160.0);
    let paused = model.snap.connection.paused || selected.is_some_and(|p| p.state == "paused");
    let linked = if let Some(peer) = selected {
        peer.state == "connected"
    } else {
        model.snap.connection.linked
    };
    let connecting = selected.is_some_and(|p| p.state == "connecting");
    let paired = model.snap.pairing.paired || !model.snap.peers.is_empty();
    let device_name = if let Some(peer) = selected {
        if !peer.name.is_empty() {
            peer.name.clone()
        } else {
            peer.id.clone()
        }
    } else if !model.snap.connection.device.is_empty() {
        model.snap.connection.device.clone()
    } else if !model.snap.pairing.device.is_empty() {
        model.snap.pairing.device.clone()
    } else {
        ui::t("No paired phone")
    };

    ctx.r.draw_text(
        &device_name,
        info_x,
        cur_y + 22.0,
        info_w,
        28.0,
        20.0,
        600,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );

    // Zero-pill live metadata row: 6px live dot + crisp middot-separated telemetry
    let dot_col = if paused {
        ctx.paint.amber
    } else if linked {
        ctx.paint.green
    } else {
        ctx.paint.faint
    };
    ui::draw_status_dot(ctx.r, info_x + 4.0, cur_y + 62.0, dot_col);

    let mut meta_parts: Vec<String> = Vec::new();
    if selected.is_some() {
        let kind = if selected_is_desktop {
            "Computer"
        } else {
            "Phone"
        };
        meta_parts.push(ui::t(kind));
    }
    let state_word = if paused {
        ui::t("Paused")
    } else if linked {
        ui::t("Connected")
    } else if connecting {
        ui::t("Connecting")
    } else if paired {
        ui::t("Offline")
    } else {
        ui::t("Not paired")
    };
    meta_parts.push(state_word);
    let snap_matches_selected = selected.is_none_or(|p| {
        model.snap.connection.device.is_empty() || model.snap.connection.device == p.name
    });
    let show_live_telemetry = linked && !selected_is_desktop && snap_matches_selected;
    let active_route = selected
        .map(|p| p.route.as_str())
        .filter(|r| !r.is_empty())
        .unwrap_or(model.snap.connection.route.as_str());
    if linked && !active_route.is_empty() {
        meta_parts.push(ui::route_label(active_route));
    }
    if show_live_telemetry && model.snap.battery.known {
        let charge = if model.snap.battery.charging { "+" } else { "" };
        meta_parts.push(format!("{}%{charge}", model.snap.battery.level));
    }
    if show_live_telemetry && model.snap.usb_adb.reverse_active {
        meta_parts.push("USB".to_string());
    }
    if show_live_telemetry && model.snap.elevated.is_active() {
        meta_parts.push(ui::t("Enhanced"));
    }
    let meta_line = meta_parts.join(" · ");
    ctx.r.draw_text(
        &meta_line,
        info_x + 14.0,
        cur_y + 52.0,
        info_w - 14.0,
        20.0,
        12.5,
        500,
        if linked {
            ctx.paint.subdued
        } else {
            ctx.paint.faint
        },
        TextAlign::Left,
        VAlign::Center,
        false,
    );

    // Live media now-playing or subtle connection hint
    let sub_line = if show_live_telemetry
        && model.snap.phone_state.known
        && !model.snap.phone_state.media_title.is_empty()
    {
        if model.snap.phone_state.media_artist.is_empty() {
            model.snap.phone_state.media_title.clone()
        } else {
            format!(
                "{} — {}",
                model.snap.phone_state.media_title, model.snap.phone_state.media_artist
            )
        }
    } else if linked && selected_is_desktop {
        ui::t("Ready to transfer files, sync clipboard, and share links.")
    } else if linked {
        ui::t("Ready to transfer files, sync clipboard, and mirror notifications.")
    } else {
        ui::t("Connect your phone on the same Wi-Fi or pair a device.")
    };
    ctx.r.draw_text(
        &sub_line,
        info_x,
        cur_y + 78.0,
        info_w,
        20.0,
        12.0,
        400,
        ctx.paint.faint,
        TextAlign::Left,
        VAlign::Center,
        false,
    );

    // Focal Action Rail: ONE crisp Accent primary CTA + sleek pure icon-only quick dock
    let bar_y = cur_y + 118.0;
    let mut ax = info_x;
    if paired {
        let label = ui::t("Send file");
        let cta_w = ui::measure_button_width(ctx.r, &label, true);
        ctx.button(
            RectF::new(ax, bar_y, cta_w, 36.0),
            &label,
            Some(&icons::UPLOAD),
            ButtonStyle::Accent,
            Action::SendFile,
            false,
        );
        ax += cta_w + 10.0;
    } else {
        let label = ui::t("Pair device");
        let cta_w = ui::measure_button_width(ctx.r, &label, true);
        ctx.button(
            RectF::new(ax, bar_y, cta_w, 36.0),
            &label,
            Some(&icons::QR_CODE),
            ButtonStyle::Accent,
            Action::Nav(Page::Pairing),
            false,
        );
        ax += cta_w + 10.0;
    }

    let ringing = model
        .selected_peer_id()
        .as_deref()
        .is_some_and(|id| model.is_ringing(id));
    let mut dock: Vec<(&icons::Icon, String, ButtonStyle, Action, bool)> = vec![
        (
            &icons::FOLDER_PLUS,
            ui::t("Send folder"),
            ButtonStyle::Standard,
            Action::SendFolder,
            !paired,
        ),
        (
            &icons::FOLDER_OPEN,
            ui::t("Open received"),
            ButtonStyle::Standard,
            Action::OpenReceivedFolder,
            false,
        ),
    ];
    if !selected_is_desktop {
        dock.push((
            &icons::BELL,
            if ringing {
                ui::t("Stop ringing")
            } else {
                ui::t("Ring phone")
            },
            if ringing {
                ButtonStyle::AccentGhost
            } else {
                ButtonStyle::Standard
            },
            Action::RingPhone(model.selected_peer_id(), !ringing),
            !linked,
        ));
    }
    dock.extend([
        if paused {
            (
                &icons::PLAY,
                ui::t("Resume sync"),
                ButtonStyle::AccentGhost,
                Action::ToggleConnection,
                false,
            )
        } else if linked {
            (
                &icons::PAUSE,
                ui::t("Pause sync"),
                ButtonStyle::Standard,
                Action::ToggleConnection,
                false,
            )
        } else if paired {
            (
                &icons::REFRESH,
                ui::t("Reconnect"),
                ButtonStyle::Standard,
                Action::ReconnectPeer(model.selected_peer_id()),
                false,
            )
        } else {
            (
                &icons::PAUSE,
                ui::t("Pause sync"),
                ButtonStyle::Standard,
                Action::ToggleConnection,
                true,
            )
        },
        (
            &icons::QR_CODE,
            ui::t("Pairing"),
            ButtonStyle::Standard,
            Action::Nav(Page::Pairing),
            false,
        ),
    ]);
    for (ic, tip, style, act, disabled) in dock {
        if ax + 36.0 > x + w - 16.0 {
            break;
        }
        ctx.icon_button(
            RectF::new(ax, bar_y, 36.0, 36.0),
            ic,
            &tip,
            style,
            act,
            disabled,
        );
        ax += 44.0;
    }

    cur_y += hub_h + 18.0;

    // 2. Incoming call strip (only when ringing)
    if model.snap.phone_state.known && model.snap.phone_state.call_state == "ringing" {
        let ch = 60.0;
        ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, ch));
        ctx.r
            .fill_circle(x + 28.0, cur_y + ch * 0.5, 16.0, ctx.paint.green_bg);
        ctx.r.draw_icon(
            &icons::PHONE,
            x + 20.0,
            cur_y + ch * 0.5 - 8.0,
            16.0,
            ctx.paint.green,
        );
        let caller = if model.snap.phone_state.call_label.is_empty() {
            ui::t("Incoming call")
        } else {
            model.snap.phone_state.call_label.clone()
        };
        ctx.r.draw_text(
            &caller,
            x + 56.0,
            cur_y + 10.0,
            w - 160.0,
            20.0,
            13.5,
            600,
            ctx.paint.text,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        ctx.r.draw_text(
            &ui::t("Incoming call"),
            x + 56.0,
            cur_y + 30.0,
            w - 160.0,
            18.0,
            11.5,
            400,
            ctx.paint.green,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        ctx.icon_button(
            RectF::new(x + w - 88.0, cur_y + 14.0, 34.0, 32.0),
            &icons::PHONE,
            &ui::t("Answer"),
            ButtonStyle::Accent,
            Action::AnswerCall,
            false,
        );
        ctx.icon_button(
            RectF::new(x + w - 46.0, cur_y + 14.0, 34.0, 32.0),
            &icons::PHONE_OFF,
            &ui::t("Decline"),
            ButtonStyle::Danger,
            Action::RejectCall,
            false,
        );
        cur_y += ch + 16.0;
    }

    // 3. Clean 2-column Activity Panels (Notifications + Transfers)
    if w >= 660.0 {
        let gap = 16.0;
        let col_w = (w - gap) * 0.5;
        let h1 = draw_recent_notifications_panel(ctx, model, x, cur_y, col_w);
        let h2 = draw_recent_transfers_panel(ctx, model, x + col_w + gap, cur_y, col_w);
        cur_y += h1.max(h2) + 16.0;
    } else {
        cur_y += draw_recent_notifications_panel(ctx, model, x, cur_y, w) + 16.0;
        cur_y += draw_recent_transfers_panel(ctx, model, x, cur_y, w) + 16.0;
    }

    // 4. Compact Recent Clipboard panel (when items exist)
    if !model.snap.clipboard.is_empty() {
        cur_y += draw_recent_clipboard_panel(ctx, model, x, cur_y, w);
    }

    cur_y - start_y
}

fn draw_panel_header(ctx: &mut DrawCtx<'_>, x: f32, y: f32, w: f32, title: &str, target: Page) {
    ctx.r.draw_text(
        title,
        x + 16.0,
        y + 10.0,
        w - 64.0,
        24.0,
        13.0,
        600,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    ctx.icon_button(
        RectF::new(x + w - 38.0, y + 8.0, 28.0, 28.0),
        &icons::CHEVRON_RIGHT,
        &ui::t("View all"),
        ButtonStyle::Ghost,
        Action::Nav(target),
        false,
    );
}

fn draw_recent_notifications_panel(
    ctx: &mut DrawCtx<'_>,
    model: &Model,
    x: f32,
    y: f32,
    w: f32,
) -> f32 {
    let items: Vec<_> = model.snap.notifications.iter().take(4).collect();
    let row_h = 52.0;
    let panel_h = if items.is_empty() {
        136.0
    } else {
        44.0 + items.len() as f32 * row_h + 6.0
    };
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, y, w, panel_h));
    draw_panel_header(
        ctx,
        x,
        y,
        w,
        &ui::t("Recent notifications"),
        Page::Notifications,
    );

    if items.is_empty() {
        ctx.r.draw_text(
            &ui::t("No active notifications"),
            x + 16.0,
            y + 52.0,
            w - 32.0,
            64.0,
            12.5,
            400,
            ctx.paint.faint,
            TextAlign::Center,
            VAlign::Center,
            false,
        );
        return panel_h;
    }

    let mut ry = y + 44.0;
    for (idx, n) in items.iter().enumerate() {
        if idx > 0 {
            ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, ry, w - 32.0);
        }
        let row = RectF::new(x + 6.0, ry + 2.0, w - 12.0, row_h - 4.0);
        let (hovered, _) = ctx.push_hit(row, Action::Nav(Page::Notifications));
        if hovered {
            ctx.r
                .fill_rounded_rect(row.x, row.y, row.w, row.h, 6.0, ctx.paint.hover_wash);
        }

        let key = format!("notif:{}", n.package);
        let ix = x + 16.0;
        let iy = ry + (row_h - 32.0) * 0.5;
        if !ctx
            .r
            .draw_image_rounded(&key, ix, iy, 32.0, 32.0, 8.0, true, false)
        {
            ctx.r
                .fill_rounded_rect(ix, iy, 32.0, 32.0, 8.0, ctx.paint.card_secondary);
            ctx.r
                .draw_icon(&icons::BELL, ix + 8.0, iy + 8.0, 16.0, ctx.paint.subdued);
        }

        let tx = ix + 42.0;
        let tw = (w - 72.0).max(60.0);
        let title = if n.title.is_empty() { &n.app } else { &n.title };
        ctx.r.draw_text(
            title,
            tx,
            ry + 8.0,
            tw - 46.0,
            18.0,
            12.5,
            600,
            ctx.paint.text,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        let ts = if n.timestamp_ms > 0 {
            notification_time::format(n.timestamp_ms).time
        } else {
            String::new()
        };
        ctx.r.draw_text(
            &ts,
            x + w - 60.0,
            ry + 8.0,
            44.0,
            18.0,
            11.0,
            400,
            ctx.paint.faint,
            TextAlign::Right,
            VAlign::Center,
            false,
        );
        let sub = if n.body.is_empty() { &n.app } else { &n.body };
        ctx.r.draw_text(
            sub,
            tx,
            ry + 26.0,
            tw,
            17.0,
            11.5,
            400,
            ctx.paint.subdued,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        ry += row_h;
    }
    panel_h
}

fn draw_recent_transfers_panel(
    ctx: &mut DrawCtx<'_>,
    model: &Model,
    x: f32,
    y: f32,
    w: f32,
) -> f32 {
    let items: Vec<_> = model.snap.transfers.iter().take(4).collect();
    let row_h = 52.0;
    let panel_h = if items.is_empty() {
        136.0
    } else {
        44.0 + items.len() as f32 * row_h + 6.0
    };
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, y, w, panel_h));
    draw_panel_header(ctx, x, y, w, &ui::t("Recent transfers"), Page::Transfers);

    if items.is_empty() {
        ctx.r.draw_text(
            &ui::t("No recent transfers"),
            x + 16.0,
            y + 52.0,
            w - 32.0,
            64.0,
            12.5,
            400,
            ctx.paint.faint,
            TextAlign::Center,
            VAlign::Center,
            false,
        );
        return panel_h;
    }

    let mut ry = y + 44.0;
    for (idx, tr) in items.iter().enumerate() {
        if idx > 0 {
            ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, ry, w - 32.0);
        }
        let row = RectF::new(x + 6.0, ry + 2.0, w - 12.0, row_h - 4.0);
        let (hovered, _) = ctx.push_hit(row, Action::Nav(Page::Transfers));
        if hovered {
            ctx.r
                .fill_rounded_rect(row.x, row.y, row.w, row.h, 6.0, ctx.paint.hover_wash);
        }

        let is_recv = tr.direction == "recv" || tr.direction == "in";
        let ic = if is_recv {
            &icons::DOWNLOAD
        } else {
            &icons::UPLOAD
        };
        let ix = x + 16.0;
        let iy = ry + (row_h - 28.0) * 0.5;
        ctx.r
            .fill_rounded_rect(ix, iy, 28.0, 28.0, 7.0, ctx.paint.card_secondary);
        ctx.r.draw_icon(
            ic,
            ix + 6.5,
            iy + 6.5,
            15.0,
            if tr.terminal {
                ctx.paint.subdued
            } else {
                ctx.paint.accent
            },
        );

        let tx = ix + 38.0;
        let tw = (w - 68.0).max(60.0);
        ctx.r.draw_text(
            &tr.name,
            tx,
            ry + 8.0,
            tw,
            18.0,
            12.5,
            600,
            ctx.paint.text,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        if !tr.terminal && tr.total > 0 {
            let ratio = tr.bytes as f32 / tr.total as f32;
            ui::draw_progress_bar(ctx.r, &ctx.paint, tx, ry + 32.0, tw, 4.0, ratio);
        } else {
            let meta = format!(
                "{} · {}",
                format_bytes(tr.total.max(tr.bytes)),
                ui::t(&tr.state)
            );
            ctx.r.draw_text(
                &meta,
                tx,
                ry + 26.0,
                tw,
                17.0,
                11.5,
                400,
                ctx.paint.subdued,
                TextAlign::Left,
                VAlign::Center,
                false,
            );
        }
        ry += row_h;
    }
    panel_h
}

fn draw_recent_clipboard_panel(
    ctx: &mut DrawCtx<'_>,
    model: &Model,
    x: f32,
    y: f32,
    w: f32,
) -> f32 {
    let items: Vec<_> = model.snap.clipboard.iter().take(3).collect();
    let row_h = 46.0;
    let panel_h = 44.0 + items.len() as f32 * row_h + 6.0;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, y, w, panel_h));
    draw_panel_header(ctx, x, y, w, &ui::t("Recent clipboard"), Page::Clipboard);

    let mut ry = y + 44.0;
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, ry, w - 32.0);
        }
        let preview = if item.preview.is_empty() {
            &item.text
        } else {
            &item.preview
        };
        ctx.r.draw_text(
            preview,
            x + 16.0,
            ry + 6.0,
            (w - 72.0).max(60.0),
            19.0,
            12.5,
            500,
            ctx.paint.text,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        let ts = if item.timestamp_ms > 0 {
            notification_time::format(item.timestamp_ms).time
        } else {
            String::new()
        };
        let meta = if ts.is_empty() {
            item.peer_name.clone()
        } else if item.peer_name.is_empty() {
            ts
        } else {
            format!("{} · {ts}", item.peer_name)
        };
        ctx.r.draw_text(
            &meta,
            x + 16.0,
            ry + 24.0,
            (w - 72.0).max(60.0),
            16.0,
            11.0,
            400,
            ctx.paint.faint,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        if !item.text.is_empty() {
            ctx.icon_button(
                RectF::new(x + w - 42.0, ry + 8.0, 30.0, 30.0),
                &icons::COPY,
                &ui::t("Copy"),
                ButtonStyle::Ghost,
                Action::CopyText(item.text.clone()),
                false,
            );
        }
        ry += row_h;
    }
    panel_h
}
