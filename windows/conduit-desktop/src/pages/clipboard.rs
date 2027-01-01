//! Clipboard history page: zero-pill metadata, grouped surface, pure icon-only Copy & Remove actions.

#![cfg(windows)]

use crate::d2d::{TextAlign, VAlign};
use crate::icons;
use crate::model::{Action, ConfirmKind, FieldId, Model};
use crate::notification_time;
use crate::pages::DrawCtx;
use crate::surfaces::{self, ClipboardFilter};
use crate::ui::{self, ButtonStyle, RectF};

fn format_size(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn draw(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let start_y = y;
    let mut cur_y = y;

    // Toolbar: Segmented filter + Search + pure icon-only Clear
    let filter_items: Vec<(String, bool, Action)> = ClipboardFilter::ALL
        .iter()
        .map(|f| {
            (
                ui::t(f.label()),
                model.clipboard_filter == *f,
                Action::SetClipboardFilter(*f),
            )
        })
        .collect();
    let refs: Vec<(&str, bool, Action)> = filter_items
        .iter()
        .map(|(l, a, act)| (l.as_str(), *a, act.clone()))
        .collect();
    let seg_w = ctx.segmented(x, cur_y, 32.0, &refs);

    let clear_reserve = if model.snap.clipboard.is_empty() {
        0.0
    } else {
        40.0
    };
    let search_x = x + seg_w + 10.0;
    let search_w = (w - seg_w - 10.0 - clear_reserve).max(120.0);
    ctx.text_box(
        RectF::new(search_x, cur_y, search_w, 32.0),
        FieldId::ClipboardSearch,
        &model.clipboard_search,
        &ui::t("Search clipboard history..."),
    );
    if !model.snap.clipboard.is_empty() {
        ctx.icon_button(
            RectF::new(x + w - 32.0, cur_y, 32.0, 32.0),
            &icons::TRASH,
            &ui::t("Clear all"),
            ButtonStyle::DangerGhost,
            Action::RequestConfirm(ConfirmKind::ClearClipboard),
            false,
        );
    }
    cur_y += 44.0;

    let items = surfaces::clipboard_entries(
        &model.snap,
        model.clipboard_filter,
        &model.clipboard_search.value,
    );
    if items.is_empty() {
        ui::draw_empty_state(
            ctx.r,
            &ctx.paint,
            RectF::new(x, cur_y, w, 160.0),
            &icons::CLIPBOARD,
            &ui::t("Clipboard history is empty"),
            &ui::t("Copied text and images synced between devices will appear here."),
        );
        return (cur_y - start_y) + 172.0;
    }

    let row_h = 62.0;
    let total_h = items.len() as f32 * row_h;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, total_h));

    for (idx, item) in items.iter().enumerate() {
        let ry = cur_y + idx as f32 * row_h;
        if idx > 0 {
            ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, ry, w - 32.0);
        }
        let is_img = item.kind == "image";
        let ix = x + 16.0;
        let thumb_key = is_img.then(|| format!("clip_thumb:{}", item.id));
        let drew_thumb = thumb_key.as_deref().is_some_and(|key| {
            let thumb_w = 50.0;
            let thumb_h = 38.0;
            let thumb_y = ry + (row_h - thumb_h) * 0.5;
            if ctx
                .r
                .draw_image_rounded(key, ix, thumb_y, thumb_w, thumb_h, 6.0, true, false)
            {
                ctx.r
                    .stroke_rounded_rect(ix, thumb_y, thumb_w, thumb_h, 6.0, 1.0, ctx.paint.line);
                true
            } else {
                false
            }
        });
        if !drew_thumb {
            let iy = ry + (row_h - 30.0) * 0.5;
            ctx.r
                .fill_rounded_rect(ix, iy, 30.0, 30.0, 7.0, ctx.paint.card_secondary);
            ctx.r.draw_icon(
                if is_img {
                    &icons::IMAGE
                } else {
                    &icons::CLIPBOARD
                },
                ix + 7.5,
                iy + 7.5,
                15.0,
                if is_img {
                    ctx.paint.accent
                } else {
                    ctx.paint.subdued
                },
            );
        }

        let left_offset = if drew_thumb { 62.0 } else { 42.0 };
        let tx = ix + left_offset;
        let right_reserve = if !item.text.is_empty() { 82.0 } else { 48.0 };
        let tw = (w - 16.0 - left_offset - right_reserve).max(80.0);
        let preview = if item.preview.is_empty() {
            &item.text
        } else {
            &item.preview
        };
        ctx.r.draw_text(
            preview,
            tx,
            ry + 11.0,
            tw,
            20.0,
            13.0,
            500,
            ctx.paint.text,
            TextAlign::Left,
            VAlign::Center,
            false,
        );

        let mut parts: Vec<String> = Vec::new();
        if is_img {
            parts.push(ui::t("Image"));
        }
        if !item.peer_name.is_empty() {
            parts.push(item.peer_name.clone());
        }
        if item.bytes > 0 {
            parts.push(format_size(item.bytes));
        }
        if item.timestamp_ms > 0 {
            parts.push(notification_time::format(item.timestamp_ms).time);
        }
        ctx.r.draw_text(
            &parts.join(" · "),
            tx,
            ry + 33.0,
            tw,
            17.0,
            11.5,
            400,
            ctx.paint.faint,
            TextAlign::Left,
            VAlign::Center,
            false,
        );

        // Pure icon-only Copy + Remove
        let by = ry + (row_h - 30.0) * 0.5;
        if !item.text.is_empty() {
            ctx.icon_button(
                RectF::new(x + w - 76.0, by, 30.0, 30.0),
                &icons::COPY,
                &ui::t("Copy"),
                ButtonStyle::Ghost,
                Action::CopyText(item.text.clone()),
                false,
            );
        }
        ctx.icon_button(
            RectF::new(x + w - 42.0, by, 30.0, 30.0),
            &icons::TRASH,
            &ui::t("Remove"),
            ButtonStyle::DangerGhost,
            Action::RemoveClipboardItem(item.id.clone()),
            false,
        );
    }

    (cur_y - start_y) + total_h + 12.0
}
