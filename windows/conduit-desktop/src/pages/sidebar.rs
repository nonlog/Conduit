//! Sleek Fluent 2 Pro Max NavigationView sidebar with full-color Phone Link brand mark.

#![cfg(windows)]

use crate::d2d::{TextAlign, VAlign};
use crate::icons::{self, Icon};
use crate::model::{Action, Model, Page};
use crate::pages::DrawCtx;
use crate::ui::{self, ButtonStyle, RectF};

pub const EXPANDED_W: f32 = 212.0;
pub const COLLAPSED_W: f32 = 56.0;

const MAIN_NAV: &[(Page, &Icon)] = &[
    (Page::Overview, &icons::HOME),
    (Page::Transfers, &icons::TRANSFER),
    (Page::Notifications, &icons::BELL),
    (Page::Links, &icons::LINK),
    (Page::Clipboard, &icons::CLIPBOARD),
    (Page::Extensions, &icons::PUZZLE),
    (Page::Pairing, &icons::QR_CODE),
];

const FOOTER_NAV: &[(Page, &Icon)] = &[
    (Page::Settings, &icons::SETTINGS),
    (Page::About, &icons::INFO),
];

pub fn draw(ctx: &mut DrawCtx<'_>, model: &Model, window_w: f32, window_h: f32) -> f32 {
    let collapsed = model.is_sidebar_collapsed(window_w);
    let nav_w = if collapsed { COLLAPSED_W } else { EXPANDED_W };

    ctx.r
        .fill_rect(0.0, 0.0, nav_w, window_h, ctx.paint.sidebar);
    ctx.r.draw_line(
        nav_w - 0.5,
        0.0,
        nav_w - 0.5,
        window_h,
        1.0,
        ctx.paint.divider,
    );

    // Top row: hamburger toggle + full-color Phone Link brand identity
    let menu_rect = RectF::new(10.0, 6.0, 36.0, 32.0);
    ctx.icon_button(
        menu_rect,
        &icons::MENU,
        &ui::t("Toggle navigation"),
        ButtonStyle::Ghost,
        Action::ToggleSidebar,
        false,
    );

    if !collapsed {
        ui::draw_phone_link_brand_icon(ctx.r, 52.0, 11.0, 22.0);
        ctx.r.draw_text(
            "Conduit",
            81.0,
            6.0,
            nav_w - 92.0,
            32.0,
            14.5,
            600,
            ctx.paint.text,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
    }

    // Command Palette search trigger (minimal ghost bar or pure icon when collapsed)
    let search_y = 48.0;
    if collapsed {
        ctx.icon_button(
            RectF::new(10.0, search_y, 36.0, 32.0),
            &icons::SEARCH,
            &format!("{} (Ctrl+K)", ui::t("Search")),
            ButtonStyle::Ghost,
            Action::OpenPalette,
            false,
        );
    } else {
        let sr = RectF::new(12.0, search_y, nav_w - 24.0, 32.0);
        let (hovered, pressed) = ctx.push_hit(sr, Action::OpenPalette);
        let bg = if pressed {
            ctx.paint.press_wash
        } else if hovered {
            ctx.paint.control_hover
        } else {
            ctx.paint.card_secondary
        };
        ctx.r.fill_rounded_rect(sr.x, sr.y, sr.w, sr.h, 6.0, bg);
        ctx.r
            .stroke_rounded_rect(sr.x, sr.y, sr.w, sr.h, 6.0, 1.0, ctx.paint.line);
        ctx.r.draw_icon(
            &icons::SEARCH,
            sr.x + 10.0,
            sr.y + 8.5,
            14.5,
            ctx.paint.faint,
        );
        ctx.r.draw_text(
            &ui::t("Search"),
            sr.x + 31.0,
            sr.y,
            sr.w - 76.0,
            sr.h,
            12.5,
            400,
            ctx.paint.faint,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        ctx.r.draw_text(
            "Ctrl+K",
            sr.x + sr.w - 46.0,
            sr.y,
            38.0,
            sr.h,
            10.5,
            500,
            ctx.paint.faint.alpha(0.75),
            TextAlign::Right,
            VAlign::Center,
            false,
        );
    }

    // Primary navigation items
    let mut y = 92.0;
    let notif_count = model.snap.notifications.len();
    let active_transfers = model
        .snap
        .transfers
        .iter()
        .filter(|tr| !tr.terminal)
        .count();
    for (page, icon) in MAIN_NAV {
        let badge = match page {
            Page::Notifications if notif_count > 0 => Some(notif_count),
            Page::Transfers if active_transfers > 0 => Some(active_transfers),
            _ => None,
        };
        draw_nav_item(ctx, model, *page, icon, y, nav_w, collapsed, badge);
        y += 38.0;
    }

    // Footer navigation + unboxed live connection indicator
    let footer_top = (window_h - 122.0).max(y + 16.0);
    ctx.r.draw_line(
        12.0,
        footer_top - 8.0,
        nav_w - 12.0,
        footer_top - 8.0,
        1.0,
        ctx.paint.divider,
    );
    let mut fy = footer_top;
    for (page, icon) in FOOTER_NAV {
        draw_nav_item(ctx, model, *page, icon, fy, nav_w, collapsed, None);
        fy += 38.0;
    }

    // Clean single-line live connection status (no card-in-card clutter)
    let linked = model.snap.connection.linked;
    let paused = model.snap.connection.paused;
    let dot_col = if paused {
        ctx.paint.amber
    } else if linked {
        ctx.paint.green
    } else {
        ctx.paint.faint
    };
    let status_y = (window_h - 32.0).max(fy + 6.0);
    if collapsed {
        let tip = if linked {
            let dev = if model.snap.connection.device.is_empty() {
                ui::t("Connected")
            } else {
                model.snap.connection.device.clone()
            };
            format!("{dev} · {}", ui::t("Connected"))
        } else {
            ui::t("Disconnected")
        };
        let sr = RectF::new(12.0, status_y - 4.0, 32.0, 26.0);
        let _ = ctx.push_hit_tip(sr, Action::Nav(Page::Pairing), tip);
        ui::draw_status_dot(ctx.r, nav_w * 0.5, status_y + 9.0, dot_col);
    } else {
        ui::draw_status_dot(ctx.r, 20.0, status_y + 9.0, dot_col);
        let label = if paused {
            ui::t("Paused")
        } else if linked {
            let dev = if model.snap.connection.device.is_empty() {
                ui::t("Connected")
            } else {
                model.snap.connection.device.clone()
            };
            if model.snap.connection.route.is_empty() {
                dev
            } else {
                format!("{dev} · {}", model.snap.connection.route.to_uppercase())
            }
        } else {
            ui::t("Disconnected")
        };
        ctx.r.draw_text(
            &label,
            31.0,
            status_y,
            nav_w - 42.0,
            18.0,
            11.5,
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
    }

    nav_w
}

#[allow(clippy::too_many_arguments)]
fn draw_nav_item(
    ctx: &mut DrawCtx<'_>,
    model: &Model,
    page: Page,
    icon: &Icon,
    y: f32,
    nav_w: f32,
    collapsed: bool,
    count: Option<usize>,
) {
    let active = model.page == page;
    let rect = RectF::new(8.0, y, nav_w - 16.0, 34.0);
    let label = ui::t(page.label());
    let (hovered, pressed) = if collapsed {
        ctx.push_hit_tip(rect, Action::Nav(page), label.clone())
    } else {
        ctx.push_hit(rect, Action::Nav(page))
    };

    if active || hovered || pressed {
        let bg = if pressed {
            ctx.paint.press_wash
        } else if active {
            ctx.paint.selected
        } else {
            ctx.paint.hover_wash
        };
        ctx.r
            .fill_rounded_rect(rect.x, rect.y, rect.w, rect.h, 6.0, bg);
    }

    if active {
        ctx.r.fill_rounded_rect(
            rect.x + 1.0,
            rect.y + 8.0,
            3.0,
            rect.h - 16.0,
            1.5,
            ctx.paint.accent,
        );
    }

    let icon_color = if active {
        ctx.paint.accent
    } else if hovered {
        ctx.paint.text
    } else {
        ctx.paint.subdued
    };

    if collapsed {
        ctx.r.draw_icon(
            icon,
            rect.x + (rect.w - 16.0) * 0.5,
            rect.y + (rect.h - 16.0) * 0.5,
            16.0,
            icon_color,
        );
        if count.is_some() {
            ctx.r
                .fill_circle(rect.x + rect.w - 9.0, rect.y + 9.0, 2.8, ctx.paint.accent);
        }
    } else {
        ctx.r.draw_icon(
            icon,
            rect.x + 12.0,
            rect.y + (rect.h - 16.0) * 0.5,
            16.0,
            icon_color,
        );
        let text_w = if count.is_some() {
            rect.w - 72.0
        } else {
            rect.w - 46.0
        };
        ctx.r.draw_text(
            &label,
            rect.x + 36.0,
            rect.y,
            text_w,
            rect.h,
            13.0,
            if active { 600 } else { 400 },
            if active || hovered {
                ctx.paint.text
            } else {
                ctx.paint.subdued
            },
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        if let Some(n) = count {
            let txt = if n > 99 {
                "99+".to_string()
            } else {
                n.to_string()
            };
            ctx.r.draw_text_exact(
                &txt,
                rect.x + rect.w - 38.0,
                rect.y,
                30.0,
                rect.h,
                11.5,
                600,
                if active {
                    ctx.paint.accent
                } else {
                    ctx.paint.faint
                },
                TextAlign::Right,
                VAlign::Center,
            );
        }
    }
}
