//! Transfers page: Focal Send File CTA + icon-only secondary & row actions, grouped surfaces, zero pill clutter.

#![cfg(windows)]

use crate::d2d::{TextAlign, VAlign};
use crate::icons;
use crate::model::{Action, ConfirmKind, FieldId, Model, TransferFilter};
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

    // Row 1: Single focal CTA + pure icon-only toolbar actions
    let send_label = ui::t("Send file");
    let cta_w = ui::measure_button_width(ctx.r, &send_label, true);
    ctx.button(
        RectF::new(x, cur_y, cta_w, 32.0),
        &send_label,
        Some(&icons::UPLOAD),
        ButtonStyle::Accent,
        Action::SendFile,
        false,
    );
    ctx.icon_button(
        RectF::new(x + cta_w + 8.0, cur_y, 32.0, 32.0),
        &icons::FOLDER_PLUS,
        &ui::t("Send folder"),
        ButtonStyle::Standard,
        Action::SendFolder,
        false,
    );
    ctx.icon_button(
        RectF::new(x + cta_w + 46.0, cur_y, 32.0, 32.0),
        &icons::FOLDER_OPEN,
        &ui::t("Open received"),
        ButtonStyle::Standard,
        Action::OpenReceivedFolder,
        false,
    );

    let clear_reserve = if model.snap.transfers.is_empty() {
        0.0
    } else {
        40.0
    };
    let search_offset = cta_w + 88.0;
    let search_x = x + search_offset;
    let search_w = (w - search_offset - clear_reserve).max(120.0);
    if w >= 420.0 {
        ctx.text_box(
            RectF::new(search_x, cur_y, search_w, 32.0),
            FieldId::TransferSearch,
            &model.transfer_search,
            &ui::t("Filter transfers..."),
        );
    }
    if !model.snap.transfers.is_empty() {
        ctx.icon_button(
            RectF::new(x + w - 32.0, cur_y, 32.0, 32.0),
            &icons::TRASH,
            &ui::t("Clear"),
            ButtonStyle::DangerGhost,
            Action::RequestConfirm(ConfirmKind::ClearTransfers),
            false,
        );
    }
    cur_y += 42.0;

    // Row 2: Clean segmented filter bar
    let filter_labels: Vec<String> = TransferFilter::ALL
        .iter()
        .map(|f| ui::t(f.label()))
        .collect();
    let seg_items: Vec<(&str, bool, Action)> = TransferFilter::ALL
        .iter()
        .zip(filter_labels.iter())
        .map(|(f, lbl)| {
            (
                lbl.as_str(),
                model.transfer_filter == *f,
                Action::SetTransferFilter(*f),
            )
        })
        .collect();
    ctx.segmented(x, cur_y, 30.0, &seg_items);
    cur_y += 42.0;

    // Main transfer list inside unified grouped surface
    let items = model.filtered_transfers();
    if items.is_empty() {
        ui::draw_empty_state(
            ctx.r,
            &ctx.paint,
            RectF::new(x, cur_y, w, 156.0),
            &icons::TRANSFER,
            &ui::t("No transfers yet"),
            &ui::t("Drop files anywhere in this window or use Send file above."),
        );
        cur_y += 172.0;
    } else {
        let row_h = 62.0;
        let total_h = items.len() as f32 * row_h;
        ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, total_h));
        for (idx, tr) in items.iter().enumerate() {
            let ry = cur_y + idx as f32 * row_h;
            if idx > 0 {
                ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, ry, w - 32.0);
            }
            let is_recv = tr.direction == "recv" || tr.direction == "in";
            let is_paused = tr.state == "paused";
            let is_failed = tr.state == "failed" || tr.state == "canceled";
            let ix = x + 16.0;
            let iy = ry + (row_h - 32.0) * 0.5;
            ctx.r
                .fill_rounded_rect(ix, iy, 32.0, 32.0, 8.0, ctx.paint.card_secondary);
            let ic_col = if is_failed {
                ctx.paint.danger
            } else if !tr.terminal {
                ctx.paint.accent
            } else {
                ctx.paint.subdued
            };
            ctx.r.draw_icon(
                if is_recv {
                    &icons::DOWNLOAD
                } else {
                    &icons::UPLOAD
                },
                ix + 8.0,
                iy + 8.0,
                16.0,
                ic_col,
            );

            let tx = ix + 44.0;
            let actions_w = 78.0;
            let tw = (w - (tx - x) - actions_w - 16.0).max(80.0);
            ctx.r.draw_text(
                &tr.name,
                tx,
                ry + 11.0,
                tw,
                20.0,
                13.0,
                600,
                ctx.paint.text,
                TextAlign::Left,
                VAlign::Center,
                false,
            );

            if !tr.terminal {
                let ratio = if tr.total > 0 {
                    tr.bytes as f32 / tr.total as f32
                } else {
                    0.0
                };
                let meta = if tr.total > 0 {
                    format!(
                        "{} / {} · {}%",
                        format_bytes(tr.bytes),
                        format_bytes(tr.total),
                        (ratio * 100.0).round() as u32
                    )
                } else {
                    ui::t(&tr.state)
                };
                ctx.r.draw_text(
                    &meta,
                    tx,
                    ry + 31.0,
                    tw,
                    16.0,
                    11.5,
                    400,
                    ctx.paint.subdued,
                    TextAlign::Left,
                    VAlign::Center,
                    false,
                );
                ui::draw_progress_bar(ctx.r, &ctx.paint, tx, ry + 50.0, tw, 3.5, ratio);

                // Pure icon-only Pause/Resume + Cancel
                let by = ry + (row_h - 30.0) * 0.5;
                ctx.icon_button(
                    RectF::new(x + w - 76.0, by, 30.0, 30.0),
                    if is_paused {
                        &icons::PLAY
                    } else {
                        &icons::PAUSE
                    },
                    &ui::t(if is_paused { "Resume" } else { "Pause" }),
                    ButtonStyle::Ghost,
                    if is_paused {
                        Action::ResumeTransfer(tr.id.clone())
                    } else {
                        Action::PauseTransfer(tr.id.clone())
                    },
                    false,
                );
                ctx.icon_button(
                    RectF::new(x + w - 42.0, by, 30.0, 30.0),
                    &icons::CLOSE,
                    &ui::t("Cancel"),
                    ButtonStyle::DangerGhost,
                    Action::CancelTransfer(tr.id.clone()),
                    false,
                );
            } else {
                let mut parts = vec![format_bytes(tr.total.max(tr.bytes)), ui::t(&tr.state)];
                if !tr.detail.is_empty() {
                    parts.push(tr.detail.clone());
                }
                ctx.r.draw_text(
                    &parts.join(" · "),
                    tx,
                    ry + 33.0,
                    tw,
                    18.0,
                    11.5,
                    400,
                    if is_failed {
                        ctx.paint.danger
                    } else {
                        ctx.paint.subdued
                    },
                    TextAlign::Left,
                    VAlign::Center,
                    false,
                );
                if is_recv && tr.state == "done" && !tr.detail.is_empty() {
                    let by = ry + (row_h - 30.0) * 0.5;
                    ctx.icon_button(
                        RectF::new(x + w - 76.0, by, 30.0, 30.0),
                        &icons::EXTERNAL_LINK,
                        &ui::t("Open"),
                        ButtonStyle::Ghost,
                        Action::OpenReceivedFile(tr.detail.clone()),
                        false,
                    );
                    ctx.icon_button(
                        RectF::new(x + w - 42.0, by, 30.0, 30.0),
                        &icons::FOLDER_OPEN,
                        &ui::t("Reveal"),
                        ButtonStyle::Ghost,
                        Action::RevealReceivedFile(tr.detail.clone()),
                        false,
                    );
                }
            }
        }
        cur_y += total_h + 18.0;
    }

    // Offline queue (only when items exist)
    if !model.snap.offline_queue.is_empty() {
        ui::draw_section_label(
            ctx.r,
            &ctx.paint,
            x,
            cur_y,
            w - 40.0,
            &ui::t("Offline queue"),
        );
        ctx.icon_button(
            RectF::new(x + w - 28.0, cur_y - 5.0, 28.0, 28.0),
            &icons::TRASH,
            &ui::t("Clear queue"),
            ButtonStyle::DangerGhost,
            Action::ClearOfflineQueue,
            false,
        );
        cur_y += 26.0;
        let row_h = 48.0;
        let qh = model.snap.offline_queue.len() as f32 * row_h;
        ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, qh));
        for (idx, item) in model.snap.offline_queue.iter().enumerate() {
            let ry = cur_y + idx as f32 * row_h;
            if idx > 0 {
                ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, ry, w - 32.0);
            }
            ctx.r.draw_text(
                &item.label,
                x + 16.0,
                ry + 6.0,
                w - 72.0,
                19.0,
                13.0,
                500,
                ctx.paint.text,
                TextAlign::Left,
                VAlign::Center,
                false,
            );
            ctx.r.draw_text(
                &item.kind,
                x + 16.0,
                ry + 25.0,
                w - 72.0,
                16.0,
                11.5,
                400,
                ctx.paint.subdued,
                TextAlign::Left,
                VAlign::Center,
                false,
            );
            ctx.icon_button(
                RectF::new(x + w - 42.0, ry + 9.0, 30.0, 30.0),
                &icons::TRASH,
                &ui::t("Remove"),
                ButtonStyle::DangerGhost,
                Action::RemoveOfflineItem(item.id.clone()),
                false,
            );
        }
        cur_y += qh + 18.0;
    }

    // LocalSend nearby LAN devices (only when discovered)
    if !model.snap.localsend_peers.is_empty() {
        ui::draw_section_label(ctx.r, &ctx.paint, x, cur_y, w, &ui::t("Nearby LocalSend"));
        cur_y += 24.0;
        let row_h = 54.0;
        let lh = model.snap.localsend_peers.len() as f32 * row_h;
        ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, lh));
        for (idx, peer) in model.snap.localsend_peers.iter().enumerate() {
            let ry = cur_y + idx as f32 * row_h;
            if idx > 0 {
                ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, ry, w - 32.0);
            }
            ctx.r
                .draw_icon(&icons::WIFI, x + 16.0, ry + 19.0, 16.0, ctx.paint.accent);
            ctx.r.draw_text(
                &peer.alias,
                x + 42.0,
                ry + 8.0,
                w - 104.0,
                19.0,
                13.0,
                600,
                ctx.paint.text,
                TextAlign::Left,
                VAlign::Center,
                false,
            );
            let sub = format!("{} · {}:{}", peer.device_model, peer.ip, peer.port);
            ctx.r.draw_text(
                &sub,
                x + 42.0,
                ry + 28.0,
                w - 104.0,
                17.0,
                11.5,
                400,
                ctx.paint.subdued,
                TextAlign::Left,
                VAlign::Center,
                false,
            );
            ctx.icon_button(
                RectF::new(x + w - 44.0, ry + 11.0, 32.0, 32.0),
                &icons::SEND,
                &ui::t("Send file"),
                ButtonStyle::AccentGhost,
                Action::SendLocalSendFile(format!("{}:{}", peer.ip, peer.port)),
                false,
            );
        }
        cur_y += lh + 16.0;
    }

    cur_y - start_y
}
