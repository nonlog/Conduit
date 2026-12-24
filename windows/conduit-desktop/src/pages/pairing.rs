//! Pairing page: crisp QR hero, grouped paired devices with pure icon-only actions, and USB ADB.

#![cfg(windows)]

use crate::d2d::{TextAlign, VAlign};
use crate::icons;
use crate::model::{Action, ConfirmKind, FieldId, Model};
use crate::pages::DrawCtx;
use crate::theme::Rgba;
use crate::ui::{self, ButtonStyle, RectF};

fn draw_peer_group(
    ctx: &mut DrawCtx<'_>,
    model: &Model,
    x: f32,
    cur_y: &mut f32,
    w: f32,
    heading: &str,
    peers: &[&crate::bridge::PeerDevice],
) {
    ui::draw_section_label(ctx.r, &ctx.paint, x, *cur_y, w, heading);
    *cur_y += 24.0;
    let row_h = 60.0;
    let ph = peers.len() as f32 * row_h;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, *cur_y, w, ph));
    for (idx, peer) in peers.iter().enumerate() {
        let ry = *cur_y + idx as f32 * row_h;
        if idx > 0 {
            ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, ry, w - 32.0);
        }
        let ix = x + 16.0;
        let iy = ry + (row_h - 32.0) * 0.5;
        ctx.r
            .fill_rounded_rect(ix, iy, 32.0, 32.0, 8.0, ctx.paint.card_secondary);
        let connected = peer.state == "connected";
        let desktop = peer.is_desktop();
        ctx.r.draw_icon(
            if desktop {
                &icons::MONITOR
            } else {
                &icons::SMARTPHONE
            },
            ix + 8.0,
            iy + 8.0,
            16.0,
            if connected {
                ctx.paint.accent
            } else {
                ctx.paint.subdued
            },
        );

        let renaming = model.renaming_peer.as_deref() == Some(peer.id.as_str());
        let tx = ix + 44.0;
        if renaming {
            let iw = (w - 60.0 - 88.0).max(100.0);
            ctx.text_box(
                RectF::new(tx, ry + 14.0, iw, 32.0),
                FieldId::RenamePeer,
                &model.rename_input,
                &ui::t("Device name"),
            );
            ctx.icon_button(
                RectF::new(x + w - 76.0, ry + 15.0, 30.0, 30.0),
                &icons::CHECK,
                &ui::t("Save"),
                ButtonStyle::Accent,
                Action::CommitRenamePeer,
                false,
            );
            ctx.icon_button(
                RectF::new(x + w - 42.0, ry + 15.0, 30.0, 30.0),
                &icons::CLOSE,
                &ui::t("Cancel"),
                ButtonStyle::Ghost,
                Action::CancelRenamePeer,
                false,
            );
        } else {
            let actions_w = if desktop { 84.0 } else { 118.0 };
            let tw = (w - 60.0 - actions_w).max(80.0);
            ctx.r.draw_text(
                &peer.name,
                tx,
                ry + 10.0,
                tw,
                20.0,
                13.5,
                600,
                ctx.paint.text,
                TextAlign::Left,
                VAlign::Center,
                false,
            );
            let dot_col = if connected {
                ctx.paint.green
            } else if peer.state == "paused" {
                ctx.paint.amber
            } else {
                ctx.paint.faint
            };
            ui::draw_status_dot(ctx.r, tx + 4.0, ry + 41.0, dot_col);
            let kind_label = ui::t(if desktop { "Computer" } else { "Phone" });
            let mut parts = vec![kind_label, ui::t(&peer.state)];
            if connected && !peer.route.is_empty() {
                parts.push(ui::route_label(&peer.route));
            }
            ctx.r.draw_text(
                &parts.join(" · "),
                tx + 14.0,
                ry + 32.0,
                tw - 14.0,
                18.0,
                11.5,
                400,
                ctx.paint.subdued,
                TextAlign::Left,
                VAlign::Center,
                false,
            );

            // Pure icon-only actions (Ring phone is shown for phones only)
            let by = ry + (row_h - 30.0) * 0.5;
            if !desktop {
                let ringing = model.is_ringing(&peer.id);
                ctx.icon_button(
                    RectF::new(x + w - 110.0, by, 30.0, 30.0),
                    &icons::BELL,
                    &ui::t(if ringing {
                        "Stop ringing"
                    } else {
                        "Ring phone"
                    }),
                    if ringing {
                        ButtonStyle::AccentGhost
                    } else {
                        ButtonStyle::Ghost
                    },
                    Action::RingPhone(Some(peer.id.clone()), !ringing),
                    !connected,
                );
            }
            ctx.icon_button(
                RectF::new(x + w - 76.0, by, 30.0, 30.0),
                &icons::PENCIL,
                &ui::t("Rename"),
                ButtonStyle::Ghost,
                Action::StartRenamePeer(peer.id.clone(), peer.name.clone()),
                false,
            );
            ctx.icon_button(
                RectF::new(x + w - 42.0, by, 30.0, 30.0),
                &icons::UNLINK,
                &ui::t("Unpair"),
                ButtonStyle::DangerGhost,
                Action::RequestConfirm(ConfirmKind::UnpairPeer(peer.id.clone(), peer.name.clone())),
                false,
            );
        }
    }
    *cur_y += ph + 20.0;
}

pub fn draw(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let start_y = y;
    let mut cur_y = y;

    // 1. Hero QR Pairing Card
    let active = model.snap.pairing.active;
    let qr_card_h = 196.0;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, qr_card_h));

    let qr_size = 156.0;
    let qr_x = x + 20.0;
    let qr_y = cur_y + (qr_card_h - qr_size) * 0.5;
    if active && !model.snap.pairing.code.is_empty() {
        ctx.r
            .fill_rounded_rect(qr_x, qr_y, qr_size, qr_size, 10.0, Rgba::WHITE);
        ctx.r
            .stroke_rounded_rect(qr_x, qr_y, qr_size, qr_size, 10.0, 1.0, ctx.paint.line);
        let pad = 8.0;
        if !ctx.r.draw_image_rounded(
            "pairing_qr",
            qr_x + pad,
            qr_y + pad,
            qr_size - pad * 2.0,
            qr_size - pad * 2.0,
            4.0,
            false,
            true,
        ) {
            ctx.r.draw_icon(
                &icons::QR_CODE,
                qr_x + (qr_size - 40.0) * 0.5,
                qr_y + (qr_size - 40.0) * 0.5,
                40.0,
                Rgba::from_rgb(0x1f2937),
            );
        }
    } else {
        ctx.r
            .fill_rounded_rect(qr_x, qr_y, qr_size, qr_size, 10.0, ctx.paint.card_secondary);
        ctx.r
            .stroke_rounded_rect(qr_x, qr_y, qr_size, qr_size, 10.0, 1.0, ctx.paint.line);
        ctx.r.draw_icon(
            &icons::QR_CODE,
            qr_x + (qr_size - 38.0) * 0.5,
            qr_y + (qr_size - 38.0) * 0.5,
            38.0,
            ctx.paint.faint,
        );
    }

    let ix = qr_x + qr_size + 24.0;
    let iw = (w - (ix - x) - 22.0).max(140.0);
    ctx.r.draw_text(
        &ui::t("Pair a new phone"),
        ix,
        cur_y + 22.0,
        iw,
        24.0,
        16.5,
        600,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    let hint = if active {
        ui::t("Scan this QR code in the Conduit Android app to link securely.")
    } else {
        ui::t("Start a short-lived pairing session to generate a QR code and pairing code.")
    };
    ctx.r.draw_text(
        &hint,
        ix,
        cur_y + 50.0,
        iw,
        38.0,
        12.5,
        400,
        ctx.paint.subdued,
        TextAlign::Left,
        VAlign::Top,
        true,
    );

    if active && !model.snap.pairing.code.is_empty() {
        let code_y = cur_y + 96.0;
        ctx.r.draw_text(
            &model.snap.pairing.code,
            ix,
            code_y,
            (iw - 44.0).max(80.0),
            28.0,
            19.0,
            600,
            ctx.paint.accent,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        let (cw, _) = ctx
            .r
            .measure_text(&model.snap.pairing.code, iw - 44.0, 19.0, 600, false);
        ctx.icon_button(
            RectF::new(ix + cw.min(iw - 44.0) + 10.0, code_y - 1.0, 30.0, 30.0),
            &icons::COPY,
            &ui::t("Copy code"),
            ButtonStyle::Ghost,
            Action::CopyText(model.snap.pairing.code.clone()),
            false,
        );
    }

    let btn_y = cur_y + qr_card_h - 54.0;
    let bw = if active {
        let label = ui::t("Stop pairing");
        let bw = ui::measure_button_width(ctx.r, &label, true);
        ctx.button(
            RectF::new(ix, btn_y, bw, 34.0),
            &label,
            Some(&icons::CLOSE),
            ButtonStyle::Standard,
            Action::StopPairing,
            false,
        );
        bw
    } else {
        let label = ui::t("Start pairing");
        let bw = ui::measure_button_width(ctx.r, &label, true);
        ctx.button(
            RectF::new(ix, btn_y, bw, 34.0),
            &label,
            Some(&icons::QR_CODE),
            ButtonStyle::Accent,
            Action::StartPairing,
            false,
        );
        bw
    };
    ctx.icon_button(
        RectF::new(ix + bw + 8.0, btn_y, 34.0, 34.0),
        &icons::REFRESH,
        &ui::t("Reset this PC's identity"),
        ButtonStyle::Standard,
        Action::RequestConfirm(ConfirmKind::RekeyIdentity),
        false,
    );
    cur_y += qr_card_h + 20.0;

    // 2. Paired devices (grouped into Phones and Computers, zero pills, pure icon-only actions)
    if model.snap.peers.is_empty() {
        ui::draw_section_label(ctx.r, &ctx.paint, x, cur_y, w, &ui::t("Paired devices"));
        cur_y += 24.0;
        ui::draw_empty_state(
            ctx.r,
            &ctx.paint,
            RectF::new(x, cur_y, w, 128.0),
            &icons::SMARTPHONE,
            &ui::t("No paired devices"),
            &ui::t("Start pairing above to connect your Android phone."),
        );
        cur_y += 144.0;
    } else {
        let phones: Vec<&crate::bridge::PeerDevice> = model
            .snap
            .peers
            .iter()
            .filter(|peer| !peer.is_desktop())
            .collect();
        let computers: Vec<&crate::bridge::PeerDevice> = model
            .snap
            .peers
            .iter()
            .filter(|peer| peer.is_desktop())
            .collect();
        if !phones.is_empty() {
            draw_peer_group(ctx, model, x, &mut cur_y, w, &ui::t("Phones"), &phones);
        }
        if !computers.is_empty() {
            draw_peer_group(
                ctx,
                model,
                x,
                &mut cur_y,
                w,
                &ui::t("Computers"),
                &computers,
            );
        }
    }

    // 3. USB ADB Fast Link
    ui::draw_section_label(
        ctx.r,
        &ctx.paint,
        x,
        cur_y,
        w - 72.0,
        &ui::t("USB fast link"),
    );
    ctx.icon_button(
        RectF::new(x + w - 64.0, cur_y - 5.0, 28.0, 28.0),
        &icons::REFRESH,
        &ui::t("Refresh USB"),
        ButtonStyle::Ghost,
        Action::UsbRefresh,
        false,
    );
    ctx.icon_button(
        RectF::new(x + w - 32.0, cur_y - 5.0, 28.0, 28.0),
        &icons::TRASH,
        &ui::t("Clear USB"),
        ButtonStyle::DangerGhost,
        Action::UsbClear,
        !model.snap.usb_adb.reverse_active,
    );
    cur_y += 26.0;

    let usb = &model.snap.usb_adb;
    let uh = 64.0;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, uh));
    let uix = x + 16.0;
    let uiy = cur_y + (uh - 32.0) * 0.5;
    ctx.r
        .fill_rounded_rect(uix, uiy, 32.0, 32.0, 8.0, ctx.paint.card_secondary);
    ctx.r.draw_icon(
        &icons::USB,
        uix + 8.0,
        uiy + 8.0,
        16.0,
        if usb.reverse_active {
            ctx.paint.green
        } else {
            ctx.paint.subdued
        },
    );
    let usb_title = if !usb.active_model.is_empty() {
        usb.active_model.clone()
    } else if usb.adb_found {
        ui::t("ADB ready")
    } else {
        ui::t("ADB not found")
    };
    let usb_sub = if !usb.summary.is_empty() {
        usb.summary.clone()
    } else if usb.reverse_active {
        format!("USB tunnel active · :{}", usb.port)
    } else {
        ui::t("Plug in your phone over USB with debugging enabled for low-latency transfers.")
    };
    ctx.r.draw_text(
        &usb_title,
        uix + 44.0,
        cur_y + 11.0,
        (w - 170.0).max(80.0),
        20.0,
        13.0,
        600,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    ctx.r.draw_text(
        &usb_sub,
        uix + 44.0,
        cur_y + 33.0,
        (w - 170.0).max(80.0),
        18.0,
        11.5,
        400,
        ctx.paint.subdued,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    ctx.icon_button(
        RectF::new(x + w - 46.0, cur_y + 16.0, 32.0, 32.0),
        &icons::LINK,
        &ui::t("Setup USB link"),
        if usb.reverse_active {
            ButtonStyle::AccentGhost
        } else {
            ButtonStyle::Standard
        },
        Action::UsbSetup,
        !usb.adb_found || usb.device_count == 0,
    );
    cur_y += uh + 12.0;

    cur_y - start_y
}
