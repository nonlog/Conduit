//! Links page: sleek inline URL composer with pure icon-only Send, Copy, Open, and Clear actions.

#![cfg(windows)]

use crate::d2d::{TextAlign, VAlign};
use crate::icons;
use crate::model::{Action, ConfirmKind, FieldId, Model};
use crate::notification_time;
use crate::pages::DrawCtx;
use crate::ui::{self, ButtonStyle, RectF};

pub fn draw(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let start_y = y;
    let mut cur_y = y;

    // Compact inline URL composer bar
    let clear_reserve = if model.snap.links.is_empty() {
        0.0
    } else {
        40.0
    };
    let send_w = 34.0;
    let input_w = (w - send_w - 8.0 - clear_reserve).max(140.0);
    ctx.text_box(
        RectF::new(x, cur_y, input_w, 34.0),
        FieldId::ShareLink,
        &model.share_link,
        &ui::t("Paste a URL to send to phone..."),
    );
    ctx.icon_button(
        RectF::new(x + input_w + 8.0, cur_y, send_w, 34.0),
        &icons::SEND,
        &ui::t("Send link"),
        ButtonStyle::Accent,
        Action::SubmitShareLink,
        model.share_link.value.trim().is_empty(),
    );
    if !model.snap.links.is_empty() {
        ctx.icon_button(
            RectF::new(x + w - 34.0, cur_y, 34.0, 34.0),
            &icons::TRASH,
            &ui::t("Clear"),
            ButtonStyle::DangerGhost,
            Action::RequestConfirm(ConfirmKind::ClearLinks),
            false,
        );
    }
    cur_y += 48.0;

    if model.snap.links.is_empty() {
        ui::draw_empty_state(
            ctx.r,
            &ctx.paint,
            RectF::new(x, cur_y, w, 160.0),
            &icons::LINK,
            &ui::t("No shared links"),
            &ui::t("Links shared between your PC and phone will appear here."),
        );
        return (cur_y - start_y) + 172.0;
    }

    let row_h = 58.0;
    let total_h = model.snap.links.len() as f32 * row_h;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, total_h));

    for (idx, item) in model.snap.links.iter().enumerate() {
        let ry = cur_y + idx as f32 * row_h;
        if idx > 0 {
            ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, ry, w - 32.0);
        }
        let ix = x + 16.0;
        let iy = ry + (row_h - 30.0) * 0.5;
        ctx.r
            .fill_rounded_rect(ix, iy, 30.0, 30.0, 7.0, ctx.paint.card_secondary);
        ctx.r
            .draw_icon(&icons::LINK, ix + 7.5, iy + 7.5, 15.0, ctx.paint.accent);

        let tx = ix + 42.0;
        let tw = (w - 58.0 - 84.0).max(80.0);
        let title = if item.title.is_empty() {
            &item.url
        } else {
            &item.title
        };
        ctx.r.draw_text(
            title,
            tx,
            ry + 9.0,
            tw,
            20.0,
            13.0,
            600,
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
        let mut parts = vec![item.url.clone()];
        if !item.source.is_empty() {
            parts.push(item.source.clone());
        }
        if !ts.is_empty() {
            parts.push(ts);
        }
        ctx.r.draw_text(
            &parts.join(" · "),
            tx,
            ry + 31.0,
            tw,
            17.0,
            11.5,
            400,
            ctx.paint.faint,
            TextAlign::Left,
            VAlign::Center,
            false,
        );

        // Pure icon-only Copy + Open in browser
        let by = ry + (row_h - 30.0) * 0.5;
        ctx.icon_button(
            RectF::new(x + w - 76.0, by, 30.0, 30.0),
            &icons::COPY,
            &ui::t("Copy"),
            ButtonStyle::Ghost,
            Action::CopyText(item.url.clone()),
            false,
        );
        ctx.icon_button(
            RectF::new(x + w - 42.0, by, 30.0, 30.0),
            &icons::EXTERNAL_LINK,
            &ui::t("Open"),
            ButtonStyle::Ghost,
            Action::OpenExternal(item.url.clone()),
            false,
        );
    }

    (cur_y - start_y) + total_h + 12.0
}
