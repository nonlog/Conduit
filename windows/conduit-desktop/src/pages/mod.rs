//! Modular Windows 11 Fluent 2 Pro Max page renderers and shared DrawCtx.

#![cfg(windows)]

pub mod about;
pub mod clipboard;
pub mod extensions;
pub mod links;
pub mod notifications;
pub mod overview;
pub mod pairing;
pub mod palette;
pub mod settings;
pub mod sidebar;
pub mod transfers;

use crate::d2d::{D2dRenderer, TextAlign, VAlign};
use crate::icons::{self, Icon};
use crate::model::{Action, ConfirmKind, FieldId, Model, Page};
use crate::notices::Kind as NoticeKind;
use crate::theme::{Paint, Rgba};
use crate::ui::{self, ButtonStyle, InfoTone, RectF};
use crate::window_chrome::{BUTTON_WIDTH, CAPTION_HEIGHT};

pub struct HitRegion {
    pub rect: RectF,
    pub clip: Option<RectF>,
    pub action: Action,
    pub tooltip: Option<String>,
}

impl HitRegion {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        self.rect.contains(px, py) && self.clip.is_none_or(|c| c.contains(px, py))
    }
}

pub struct TextBoxLayout {
    pub id: FieldId,
    pub rect: RectF,
}

pub struct DrawCtx<'a> {
    pub r: &'a mut D2dRenderer,
    pub paint: Paint,
    pub hits: &'a mut Vec<HitRegion>,
    pub text_boxes: &'a mut Vec<TextBoxLayout>,
    pub slider_rect: &'a mut Option<RectF>,
    pub caret_anchor: &'a mut Option<(f32, f32)>,
    pub hovered_hit: Option<usize>,
    pub pressed_hit: Option<usize>,
    pub focused: Option<FieldId>,
    pub caret_visible: bool,
    pub slider_hovered: bool,
    pub slider_dragging: bool,
    pub current_clip: Option<RectF>,
    pub hovered_draw_count: usize,
    pub tooltip_drawn: Option<(RectF, String)>,
}

impl<'a> DrawCtx<'a> {
    pub fn push_hit(&mut self, rect: RectF, action: Action) -> (bool, bool) {
        let idx = self.hits.len();
        let hovered = self.hovered_hit == Some(idx);
        let pressed = self.pressed_hit == Some(idx);
        if hovered {
            self.hovered_draw_count += 1;
        }
        self.hits.push(HitRegion {
            rect,
            clip: self.current_clip,
            action,
            tooltip: None,
        });
        (hovered, pressed)
    }

    pub fn push_hit_tip(
        &mut self,
        rect: RectF,
        action: Action,
        tooltip: impl Into<String>,
    ) -> (bool, bool) {
        let idx = self.hits.len();
        let hovered = self.hovered_hit == Some(idx);
        let pressed = self.pressed_hit == Some(idx);
        if hovered {
            self.hovered_draw_count += 1;
        }
        self.hits.push(HitRegion {
            rect,
            clip: self.current_clip,
            action,
            tooltip: Some(tooltip.into()),
        });
        (hovered, pressed)
    }

    pub fn button(
        &mut self,
        rect: RectF,
        label: &str,
        icon: Option<&Icon>,
        style: ButtonStyle,
        action: Action,
        disabled: bool,
    ) {
        let (hovered, pressed) = if disabled {
            (false, false)
        } else {
            self.push_hit(rect, action)
        };
        ui::draw_button(
            self.r,
            &self.paint,
            rect,
            label,
            icon,
            style,
            hovered,
            pressed,
            disabled,
        );
    }

    /// Pure icon-only button with native floating hover tooltip.
    pub fn icon_button(
        &mut self,
        rect: RectF,
        icon: &Icon,
        tooltip: &str,
        style: ButtonStyle,
        action: Action,
        disabled: bool,
    ) {
        let (hovered, pressed) = if disabled {
            (false, false)
        } else {
            self.push_hit_tip(rect, action, tooltip)
        };
        ui::draw_icon_button(
            self.r,
            &self.paint,
            rect,
            icon,
            style,
            hovered,
            pressed,
            disabled,
        );
    }

    pub fn toggle(&mut self, x: f32, y: f32, on: bool, show_label: bool, action: Action) {
        let idx = self.hits.len();
        let hovered = self.hovered_hit == Some(idx);
        if hovered {
            self.hovered_draw_count += 1;
        }
        let hit_rect = ui::draw_toggle_switch(self.r, &self.paint, x, y, on, hovered, show_label);
        self.hits.push(HitRegion {
            rect: hit_rect,
            clip: self.current_clip,
            action,
            tooltip: None,
        });
    }

    pub fn text_box(
        &mut self,
        rect: RectF,
        id: FieldId,
        input: &crate::text_input::TextInput,
        placeholder: &str,
    ) {
        let action = Action::FocusField(id);
        let idx = self.hits.len();
        let hovered = self.hovered_hit == Some(idx);
        if hovered {
            self.hovered_draw_count += 1;
        }
        let focused = self.focused == Some(id);
        self.hits.push(HitRegion {
            rect,
            clip: self.current_clip,
            action,
            tooltip: None,
        });
        self.text_boxes.push(TextBoxLayout { id, rect });
        let (cx, cy) = ui::draw_text_box(
            self.r,
            &self.paint,
            rect,
            input,
            placeholder,
            focused,
            hovered,
            self.caret_visible,
        );
        if focused {
            *self.caret_anchor = Some((cx, cy));
        }
    }

    pub fn segmented(&mut self, x: f32, y: f32, h: f32, items: &[(&str, bool, Action)]) -> f32 {
        let mut cur_x = x + 3.0;
        let mut widths = Vec::with_capacity(items.len());
        let mut total_w = 4.0;
        for (label, _, _) in items {
            let (tw, _) = self.r.measure_text(label, 260.0, 12.0, 600, false);
            let w = (tw + 22.0).max(52.0);
            widths.push(w);
            total_w += w + 2.0;
        }
        self.r
            .fill_rounded_rect(x, y, total_w, h, 7.0, self.paint.card_secondary);
        self.r
            .stroke_rounded_rect(x, y, total_w, h, 7.0, 1.0, self.paint.line);
        for ((label, active, action), w) in items.iter().zip(widths.into_iter()) {
            let rect = RectF::new(cur_x, y + 3.0, w, h - 6.0);
            let (hovered, _) = self.push_hit(rect, action.clone());
            if *active {
                self.r.fill_rounded_rect(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    5.0,
                    if self.paint.dark {
                        self.paint.selected
                    } else {
                        self.paint.card
                    },
                );
                self.r.stroke_rounded_rect(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    5.0,
                    1.0,
                    self.paint.line,
                );
            } else if hovered {
                self.r.fill_rounded_rect(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    5.0,
                    self.paint.hover_wash,
                );
            }
            self.r.draw_text_exact(
                label,
                rect.x + 2.0,
                rect.y,
                (rect.w - 4.0).max(12.0),
                rect.h,
                12.0,
                if *active { 600 } else { 500 },
                if *active {
                    self.paint.text
                } else {
                    self.paint.subdued
                },
                TextAlign::Center,
                VAlign::Center,
            );
            cur_x += w + 2.0;
        }
        total_w
    }

    pub fn segmented_right(
        &mut self,
        right_x: f32,
        y: f32,
        h: f32,
        items: &[(&str, bool, Action)],
    ) -> f32 {
        let mut total_w = 4.0;
        for (label, _, _) in items {
            let (tw, _) = self.r.measure_text(label, 260.0, 12.0, 600, false);
            total_w += (tw + 22.0).max(52.0) + 2.0;
        }
        self.segmented(right_x - total_w, y, h, items)
    }

    pub fn segmented_with_icons(
        &mut self,
        x: f32,
        y: f32,
        h: f32,
        items: &[(&Icon, &str, bool, Action)],
    ) -> f32 {
        let mut cur_x = x + 3.0;
        let mut widths = Vec::with_capacity(items.len());
        let mut total_w = 4.0;
        let icon_sz = 13.0;
        let gap = 6.0;
        for (_, label, _, _) in items {
            let (tw, _) = self.r.measure_text(label, 260.0, 12.0, 600, false);
            let w = (tw + icon_sz + gap + 22.0).max(66.0);
            widths.push((w, tw));
            total_w += w + 2.0;
        }
        self.r
            .fill_rounded_rect(x, y, total_w, h, 7.0, self.paint.card_secondary);
        self.r
            .stroke_rounded_rect(x, y, total_w, h, 7.0, 1.0, self.paint.line);
        for ((icon, label, active, action), (w, tw)) in items.iter().zip(widths.into_iter()) {
            let rect = RectF::new(cur_x, y + 3.0, w, h - 6.0);
            let (hovered, _) = self.push_hit(rect, action.clone());
            if *active {
                self.r.fill_rounded_rect(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    5.0,
                    if self.paint.dark {
                        self.paint.selected
                    } else {
                        self.paint.card
                    },
                );
                self.r.stroke_rounded_rect(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    5.0,
                    1.0,
                    self.paint.line,
                );
            } else if hovered {
                self.r.fill_rounded_rect(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    5.0,
                    self.paint.hover_wash,
                );
            }
            let max_tw = (rect.w - icon_sz - gap - 12.0).max(12.0);
            let drawn_tw = tw.min(max_tw);
            let content_w = icon_sz + gap + drawn_tw;
            let start_x = rect.x + ((rect.w - content_w) * 0.5).max(6.0);
            self.r.draw_icon(
                icon,
                start_x,
                rect.y + (rect.h - icon_sz) * 0.5,
                icon_sz,
                if *active {
                    self.paint.accent
                } else {
                    self.paint.subdued
                },
            );
            self.r.draw_text_exact(
                label,
                start_x + icon_sz + gap,
                rect.y,
                max_tw,
                rect.h,
                12.0,
                if *active { 600 } else { 500 },
                if *active {
                    self.paint.text
                } else {
                    self.paint.subdued
                },
                TextAlign::Left,
                VAlign::Center,
            );
            cur_x += w + 2.0;
        }
        total_w
    }
}

/// Render floating Fluent tooltip for the currently hovered HitRegion (if it carries a tooltip).
pub fn draw_hover_tooltip(ctx: &mut DrawCtx<'_>, w: f32, h: f32) {
    let Some(idx) = ctx.hovered_hit else {
        return;
    };
    let Some(hit) = ctx.hits.get(idx) else {
        return;
    };
    let Some(tip) = hit.tooltip.clone() else {
        return;
    };
    let rect = hit.rect;
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    if hit.clip.is_some_and(|c| !c.contains(cx, cy)) {
        return;
    }
    ui::draw_tooltip(ctx.r, &ctx.paint, rect, &tip, w, h);
    ctx.tooltip_drawn = Some((rect, tip));
}

/// Native-styled Win11 caption controls (Minimize, Maximize/Restore, Close).
pub fn draw_caption(ctx: &mut DrawCtx<'_>, w: f32) {
    let h = CAPTION_HEIGHT as f32;
    let bw = BUTTON_WIDTH as f32;
    let buttons = [
        (w - bw * 3.0, Action::CaptionMinimize, false),
        (w - bw * 2.0, Action::CaptionMaximize, false),
        (w - bw, Action::CaptionClose, true),
    ];
    for (bx, action, is_close) in buttons {
        let rect = RectF::new(bx, 0.0, bw, h);
        let (hovered, pressed) = ctx.push_hit(rect, action.clone());
        if hovered || pressed {
            let bg = if is_close {
                if pressed {
                    ctx.paint.close_hover.alpha(0.85)
                } else {
                    ctx.paint.close_hover
                }
            } else if pressed {
                ctx.paint.press_wash
            } else {
                ctx.paint.hover_wash
            };
            ctx.r.fill_rect(bx, 0.0, bw, h, bg);
        }
        let fg = if is_close && (hovered || pressed) {
            Rgba::WHITE
        } else {
            ctx.paint.subdued
        };
        let cx = bx + bw * 0.5;
        let cy = h * 0.5;
        match action {
            Action::CaptionMinimize => {
                ctx.r.draw_line(cx - 5.0, cy, cx + 5.0, cy, 1.0, fg);
            }
            Action::CaptionMaximize => {
                ctx.r
                    .stroke_rounded_rect(cx - 4.5, cy - 4.5, 9.0, 9.0, 1.0, 1.0, fg);
            }
            Action::CaptionClose => {
                ctx.r
                    .draw_line(cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, 1.15, fg);
                ctx.r
                    .draw_line(cx + 4.5, cy - 4.5, cx - 4.5, cy + 4.5, 1.15, fg);
            }
            _ => {}
        }
    }
}

/// Compact target device switcher shown only when 2+ peers are paired.
pub fn draw_target_device_bar(
    ctx: &mut DrawCtx<'_>,
    model: &Model,
    x: f32,
    y: f32,
    _w: f32,
) -> f32 {
    if model.snap.peers.len() <= 1 {
        return 0.0;
    }
    let ordered: Vec<&crate::bridge::PeerDevice> = model
        .snap
        .peers
        .iter()
        .filter(|peer| !peer.is_desktop())
        .chain(model.snap.peers.iter().filter(|peer| peer.is_desktop()))
        .collect();
    let items: Vec<(&Icon, String, bool, Action)> = ordered
        .into_iter()
        .map(|peer| {
            let active = model.selected_peer_id().as_deref() == Some(peer.id.as_str());
            let icon = if peer.is_desktop() {
                &icons::MONITOR
            } else {
                &icons::SMARTPHONE
            };
            let label = if peer.name.is_empty() {
                peer.id.chars().take(8).collect()
            } else {
                peer.name.clone()
            };
            (icon, label, active, Action::SelectPeer(peer.id.clone()))
        })
        .collect();
    let refs: Vec<(&Icon, &str, bool, Action)> = items
        .iter()
        .map(|(icon, l, a, act)| (*icon, l.as_str(), *a, act.clone()))
        .collect();
    ctx.segmented_with_icons(x, y, 30.0, &refs);
    40.0
}

/// Render active page inside the clipped scrollable viewport and return total content height.
pub fn draw_active_page(
    ctx: &mut DrawCtx<'_>,
    model: &Model,
    viewport: RectF,
    scroll_y: f32,
) -> f32 {
    let pad_x = if viewport.w > 980.0 { 32.0 } else { 24.0 };
    let content_w = (viewport.w - pad_x * 2.0).clamp(320.0, 980.0);
    let x = viewport.x + ((viewport.w - content_w) * 0.5).max(pad_x);
    let start_y = viewport.y + 8.0 - scroll_y;
    let mut y = start_y;

    let title = ui::t(model.page.label());
    ctx.r.draw_text(
        &title,
        x,
        y,
        content_w,
        34.0,
        23.0,
        600,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    y += 42.0;

    if matches!(
        model.page,
        Page::Overview
            | Page::Transfers
            | Page::Notifications
            | Page::Clipboard
            | Page::Links
            | Page::Extensions
    ) {
        y += draw_target_device_bar(ctx, model, x, y, content_w);
    }

    let body_h = match model.page {
        Page::Overview => overview::draw(ctx, model, x, y, content_w),
        Page::Transfers => transfers::draw(ctx, model, x, y, content_w),
        Page::Notifications => notifications::draw(ctx, model, x, y, content_w),
        Page::Clipboard => clipboard::draw(ctx, model, x, y, content_w),
        Page::Links => links::draw(ctx, model, x, y, content_w),
        Page::Pairing => pairing::draw(ctx, model, x, y, content_w),
        Page::Extensions => extensions::draw(ctx, model, x, y, content_w),
        Page::Settings => settings::draw(ctx, model, x, y, content_w),
        Page::About => about::draw(ctx, model, x, y, content_w),
    };

    (y - start_y) + body_h + 32.0
}

/// Non-layout-shifting floating toast in the bottom-right corner of the window.
pub fn draw_notice_toast(ctx: &mut DrawCtx<'_>, model: &Model, w: f32, h: f32) {
    let Some(notice) = model.notice.as_ref() else {
        return;
    };
    let max_w = (w - 40.0).clamp(180.0, 400.0);
    let (tw, _) = ctx
        .r
        .measure_text(&notice.message, max_w - 68.0, 12.5, 500, false);
    let toast_w = (tw + 74.0).clamp(180.0, max_w);
    let toast_h = 38.0;
    let tx = (w - toast_w - 20.0).max(20.0);
    let ty = (h - toast_h - 20.0).max(CAPTION_HEIGHT + 12.0);
    let bar = RectF::new(tx, ty, toast_w, toast_h);
    let tone = match notice.kind {
        NoticeKind::Error => InfoTone::Error,
        NoticeKind::Success => InfoTone::Success,
        NoticeKind::Progress => InfoTone::Info,
    };
    let _ = ctx.push_hit(bar, Action::Noop);
    ui::draw_toast(ctx.r, &ctx.paint, bar, tone, &notice.message);
    ctx.icon_button(
        RectF::new(bar.x + bar.w - 31.0, bar.y + 6.0, 26.0, 26.0),
        &icons::CLOSE,
        &ui::t("Dismiss"),
        ButtonStyle::Ghost,
        Action::DismissNotice,
        false,
    );
}

pub fn draw_confirm_dialog(ctx: &mut DrawCtx<'_>, kind: &ConfirmKind, w: f32, h: f32) {
    ctx.r.fill_rect(0.0, 0.0, w, h, ctx.paint.scrim);
    let dw = 400.0f32.min(w - 40.0);
    let dh = 180.0;
    let dx = (w - dw) * 0.5;
    let dy = (h - dh) * 0.5;
    let _ = ctx.push_hit(RectF::new(0.0, 0.0, w, h), Action::ConfirmCancel);
    let _ = ctx.push_hit(RectF::new(dx, dy, dw, dh), Action::Noop);
    let (title, body, confirm_label) = match kind {
        ConfirmKind::UnpairPeer(_, name) => (
            ui::t("Unpair device"),
            format!("{}: {name}", ui::t("Remove paired device and revoke trust")),
            ui::t("Unpair"),
        ),
        ConfirmKind::RekeyIdentity => (
            ui::t("Reset this PC's identity"),
            ui::t(
                "Generate a new unique device ID for this PC without affecting other computers. Phones will need to pair with this PC again.",
            ),
            ui::t("Reset"),
        ),
        ConfirmKind::ClearTransfers => (
            ui::t("Clear transfers"),
            ui::t("Clear completed transfer history from the list?"),
            ui::t("Clear"),
        ),
        ConfirmKind::ClearClipboard => (
            ui::t("Clear clipboard"),
            ui::t("Clear saved clipboard history?"),
            ui::t("Clear"),
        ),
        ConfirmKind::ClearLinks => (
            ui::t("Clear links"),
            ui::t("Clear saved link history?"),
            ui::t("Clear"),
        ),
        ConfirmKind::ClearNotifications => (
            ui::t("Clear notifications"),
            ui::t("Dismiss all active notifications from phone?"),
            ui::t("Clear"),
        ),
    };

    ctx.r.fill_rounded_rect(
        dx,
        dy + 4.0,
        dw,
        dh,
        12.0,
        Rgba::BLACK.alpha(if ctx.paint.dark { 0.36 } else { 0.14 }),
    );
    ctx.r
        .fill_rounded_rect(dx, dy, dw, dh, 12.0, ctx.paint.dialog_bg);
    ctx.r
        .stroke_rounded_rect(dx, dy, dw, dh, 12.0, 1.0, ctx.paint.line);
    ctx.r.draw_text(
        &title,
        dx + 22.0,
        dy + 18.0,
        dw - 44.0,
        26.0,
        16.5,
        600,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    ctx.r.draw_text(
        &body,
        dx + 22.0,
        dy + 50.0,
        dw - 44.0,
        52.0,
        13.0,
        400,
        ctx.paint.subdued,
        TextAlign::Left,
        VAlign::Top,
        true,
    );
    ctx.r.draw_line(
        dx,
        dy + dh - 60.0,
        dx + dw,
        dy + dh - 60.0,
        1.0,
        ctx.paint.divider,
    );
    let bw = (dw - 54.0) * 0.5;
    ctx.button(
        RectF::new(dx + 22.0, dy + dh - 46.0, bw, 32.0),
        &confirm_label,
        None,
        ButtonStyle::Danger,
        Action::ConfirmAccept,
        false,
    );
    ctx.button(
        RectF::new(dx + 32.0 + bw, dy + dh - 46.0, bw, 32.0),
        &ui::t("Cancel"),
        None,
        ButtonStyle::Standard,
        Action::ConfirmCancel,
        false,
    );
}

pub fn draw_drop_overlay(ctx: &mut DrawCtx<'_>, w: f32, h: f32) {
    ctx.r.fill_rect(0.0, 0.0, w, h, ctx.paint.scrim);
    let _ = ctx.push_hit(RectF::new(0.0, 0.0, w, h), Action::Noop);
    let bw = 340.0f32.min(w - 60.0);
    let bh = 132.0;
    let bx = (w - bw) * 0.5;
    let by = (h - bh) * 0.5;
    ctx.r
        .fill_rounded_rect(bx, by, bw, bh, 12.0, ctx.paint.dialog_bg);
    ctx.r
        .stroke_rounded_rect(bx, by, bw, bh, 12.0, 1.5, ctx.paint.accent);
    ctx.r.draw_icon(
        &icons::UPLOAD,
        bx + bw * 0.5 - 15.0,
        by + 28.0,
        30.0,
        ctx.paint.accent,
    );
    ctx.r.draw_text(
        &ui::t("Drop files to send to phone"),
        bx + 20.0,
        by + 72.0,
        bw - 40.0,
        28.0,
        14.5,
        600,
        ctx.paint.text,
        TextAlign::Center,
        VAlign::Center,
        false,
    );
}
