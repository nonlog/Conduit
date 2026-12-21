//! Notifications page: Icon-only toolbar & row actions, grouped rows, one-click OTP chip, inline reply.

#![cfg(windows)]

use crate::bridge;
use crate::d2d::{TextAlign, VAlign};
use crate::icons;
use crate::model::{Action, ConfirmKind, FieldId, Model};
use crate::notification_time;
use crate::pages::DrawCtx;
use crate::ui::{self, ButtonStyle, RectF};
use std::collections::BTreeMap;

pub fn draw(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let start_y = y;
    let mut cur_y = y;

    // Clean single toolbar: Search + pure icon-only toggles (Group, Undo, Clear)
    let mut right_w = 32.0;
    if model.can_undo_notifications {
        right_w += 38.0;
    }
    if !model.snap.notifications.is_empty() {
        right_w += 38.0;
    }
    let search_w = (w - right_w - 10.0).max(140.0);
    ctx.text_box(
        RectF::new(x, cur_y, search_w, 32.0),
        FieldId::NotificationSearch,
        &model.notification_search,
        &ui::t("Search notifications..."),
    );
    let mut bx = x + search_w + 10.0;
    ctx.icon_button(
        RectF::new(bx, cur_y, 32.0, 32.0),
        &icons::LAYERS,
        &ui::t(if model.group_notifications_by_app {
            "Ungroup"
        } else {
            "Group by app"
        }),
        if model.group_notifications_by_app {
            ButtonStyle::AccentGhost
        } else {
            ButtonStyle::Standard
        },
        Action::ToggleGroupNotifications,
        false,
    );
    bx += 38.0;
    if model.can_undo_notifications {
        ctx.icon_button(
            RectF::new(bx, cur_y, 32.0, 32.0),
            &icons::ROTATE_CCW,
            &ui::t("Undo"),
            ButtonStyle::Standard,
            Action::UndoNotifications,
            false,
        );
        bx += 38.0;
    }
    if !model.snap.notifications.is_empty() {
        ctx.icon_button(
            RectF::new(bx, cur_y, 32.0, 32.0),
            &icons::TRASH,
            &ui::t("Clear"),
            ButtonStyle::DangerGhost,
            Action::RequestConfirm(ConfirmKind::ClearNotifications),
            false,
        );
    }
    cur_y += 44.0;

    let q = model.notification_search.value.trim().to_lowercase();
    let filtered: Vec<&bridge::Notification> = model
        .snap
        .notifications
        .iter()
        .filter(|n| {
            q.is_empty()
                || n.app.to_lowercase().contains(&q)
                || n.title.to_lowercase().contains(&q)
                || n.body.to_lowercase().contains(&q)
        })
        .collect();

    if filtered.is_empty() {
        ui::draw_empty_state(
            ctx.r,
            &ctx.paint,
            RectF::new(x, cur_y, w, 160.0),
            &icons::BELL,
            &ui::t("No notifications"),
            &ui::t("Phone notifications will mirror here in real time."),
        );
        return (cur_y - start_y) + 172.0;
    }

    if model.group_notifications_by_app {
        let mut groups: BTreeMap<String, Vec<&bridge::Notification>> = BTreeMap::new();
        for n in filtered {
            let key = if n.app.is_empty() {
                n.package.clone()
            } else {
                n.app.clone()
            };
            groups.entry(key).or_default().push(n);
        }
        for (app_name, list) in groups {
            let collapsed = model.collapsed_notification_apps.contains(&app_name);
            let hdr = RectF::new(x, cur_y, w, 30.0);
            let (hov, _) =
                ctx.push_hit(hdr, Action::ToggleNotificationAppCollapse(app_name.clone()));
            if hov {
                ctx.r
                    .fill_rounded_rect(hdr.x, hdr.y, hdr.w, hdr.h, 6.0, ctx.paint.hover_wash);
            }
            let label = format!("{app_name} · {}", list.len());
            ctx.r.draw_text(
                &label,
                x + 8.0,
                cur_y,
                w - 40.0,
                30.0,
                12.0,
                600,
                ctx.paint.subdued,
                TextAlign::Left,
                VAlign::Center,
                false,
            );
            ctx.r.draw_icon(
                &icons::CHEVRON_RIGHT,
                x + w - 24.0,
                cur_y + 8.0,
                14.0,
                ctx.paint.faint,
            );
            cur_y += 34.0;
            if !collapsed {
                cur_y += draw_notification_group_surface(ctx, model, &list, x, cur_y, w) + 12.0;
            }
        }
    } else {
        cur_y += draw_notification_group_surface(ctx, model, &filtered, x, cur_y, w) + 12.0;
    }

    cur_y - start_y
}

fn measure_notif_row(
    ctx: &mut DrawCtx<'_>,
    model: &Model,
    n: &bridge::Notification,
    w: f32,
) -> f32 {
    let expanded = model.expanded_notification.as_deref() == Some(n.id.as_str());
    let replying = model.replying_notification.as_deref() == Some(n.key.as_str());
    let body_w = (w - 178.0).max(120.0);
    let (_, body_h) = if expanded && !n.body.is_empty() {
        ctx.r.measure_text(&n.body, body_w, 12.5, 400, true)
    } else {
        (0.0, 18.0)
    };
    56.0 + body_h.clamp(18.0, 120.0) + if replying { 42.0 } else { 0.0 }
}

fn draw_notification_group_surface(
    ctx: &mut DrawCtx<'_>,
    model: &Model,
    list: &[&bridge::Notification],
    x: f32,
    y: f32,
    w: f32,
) -> f32 {
    let heights: Vec<f32> = list
        .iter()
        .map(|n| measure_notif_row(ctx, model, n, w))
        .collect();
    let total_h: f32 = heights.iter().sum();
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, y, w, total_h));

    let mut ry = y;
    for (idx, (n, row_h)) in list.iter().zip(heights.into_iter()).enumerate() {
        if idx > 0 {
            ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, ry, w - 32.0);
        }
        draw_notification_row(ctx, model, n, x, ry, w, row_h);
        ry += row_h;
    }
    total_h
}

fn draw_notification_row(
    ctx: &mut DrawCtx<'_>,
    model: &Model,
    n: &bridge::Notification,
    x: f32,
    y: f32,
    w: f32,
    row_h: f32,
) {
    let expanded = model.expanded_notification.as_deref() == Some(n.id.as_str());
    let replying = model.replying_notification.as_deref() == Some(n.key.as_str());
    let otp = bridge::extract_otp_code(&n.title, &n.body);

    // App icon
    let icon_key = format!("notif:{}", n.package);
    let ix = x + 16.0;
    let iy = y + 14.0;
    if !ctx
        .r
        .draw_image_rounded(&icon_key, ix, iy, 34.0, 34.0, 8.0, true, false)
    {
        ctx.r
            .fill_rounded_rect(ix, iy, 34.0, 34.0, 8.0, ctx.paint.card_secondary);
        ctx.r
            .draw_icon(&icons::BELL, ix + 9.0, iy + 9.0, 16.0, ctx.paint.subdued);
    }

    let tx = x + 62.0;
    let actions_w = 104.0;
    let text_w = (w - 62.0 - actions_w - 14.0).max(100.0);

    // Click text body to expand/collapse
    let body_hit = RectF::new(
        tx,
        y + 6.0,
        text_w,
        row_h - if replying { 48.0 } else { 12.0 },
    );
    let _ = ctx.push_hit(body_hit, Action::ToggleExpandNotification(n.id.clone()));

    // Line 1: App · Time + interactive OTP code chip (only when real OTP exists)
    let ts = if n.timestamp_ms > 0 {
        notification_time::format(n.timestamp_ms).time
    } else {
        String::new()
    };
    let meta = if ts.is_empty() {
        n.app.clone()
    } else {
        format!("{} · {ts}", n.app)
    };
    let (mw, _) = ctx.r.measure_text(&meta, text_w, 11.5, 500, false);
    let meta_max = if otp.is_some() {
        (text_w - 92.0).max(60.0)
    } else {
        text_w
    };
    let meta_draw_w = (mw + 4.0).min(meta_max);
    ctx.r.draw_text(
        &meta,
        tx,
        y + 11.0,
        meta_draw_w,
        17.0,
        11.5,
        500,
        ctx.paint.faint,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    if let Some(code) = otp {
        let chip_x = tx + meta_draw_w + 8.0;
        let chip_w = ui::draw_badge(
            ctx.r,
            chip_x,
            y + 9.0,
            20.0,
            &code,
            ctx.paint.accent,
            ctx.paint.accent_subtle,
        );
        let _ = ctx.push_hit_tip(
            RectF::new(chip_x, y + 9.0, chip_w, 20.0),
            Action::CopyOtp(code),
            ui::t("Copy code"),
        );
    }

    // Line 2: Title
    let title = if n.title.is_empty() { &n.app } else { &n.title };
    ctx.r.draw_text(
        title,
        tx,
        y + 30.0,
        text_w,
        19.0,
        13.5,
        600,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );

    // Line 3: Message body
    if !n.body.is_empty() {
        let body_h = (row_h - 54.0 - if replying { 42.0 } else { 0.0 }).max(18.0);
        ctx.r.draw_text(
            &n.body,
            tx,
            y + 50.0,
            text_w,
            body_h,
            12.5,
            400,
            ctx.paint.subdued,
            TextAlign::Left,
            if expanded {
                VAlign::Top
            } else {
                VAlign::Center
            },
            expanded,
        );
    }

    // Right pure icon-only action rail (Reply, Mute App, Dismiss)
    let ay = y + 14.0;
    let mut ax = x + w - 108.0;
    ctx.icon_button(
        RectF::new(ax, ay, 30.0, 30.0),
        &icons::MESSAGE_SQUARE,
        &ui::t("Reply"),
        if replying {
            ButtonStyle::AccentGhost
        } else {
            ButtonStyle::Ghost
        },
        Action::StartReplyNotification(n.key.clone()),
        n.key.is_empty(),
    );
    ax += 33.0;
    ctx.icon_button(
        RectF::new(ax, ay, 30.0, 30.0),
        &icons::BELL_OFF,
        &ui::t("Mute app"),
        ButtonStyle::Ghost,
        Action::MuteNotificationApp(n.package.clone(), true),
        n.package.is_empty(),
    );
    ax += 33.0;
    ctx.icon_button(
        RectF::new(ax, ay, 30.0, 30.0),
        &icons::CLOSE,
        &ui::t("Dismiss"),
        ButtonStyle::DangerGhost,
        Action::DismissNotification(n.id.clone()),
        false,
    );

    // Inline reply composer (with pure icon-only Accent Send button)
    if replying {
        let ry = y + row_h - 40.0;
        let input_w = (w - 62.0 - 54.0).max(120.0);
        ctx.text_box(
            RectF::new(tx, ry, input_w, 30.0),
            FieldId::NotifReply,
            &model.notif_reply_input,
            &ui::t("Type a reply..."),
        );
        ctx.icon_button(
            RectF::new(tx + input_w + 6.0, ry, 32.0, 30.0),
            &icons::SEND,
            &ui::t("Send reply"),
            ButtonStyle::Accent,
            Action::SendNotificationReply(n.key.clone()),
            model.notif_reply_input.value.trim().is_empty(),
        );
    }
}
