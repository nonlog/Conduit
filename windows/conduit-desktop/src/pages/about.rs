//! About page: Full-color Phone Link Fluent hero + clean grouped info & pure icon-only actions.

#![cfg(windows)]

use crate::d2d::{TextAlign, VAlign};
use crate::icons;
use crate::model::{Action, Model};
use crate::pages::DrawCtx;
use crate::ui::{self, ButtonStyle, RectF};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO_URL: &str = "https://github.com/LaoChen2019/Conduit";

pub fn draw(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let start_y = y;
    let mut cur_y = y;

    // 1. Minimalist Brand Hero (full-color Phone Link Fluent icon, zero pill clutter)
    let hero_h = 96.0;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, hero_h));
    ui::draw_phone_link_brand_icon(ctx.r, x + 22.0, cur_y + 26.0, 44.0);
    ctx.r.draw_text(
        "Conduit",
        x + 82.0,
        cur_y + 22.0,
        w - 110.0,
        26.0,
        19.0,
        600,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    let meta = format!("v{VERSION} · Win32 / Direct2D · Rust");
    ctx.r.draw_text(
        &meta,
        x + 82.0,
        cur_y + 50.0,
        w - 110.0,
        20.0,
        12.5,
        400,
        ctx.paint.subdued,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    cur_y += hero_h + 18.0;

    // 2. Unified grouped info & icon-only actions surface
    let row_h = 56.0;
    let rows_count = 4.0;
    let group_h = row_h * rows_count;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, group_h));

    // Row 1: Updates
    let upd = &model.snap.update_status;
    let upd_sub = if !upd.error.is_empty() {
        upd.error.clone()
    } else if upd.update_available {
        format!("{} v{}", ui::t("Update available:"), upd.latest_version)
    } else if !upd.latest_version.is_empty() {
        format!("{} (v{})", ui::t("You are up to date"), upd.latest_version)
    } else {
        format!("{} v{VERSION}", ui::t("Installed version"))
    };
    ui::draw_settings_row_text(
        ctx.r,
        &ctx.paint,
        x + 18.0,
        cur_y,
        (w - 112.0).max(80.0),
        row_h,
        &ui::t("Updates"),
        &upd_sub,
    );
    if upd.update_available && !upd.release_url.is_empty() {
        ctx.icon_button(
            RectF::new(x + w - 82.0, cur_y + 13.0, 30.0, 30.0),
            &icons::EXTERNAL_LINK,
            &ui::t("Open release page"),
            ButtonStyle::Accent,
            Action::OpenExternal(upd.release_url.clone()),
            false,
        );
    }
    ctx.icon_button(
        RectF::new(x + w - 46.0, cur_y + 13.0, 30.0, 30.0),
        &icons::REFRESH,
        &ui::t("Check updates"),
        ButtonStyle::Ghost,
        Action::CheckUpdates,
        false,
    );

    // Row 2: Local folders (Received + Data dir)
    let r2 = cur_y + row_h;
    ui::draw_row_divider(ctx.r, &ctx.paint, x + 18.0, r2, w - 36.0);
    ui::draw_settings_row_text(
        ctx.r,
        &ctx.paint,
        x + 18.0,
        r2,
        (w - 112.0).max(80.0),
        row_h,
        &ui::t("Local folders"),
        &ui::t("Open received files or Conduit configuration data directory"),
    );
    ctx.icon_button(
        RectF::new(x + w - 82.0, r2 + 13.0, 30.0, 30.0),
        &icons::FOLDER_OPEN,
        &ui::t("Open received"),
        ButtonStyle::Ghost,
        Action::OpenReceivedFolder,
        false,
    );
    ctx.icon_button(
        RectF::new(x + w - 46.0, r2 + 13.0, 30.0, 30.0),
        &icons::FOLDER,
        &ui::t("Data directory"),
        ButtonStyle::Ghost,
        Action::OpenDataFolder,
        false,
    );

    // Row 3: Diagnostics & daemon refresh
    let r3 = cur_y + row_h * 2.0;
    ui::draw_row_divider(ctx.r, &ctx.paint, x + 18.0, r3, w - 36.0);
    let diag_sub = if model.snap.doctor_checks.is_empty() {
        ui::t("Run local connection & daemon diagnostics")
    } else {
        let ok_cnt = model
            .snap
            .doctor_checks
            .iter()
            .filter(|d| d.severity == "ok" || d.severity == "pass")
            .count();
        format!(
            "{ok_cnt}/{} {}",
            model.snap.doctor_checks.len(),
            ui::t("checks passed")
        )
    };
    ui::draw_settings_row_text(
        ctx.r,
        &ctx.paint,
        x + 18.0,
        r3,
        (w - 112.0).max(80.0),
        row_h,
        &ui::t("Diagnostics"),
        &diag_sub,
    );
    ctx.icon_button(
        RectF::new(x + w - 82.0, r3 + 13.0, 30.0, 30.0),
        &icons::ALERT_CIRCLE,
        &ui::t("Run diagnostics"),
        if model.doctor_open {
            ButtonStyle::AccentGhost
        } else {
            ButtonStyle::Ghost
        },
        Action::RunDoctor,
        false,
    );
    ctx.icon_button(
        RectF::new(x + w - 46.0, r3 + 13.0, 30.0, 30.0),
        &icons::REFRESH,
        &ui::t("Refresh"),
        ButtonStyle::Ghost,
        Action::RefreshSnapshot,
        false,
    );

    // Row 4: Source code
    let r4 = cur_y + row_h * 3.0;
    ui::draw_row_divider(ctx.r, &ctx.paint, x + 18.0, r4, w - 36.0);
    ui::draw_settings_row_text(
        ctx.r,
        &ctx.paint,
        x + 18.0,
        r4,
        (w - 80.0).max(80.0),
        row_h,
        "GitHub",
        REPO_URL,
    );
    ctx.icon_button(
        RectF::new(x + w - 46.0, r4 + 13.0, 30.0, 30.0),
        &icons::EXTERNAL_LINK,
        &ui::t("Open GitHub"),
        ButtonStyle::Ghost,
        Action::OpenExternal(REPO_URL.to_string()),
        false,
    );

    cur_y += group_h + 16.0;

    // Expanded diagnostics checklist (only when doctor_open & results exist)
    if model.doctor_open && !model.snap.doctor_checks.is_empty() {
        let dh = model.snap.doctor_checks.len() as f32 * 52.0;
        ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, dh));
        for (idx, item) in model.snap.doctor_checks.iter().enumerate() {
            let dy = cur_y + idx as f32 * 52.0;
            if idx > 0 {
                ui::draw_row_divider(ctx.r, &ctx.paint, x + 18.0, dy, w - 36.0);
            }
            let dot = match item.severity.as_str() {
                "ok" => ctx.paint.green,
                "warn" => ctx.paint.amber,
                _ => ctx.paint.danger,
            };
            ui::draw_status_dot(ctx.r, x + 22.0, dy + 26.0, dot);
            ui::draw_settings_row_text(
                ctx.r,
                &ctx.paint,
                x + 36.0,
                dy,
                w - 54.0,
                52.0,
                &item.title,
                &item.detail,
            );
        }
        cur_y += dh + 12.0;
    }

    cur_y - start_y
}
