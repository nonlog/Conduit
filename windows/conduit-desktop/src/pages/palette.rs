//! Elevated Windows 11 Command Palette (Ctrl+K) with instant keyboard navigation.

#![cfg(windows)]

use crate::d2d::{TextAlign, VAlign};
use crate::icons;
use crate::model::{Action, FieldId, Model};
use crate::pages::DrawCtx;
use crate::surfaces;
use crate::theme::Rgba;
use crate::ui::{self, RectF};

pub fn draw(ctx: &mut DrawCtx<'_>, model: &Model, w: f32, h: f32) {
    ctx.r.fill_rect(0.0, 0.0, w, h, ctx.paint.scrim);

    let items = surfaces::palette_items(&model.palette_query.value, &model.snap);
    let visible = items.len().min(7);
    let row_h = 44.0;
    let pw = 520.0f32.min(w - 40.0);
    let ph = 60.0
        + if visible == 0 {
            52.0
        } else {
            visible as f32 * row_h + 10.0
        };
    let px = (w - pw) * 0.5;
    let py = (h * 0.16).clamp(48.0, (h - ph - 24.0).max(48.0));

    // Click outside backdrop to dismiss
    let _ = ctx.push_hit(RectF::new(0.0, 0.0, w, h), Action::ClosePalette);
    // Absorb clicks inside palette body
    let _ = ctx.push_hit(RectF::new(px, py, pw, ph), Action::Noop);

    ctx.r.fill_rounded_rect(
        px,
        py + 6.0,
        pw,
        ph,
        12.0,
        Rgba::BLACK.alpha(if ctx.paint.dark { 0.42 } else { 0.16 }),
    );
    ctx.r
        .fill_rounded_rect(px, py, pw, ph, 12.0, ctx.paint.dialog_bg);
    ctx.r
        .stroke_rounded_rect(px, py, pw, ph, 12.0, 1.0, ctx.paint.line);

    ctx.text_box(
        RectF::new(px + 12.0, py + 12.0, pw - 24.0, 36.0),
        FieldId::PaletteQuery,
        &model.palette_query,
        &ui::t("Jump to a page, action, link, or notification..."),
    );
    ctx.r
        .draw_line(px, py + 56.0, px + pw, py + 56.0, 1.0, ctx.paint.divider);

    let mut ry = py + 62.0;
    if items.is_empty() {
        ctx.r.draw_text(
            &ui::t("No matching commands"),
            px + 20.0,
            ry,
            pw - 40.0,
            44.0,
            13.0,
            400,
            ctx.paint.faint,
            TextAlign::Center,
            VAlign::Center,
            false,
        );
    } else {
        let selected_idx = model.palette_index.min(visible.saturating_sub(1));
        for (idx, item) in items.iter().take(visible).enumerate() {
            let row = RectF::new(px + 8.0, ry, pw - 16.0, row_h - 4.0);
            let action = Action::PaletteSelect(item.action.clone());
            let (hovered, pressed) = ctx.push_hit(row, action);
            let is_sel = idx == selected_idx;
            if is_sel || pressed || hovered {
                let bg = if pressed {
                    ctx.paint.press_wash
                } else if is_sel {
                    ctx.paint.selected
                } else {
                    ctx.paint.hover_wash
                };
                ctx.r.fill_rounded_rect(row.x, row.y, row.w, row.h, 6.0, bg);
            }
            if is_sel {
                ctx.r.fill_rounded_rect(
                    row.x + 2.0,
                    row.y + 9.0,
                    3.0,
                    row.h - 18.0,
                    1.5,
                    ctx.paint.accent,
                );
            }
            ctx.r.draw_icon(
                &icons::SEARCH,
                row.x + 12.0,
                row.y + 12.0,
                15.0,
                if is_sel {
                    ctx.paint.accent
                } else {
                    ctx.paint.faint
                },
            );
            ctx.r.draw_text(
                &ui::t(&item.title),
                row.x + 36.0,
                row.y + 4.0,
                row.w - 104.0,
                18.0,
                13.0,
                600,
                ctx.paint.text,
                TextAlign::Left,
                VAlign::Center,
                false,
            );
            if !item.subtitle.is_empty() {
                ctx.r.draw_text(
                    &ui::t(&item.subtitle),
                    row.x + 36.0,
                    row.y + 21.0,
                    row.w - 104.0,
                    16.0,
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
    }
}
