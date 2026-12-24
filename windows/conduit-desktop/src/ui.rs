//! Refined Windows 11 / Fluent 2 Pro Max component primitives for Direct2D.

#![cfg(windows)]

use crate::d2d::{D2dRenderer, TextAlign, VAlign};
use crate::i18n;
use crate::icons::{self, Icon};
use crate::text_input::TextInput;
use crate::theme::{Paint, Rgba};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ButtonStyle {
    Accent,
    Standard,
    Subtle,
    Ghost,
    AccentGhost,
    Danger,
    DangerGhost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum InfoTone {
    Info,
    Success,
    Warning,
    Error,
}

pub fn t(en: &str) -> String {
    i18n::translate_active(en).into_owned()
}

pub fn route_label(route: &str) -> String {
    if route.eq_ignore_ascii_case("tailscale") {
        "Tailscale".to_string()
    } else {
        route.to_uppercase()
    }
}

/// Crisp full-color Microsoft Phone Link-inspired Fluent brand icon rendered natively in Direct2D.
/// Always legible on both dark and light surfaces without monochrome theme swapping.
pub fn draw_phone_link_brand_icon(r: &mut D2dRenderer, x: f32, y: f32, size: f32) {
    let s = size / 24.0;
    let px = |v: f32| x + v * s;
    let py = |v: f32| y + v * s;
    let ps = |v: f32| v * s;

    // Laptop display bezel (rich Fluent Cobalt Blue)
    r.fill_rounded_rect(
        px(6.2),
        py(3.2),
        ps(15.6),
        ps(12.2),
        ps(2.2),
        Rgba::from_rgb(0x0b6bcb),
    );
    // Laptop inner screen (vibrant Azure)
    r.fill_rounded_rect(
        px(7.6),
        py(4.6),
        ps(12.8),
        ps(9.4),
        ps(1.1),
        Rgba::from_rgb(0x2fa8f8),
    );
    // Subtle upper-left screen highlight
    r.fill_rounded_rect(
        px(7.6),
        py(4.6),
        ps(7.0),
        ps(9.4),
        ps(1.1),
        Rgba::WHITE.alpha(0.14),
    );
    // Laptop base bar
    r.fill_rounded_rect(
        px(4.6),
        py(15.8),
        ps(18.4),
        ps(2.2),
        ps(1.1),
        Rgba::from_rgb(0x09539b),
    );
    // Soft depth shadow separating smartphone from laptop
    r.fill_rounded_rect(
        px(3.2),
        py(7.2),
        ps(10.4),
        ps(14.6),
        ps(2.2),
        Rgba::from_rgb(0x001d42).alpha(0.30),
    );
    // Foreground smartphone (luminous Sky-Cyan Fluent body)
    r.fill_rounded_rect(
        px(2.0),
        py(6.4),
        ps(10.4),
        ps(14.8),
        ps(2.2),
        Rgba::from_rgb(0x1db4f6),
    );
    // Upper luminous tint on smartphone
    r.fill_rounded_rect(
        px(2.0),
        py(6.4),
        ps(10.4),
        ps(7.4),
        ps(2.2),
        Rgba::from_rgb(0x69ebff).alpha(0.38),
    );
    // Crisp inner glass rim
    r.stroke_rounded_rect(
        px(2.4),
        py(6.8),
        ps(9.6),
        ps(14.0),
        ps(1.85),
        (0.7 * s).max(0.6),
        Rgba::WHITE.alpha(0.38),
    );
    // Top speaker pill & bottom home indicator
    r.fill_rounded_rect(
        px(5.7),
        py(8.2),
        ps(3.0),
        ps(0.9),
        ps(0.45),
        Rgba::WHITE.alpha(0.80),
    );
    r.fill_rounded_rect(
        px(5.1),
        py(19.0),
        ps(4.2),
        ps(1.0),
        ps(0.5),
        Rgba::WHITE.alpha(0.94),
    );
}

/// Minimal live connection status dot (6px diameter). Strictly for real live state.
pub fn draw_status_dot(r: &D2dRenderer, cx: f32, cy: f32, color: Rgba) {
    r.fill_circle(cx, cy, 3.2, color);
}

/// Clean single-elevation grouped card surface with ultra-subtle 1px hairline border.
pub fn draw_grouped_surface(r: &D2dRenderer, paint: &Paint, rect: RectF) {
    r.fill_rounded_rect(rect.x, rect.y, rect.w, rect.h, 10.0, paint.card);
    r.stroke_rounded_rect(rect.x, rect.y, rect.w, rect.h, 10.0, 1.0, paint.line);
    if !paint.dark {
        r.draw_line(
            rect.x + 10.0,
            rect.y + rect.h - 0.5,
            rect.x + rect.w - 10.0,
            rect.y + rect.h - 0.5,
            1.0,
            paint.border_bottom,
        );
    }
}

/// Quiet 1px horizontal hairline divider inside a grouped surface.
pub fn draw_row_divider(r: &D2dRenderer, paint: &Paint, x: f32, y: f32, w: f32) {
    r.draw_line(x, y, x + w, y, 1.0, paint.divider);
}

/// Measure exact minimum width so a labeled button never clips or shows ellipsis in EN or ZH.
pub fn measure_button_width(r: &mut D2dRenderer, label: &str, has_icon: bool) -> f32 {
    let (tw, _) = r.measure_text(label, 600.0, 13.0, 600, false);
    let icon_part = if has_icon { 15.0 + 7.0 } else { 0.0 };
    (tw + icon_part + 28.0).max(96.0)
}

#[allow(clippy::too_many_arguments)]
pub fn draw_button(
    r: &mut D2dRenderer,
    paint: &Paint,
    rect: RectF,
    label: &str,
    icon: Option<&Icon>,
    style: ButtonStyle,
    hovered: bool,
    pressed: bool,
    disabled: bool,
) {
    let (bg, border, fg) = button_palette(paint, style, hovered, pressed, disabled);
    if bg.a > 0.0 {
        r.fill_rounded_rect(rect.x, rect.y, rect.w, rect.h, 6.0, bg);
    }
    if border.a > 0.0 {
        r.stroke_rounded_rect(rect.x, rect.y, rect.w, rect.h, 6.0, 1.0, border);
    }

    let weight = match style {
        ButtonStyle::Accent | ButtonStyle::Danger => 600,
        _ => 500,
    };
    let font_size = 13.0;
    let icon_sz = 15.0;
    if let Some(ic) = icon {
        if label.is_empty() {
            r.draw_icon(
                ic,
                rect.x + (rect.w - icon_sz) * 0.5,
                rect.y + (rect.h - icon_sz) * 0.5,
                icon_sz,
                fg,
            );
        } else {
            let (tw, _) = r.measure_text(label, 1000.0, font_size, weight, false);
            let gap = 7.0;
            let content_w = icon_sz + gap + tw;
            let fits = content_w <= rect.w - 16.0;
            let start_x = if fits {
                rect.x + (rect.w - content_w) * 0.5
            } else {
                rect.x + 10.0
            };
            let text_x = start_x + icon_sz + gap;
            let avail_w = (rect.x + rect.w - 6.0 - text_x).max(12.0);
            r.draw_icon(ic, start_x, rect.y + (rect.h - icon_sz) * 0.5, icon_sz, fg);
            if fits {
                r.draw_text_exact(
                    label,
                    text_x,
                    rect.y,
                    avail_w,
                    rect.h,
                    font_size,
                    weight,
                    fg,
                    TextAlign::Left,
                    VAlign::Center,
                );
            } else {
                r.draw_text(
                    label,
                    text_x,
                    rect.y,
                    avail_w,
                    rect.h,
                    font_size,
                    weight,
                    fg,
                    TextAlign::Left,
                    VAlign::Center,
                    false,
                );
            }
        }
    } else {
        r.draw_text_exact(
            label,
            rect.x + 8.0,
            rect.y,
            (rect.w - 16.0).max(8.0),
            rect.h,
            font_size,
            weight,
            fg,
            TextAlign::Center,
            VAlign::Center,
        );
    }
}

/// Pure icon-only button: crisp centered Lucide glyph, zero text clutter, restrained surface.
#[allow(clippy::too_many_arguments)]
pub fn draw_icon_button(
    r: &mut D2dRenderer,
    paint: &Paint,
    rect: RectF,
    icon: &Icon,
    style: ButtonStyle,
    hovered: bool,
    pressed: bool,
    disabled: bool,
) {
    let (bg, border, fg) = button_palette(paint, style, hovered, pressed, disabled);
    let radius = if rect.w <= 34.0 { 6.0 } else { 7.0 };
    if bg.a > 0.0 {
        r.fill_rounded_rect(rect.x, rect.y, rect.w, rect.h, radius, bg);
    }
    if border.a > 0.0 {
        r.stroke_rounded_rect(rect.x, rect.y, rect.w, rect.h, radius, 1.0, border);
    }
    let icon_sz = if rect.w >= 36.0 { 16.0 } else { 15.0 };
    r.draw_icon(
        icon,
        rect.x + (rect.w - icon_sz) * 0.5,
        rect.y + (rect.h - icon_sz) * 0.5,
        icon_sz,
        fg,
    );
}

fn button_palette(
    paint: &Paint,
    style: ButtonStyle,
    hovered: bool,
    pressed: bool,
    disabled: bool,
) -> (Rgba, Rgba, Rgba) {
    if disabled {
        let (bg, border) = match style {
            ButtonStyle::Ghost | ButtonStyle::AccentGhost | ButtonStyle::DangerGhost => {
                (Rgba::TRANSPARENT, Rgba::TRANSPARENT)
            }
            _ => (
                paint.control.alpha(paint.control.a * 0.45),
                paint.line.alpha(paint.line.a * 0.55),
            ),
        };
        return (bg, border, paint.faint.alpha(0.50));
    }
    match style {
        ButtonStyle::Accent => {
            let bg = if pressed {
                paint.accent_press
            } else if hovered {
                paint.accent_hover
            } else {
                paint.accent_fill
            };
            (bg, Rgba::TRANSPARENT, paint.text_on_accent)
        }
        ButtonStyle::Standard => {
            let bg = if pressed {
                paint.control_press
            } else if hovered {
                paint.control_hover
            } else {
                paint.control
            };
            (bg, paint.line, paint.text)
        }
        ButtonStyle::Subtle => {
            let bg = if pressed {
                paint.press_wash
            } else if hovered {
                paint.hover_wash
            } else {
                paint.card_secondary
            };
            let fg = if hovered || pressed {
                paint.text
            } else {
                paint.subdued
            };
            (bg, paint.line.alpha(paint.line.a * 0.75), fg)
        }
        ButtonStyle::Ghost => {
            let bg = if pressed {
                paint.press_wash
            } else if hovered {
                paint.hover_wash
            } else {
                Rgba::TRANSPARENT
            };
            let fg = if hovered || pressed {
                paint.text
            } else {
                paint.subdued
            };
            (bg, Rgba::TRANSPARENT, fg)
        }
        ButtonStyle::AccentGhost => {
            let bg = if pressed {
                paint.accent.alpha(0.24)
            } else if hovered {
                paint.accent.alpha(0.20)
            } else {
                paint.accent_subtle
            };
            (bg, paint.accent.alpha(0.28), paint.accent)
        }
        ButtonStyle::Danger => {
            let bg = if pressed {
                paint.danger.alpha(0.82)
            } else if hovered {
                paint.danger
            } else {
                paint.danger.alpha(0.92)
            };
            (bg, Rgba::TRANSPARENT, Rgba::WHITE)
        }
        ButtonStyle::DangerGhost => {
            let bg = if pressed {
                paint.danger_bg
            } else if hovered {
                paint.danger_bg.alpha(0.85)
            } else {
                Rgba::TRANSPARENT
            };
            let fg = if hovered || pressed {
                paint.danger
            } else {
                paint.subdued
            };
            (bg, Rgba::TRANSPARENT, fg)
        }
    }
}

/// Crisp floating Windows 11 Fluent hover tooltip for pure icon buttons.
pub fn draw_tooltip(
    r: &mut D2dRenderer,
    paint: &Paint,
    anchor: RectF,
    text: &str,
    win_w: f32,
    win_h: f32,
) {
    if text.is_empty() {
        return;
    }
    let (tw, _) = r.measure_text(text, 360.0, 11.5, 500, false);
    let pad_x = 10.0;
    let tip_w = (tw + pad_x * 2.0 + 4.0).clamp(40.0, 360.0);
    let tip_h = 26.0;
    let gap = 6.0;

    let mut tx = anchor.x + (anchor.w - tip_w) * 0.5;
    tx = tx.clamp(8.0, (win_w - tip_w - 8.0).max(8.0));

    let ty = if anchor.y - tip_h - gap >= 8.0 {
        anchor.y - tip_h - gap
    } else {
        (anchor.y + anchor.h + gap).min(win_h - tip_h - 8.0)
    };

    // Subtle ambient drop shadow
    r.fill_rounded_rect(
        tx,
        ty + 2.0,
        tip_w,
        tip_h,
        6.0,
        Rgba::BLACK.alpha(if paint.dark { 0.34 } else { 0.18 }),
    );
    r.fill_rounded_rect(tx, ty, tip_w, tip_h, 6.0, paint.tooltip_bg);
    r.stroke_rounded_rect(tx, ty, tip_w, tip_h, 6.0, 1.0, paint.tooltip_border);
    r.draw_text_exact(
        text,
        tx + 4.0,
        ty,
        (tip_w - 8.0).max(16.0),
        tip_h,
        11.5,
        500,
        Rgba::from_rgb(0xf5f7fa),
        TextAlign::Center,
        VAlign::Center,
    );
}

/// Modern Windows 11 ToggleSwitch (38x20 track, crisp 14px thumb, clean without redundant text).
pub fn draw_toggle_switch(
    r: &mut D2dRenderer,
    paint: &Paint,
    x: f32,
    y: f32,
    on: bool,
    hovered: bool,
    _show_label: bool,
) -> RectF {
    let w = 38.0;
    let h = 20.0;
    if on {
        let bg = if hovered {
            paint.accent_hover
        } else {
            paint.accent_fill
        };
        r.fill_rounded_rect(x, y, w, h, h * 0.5, bg);
        let knob_r = if hovered { 6.6 } else { 6.0 };
        r.fill_circle(x + w - 10.0, y + h * 0.5, knob_r, paint.text_on_accent);
    } else {
        let bg = if hovered {
            paint.hover_wash
        } else {
            paint.card_secondary
        };
        let stroke = if hovered {
            paint.subdued
        } else {
            paint.faint.alpha(0.75)
        };
        r.fill_rounded_rect(x, y, w, h, h * 0.5, bg);
        r.stroke_rounded_rect(x, y, w, h, h * 0.5, 1.0, stroke);
        let knob_r = if hovered { 6.4 } else { 5.8 };
        let knob_col = if hovered { paint.text } else { paint.subdued };
        r.fill_circle(x + 10.0, y + h * 0.5, knob_r, knob_col);
    }
    RectF::new(x - 2.0, y - 4.0, w + 4.0, h + 8.0)
}

/// Subtle inline pill — reserved ONLY for interactive OTP verification codes or unread counts.
pub fn draw_badge(
    r: &mut D2dRenderer,
    x: f32,
    y: f32,
    h: f32,
    label: &str,
    fg: Rgba,
    bg: Rgba,
) -> f32 {
    let (tw, _) = r.measure_text(label, 260.0, 11.5, 600, false);
    let w = (tw + 16.0).max(28.0);
    r.fill_rounded_rect(x, y, w, h, 5.0, bg);
    r.draw_text_exact(
        label,
        x + 2.0,
        y,
        (w - 4.0).max(12.0),
        h,
        11.5,
        600,
        fg,
        TextAlign::Center,
        VAlign::Center,
    );
    w
}

#[allow(clippy::too_many_arguments)]
pub fn draw_text_box(
    r: &mut D2dRenderer,
    paint: &Paint,
    rect: RectF,
    input: &TextInput,
    placeholder: &str,
    focused: bool,
    hovered: bool,
    caret_visible: bool,
) -> (f32, f32) {
    let bg = if focused {
        paint.input_focus_bg
    } else if hovered {
        paint.control_hover
    } else {
        paint.input_bg
    };
    r.fill_rounded_rect(rect.x, rect.y, rect.w, rect.h, 6.0, bg);
    let border = if focused {
        paint.accent.alpha(0.85)
    } else if hovered {
        paint.subdued.alpha(0.35)
    } else {
        paint.line
    };
    r.stroke_rounded_rect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        6.0,
        if focused { 1.25 } else { 1.0 },
        border,
    );
    if focused {
        r.draw_line(
            rect.x + 6.0,
            rect.y + rect.h - 1.0,
            rect.x + rect.w - 6.0,
            rect.y + rect.h - 1.0,
            2.0,
            paint.accent,
        );
    }

    let pad_x = 11.0;
    let inner_x = rect.x + pad_x;
    let inner_w = (rect.w - pad_x * 2.0).max(16.0);
    let font_size = 13.0;
    let (display, ime_start, ime_end) = input.display_text_with_ime();
    let text = display.as_str();

    let caret_byte = if ime_end > ime_start {
        ime_end
    } else {
        input.cursor
    };
    let caret_px = r.caret_x_for_byte(text, caret_byte, font_size, 400);
    let scroll_x = if caret_px > inner_w - 4.0 {
        caret_px - (inner_w - 4.0)
    } else {
        0.0
    };

    r.push_clip(inner_x - 1.0, rect.y + 1.0, inner_w + 2.0, rect.h - 2.0);
    if focused && ime_end == ime_start && input.has_selection() {
        let sel = input.selection();
        let sx = r.caret_x_for_byte(text, sel.start, font_size, 400) - scroll_x;
        let ex = r.caret_x_for_byte(text, sel.end, font_size, 400) - scroll_x;
        r.fill_rounded_rect(
            inner_x + sx.max(0.0),
            rect.y + 6.0,
            (ex - sx).max(2.0),
            rect.h - 12.0,
            3.0,
            paint.accent.alpha(0.28),
        );
    }
    if text.is_empty() {
        r.draw_text(
            placeholder,
            inner_x,
            rect.y,
            inner_w,
            rect.h,
            font_size,
            400,
            paint.faint,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
    } else {
        r.draw_text(
            text,
            inner_x - scroll_x,
            rect.y,
            inner_w + scroll_x + 40.0,
            rect.h,
            font_size,
            400,
            paint.text,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        if ime_end > ime_start {
            let ix0 = inner_x + r.caret_x_for_byte(text, ime_start, font_size, 400) - scroll_x;
            let ix1 = inner_x + r.caret_x_for_byte(text, ime_end, font_size, 400) - scroll_x;
            r.draw_line(
                ix0,
                rect.y + rect.h - 6.0,
                ix1,
                rect.y + rect.h - 6.0,
                1.25,
                paint.accent,
            );
        }
    }
    if focused && caret_visible {
        let cx = inner_x + caret_px - scroll_x;
        r.draw_line(
            cx,
            rect.y + 7.0,
            cx,
            rect.y + rect.h - 7.0,
            1.5,
            paint.accent,
        );
    }
    r.pop_clip();

    (
        (inner_x + caret_px - scroll_x).clamp(inner_x, inner_x + inner_w),
        rect.y + rect.h + 2.0,
    )
}

pub fn draw_progress_bar(
    r: &D2dRenderer,
    paint: &Paint,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    ratio: f32,
) {
    let ratio = ratio.clamp(0.0, 1.0);
    let rad = h * 0.5;
    r.fill_rounded_rect(x, y, w, h, rad, paint.divider);
    let fw = (w * ratio).max(if ratio > 0.0 { h } else { 0.0 });
    if fw > 0.0 {
        r.fill_rounded_rect(x, y, fw, h, rad, paint.accent_fill);
    }
}

pub fn draw_section_label(r: &mut D2dRenderer, paint: &Paint, x: f32, y: f32, w: f32, label: &str) {
    r.draw_text(
        label,
        x,
        y,
        w,
        18.0,
        12.0,
        600,
        paint.subdued,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
}

pub fn draw_empty_state(
    r: &mut D2dRenderer,
    paint: &Paint,
    rect: RectF,
    icon: &Icon,
    title: &str,
    subtitle: &str,
) {
    draw_grouped_surface(r, paint, rect);
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5 - 22.0;
    r.fill_circle(cx, cy, 20.0, paint.card_secondary);
    r.draw_icon(icon, cx - 10.0, cy - 10.0, 20.0, paint.faint);
    r.draw_text(
        title,
        rect.x + 24.0,
        cy + 26.0,
        rect.w - 48.0,
        22.0,
        13.5,
        600,
        paint.text,
        TextAlign::Center,
        VAlign::Center,
        false,
    );
    if !subtitle.is_empty() {
        r.draw_text(
            subtitle,
            rect.x + 40.0,
            cy + 48.0,
            rect.w - 80.0,
            36.0,
            12.0,
            400,
            paint.subdued,
            TextAlign::Center,
            VAlign::Top,
            true,
        );
    }
}

pub fn draw_toast(r: &mut D2dRenderer, paint: &Paint, rect: RectF, tone: InfoTone, message: &str) {
    let (tint, icon_color, icon) = match tone {
        InfoTone::Info => (paint.accent.alpha(0.10), paint.accent, &icons::INFO),
        InfoTone::Success => (paint.green_bg.alpha(0.45), paint.green, &icons::CHECK),
        InfoTone::Warning => (
            paint.amber_bg.alpha(0.45),
            paint.amber,
            &icons::ALERT_CIRCLE,
        ),
        InfoTone::Error => (
            paint.danger_bg.alpha(0.45),
            paint.danger,
            &icons::ALERT_CIRCLE,
        ),
    };
    r.fill_rounded_rect(
        rect.x,
        rect.y + 3.0,
        rect.w,
        rect.h,
        9.0,
        Rgba::BLACK.alpha(if paint.dark { 0.38 } else { 0.14 }),
    );
    r.fill_rounded_rect(rect.x, rect.y, rect.w, rect.h, 9.0, paint.dialog_bg);
    r.fill_rounded_rect(rect.x, rect.y, rect.w, rect.h, 9.0, tint);
    r.stroke_rounded_rect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        9.0,
        1.0,
        icon_color.alpha(0.35),
    );
    r.draw_icon(
        icon,
        rect.x + 12.0,
        rect.y + (rect.h - 15.0) * 0.5,
        15.0,
        icon_color,
    );
    r.draw_text(
        message,
        rect.x + 34.0,
        rect.y,
        (rect.w - 68.0).max(20.0),
        rect.h,
        12.5,
        500,
        paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
}

pub fn draw_scrollbar(
    r: &D2dRenderer,
    paint: &Paint,
    viewport: RectF,
    content_h: f32,
    scroll_y: f32,
    hovered: bool,
    dragging: bool,
) -> Option<RectF> {
    if content_h <= viewport.h + 1.0 {
        return None;
    }
    let track_h = (viewport.h - 12.0).max(24.0);
    let ratio = (viewport.h / content_h).clamp(0.08, 1.0);
    let thumb_h = (track_h * ratio).max(30.0);
    let max_scroll = (content_h - viewport.h).max(1.0);
    let frac = (scroll_y / max_scroll).clamp(0.0, 1.0);
    let thumb_y = viewport.y + 6.0 + (track_h - thumb_h) * frac;
    let thumb_w = if hovered || dragging { 5.5 } else { 3.5 };
    let thumb_x = viewport.x + viewport.w - thumb_w - 4.0;
    let color = if dragging {
        paint.subdued.alpha(0.75)
    } else if hovered {
        paint.subdued.alpha(0.50)
    } else {
        paint.faint.alpha(0.32)
    };
    r.fill_rounded_rect(thumb_x, thumb_y, thumb_w, thumb_h, thumb_w * 0.5, color);
    Some(RectF::new(thumb_x - 4.0, thumb_y, thumb_w + 8.0, thumb_h))
}

/// Clean row label helper inside a grouped settings surface (no bulky box-per-row).
pub fn draw_settings_row_text(
    r: &mut D2dRenderer,
    paint: &Paint,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    title: &str,
    subtitle: &str,
) {
    if subtitle.is_empty() {
        r.draw_text(
            title,
            x,
            y,
            w,
            h,
            13.0,
            500,
            paint.text,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
    } else {
        r.draw_text(
            title,
            x,
            y + 10.0,
            w,
            19.0,
            13.0,
            500,
            paint.text,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        r.draw_text(
            subtitle,
            x,
            y + 29.0,
            w,
            17.0,
            11.5,
            400,
            paint.subdued,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
    }
}

/// Subtle quiet slider control.
pub fn draw_slider(
    r: &D2dRenderer,
    paint: &Paint,
    rect: RectF,
    ratio: f32,
    hovered: bool,
    dragging: bool,
) {
    let ratio = ratio.clamp(0.0, 1.0);
    let cy = rect.y + rect.h * 0.5;
    let track_x = rect.x + 8.0;
    let track_w = (rect.w - 16.0).max(20.0);
    r.fill_rounded_rect(track_x, cy - 2.0, track_w, 4.0, 2.0, paint.divider);
    let fill_w = track_w * ratio;
    if fill_w > 0.5 {
        r.fill_rounded_rect(track_x, cy - 2.0, fill_w, 4.0, 2.0, paint.accent_fill);
    }
    let knob_x = track_x + fill_w;
    let outer_r = if dragging {
        9.0
    } else if hovered {
        8.5
    } else {
        7.5
    };
    r.fill_circle(knob_x, cy, outer_r, paint.dialog_bg);
    r.stroke_circle(knob_x, cy, outer_r, 1.0, paint.line);
    let inner_r = if dragging {
        4.2
    } else if hovered {
        5.2
    } else {
        4.5
    };
    r.fill_circle(knob_x, cy, inner_r, paint.accent_fill);
}

/// Legacy compatibility wrapper delegating to grouped surface.
#[allow(dead_code)]
pub fn draw_settings_card_shell(
    r: &mut D2dRenderer,
    paint: &Paint,
    rect: RectF,
    _icon: Option<&Icon>,
    title: &str,
    subtitle: &str,
    right_reserve: f32,
) {
    draw_grouped_surface(r, paint, rect);
    let text_w = (rect.w - 32.0 - right_reserve).max(60.0);
    draw_settings_row_text(
        r,
        paint,
        rect.x + 16.0,
        rect.y,
        text_w,
        rect.h,
        title,
        subtitle,
    );
}
