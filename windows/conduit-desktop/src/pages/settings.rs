//! Settings page: grouped Windows 11 Fluent 2 surfaces, clean ToggleSwitch,
//! quiet transparency slider, icon-only action buttons, and zero-pill diagnostics.

#![cfg(windows)]

use crate::d2d::{TextAlign, VAlign};
use crate::icons;
use crate::model::{Action, FieldId, Model};
use crate::pages::DrawCtx;
use crate::ui::{self, ButtonStyle, RectF};
use crate::window_material::Material;

pub fn draw(ctx: &mut DrawCtx<'_>, model: &Model, x: f32, y: f32, w: f32) -> f32 {
    let start_y = y;
    let mut cur_y = y;

    // Sticky dirty action bar with pure icon-only Reset & Save controls.
    if model.settings_dirty {
        let bh = 46.0;
        ctx.r
            .fill_rounded_rect(x, cur_y, w, bh, 8.0, ctx.paint.accent_subtle);
        ctx.r
            .stroke_rounded_rect(x, cur_y, w, bh, 8.0, 1.0, ctx.paint.accent.alpha(0.38));
        ctx.r.draw_icon(
            &icons::INFO,
            x + 14.0,
            cur_y + (bh - 15.0) * 0.5,
            15.0,
            ctx.paint.accent,
        );
        ctx.r.draw_text(
            &ui::t("You have unsaved settings changes"),
            x + 38.0,
            cur_y,
            (w - 130.0).max(120.0),
            bh,
            12.5,
            600,
            ctx.paint.text,
            TextAlign::Left,
            VAlign::Center,
            false,
        );
        ctx.icon_button(
            RectF::new(x + w - 84.0, cur_y + 7.0, 32.0, 32.0),
            &icons::ROTATE_CCW,
            &ui::t("Reset"),
            ButtonStyle::Standard,
            Action::ResetSettings,
            false,
        );
        ctx.icon_button(
            RectF::new(x + w - 46.0, cur_y + 7.0, 32.0, 32.0),
            &icons::CHECK,
            &ui::t("Save"),
            ButtonStyle::Accent,
            Action::SaveSettings,
            false,
        );
        cur_y += bh + 16.0;
    }

    // 1. Personalization & Appearance (single grouped surface with 4 rows)
    ui::draw_section_label(
        ctx.r,
        &ctx.paint,
        x,
        cur_y,
        w,
        &ui::t("Appearance & material"),
    );
    cur_y += 24.0;

    let app_row_h = 58.0;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, app_row_h * 4.0));

    // Row 1: App theme
    let r1 = cur_y;
    ctx.r.draw_icon(
        &icons::MONITOR,
        x + 16.0,
        r1 + 21.0,
        16.0,
        ctx.paint.subdued,
    );
    ui::draw_settings_row_text(
        ctx.r,
        &ctx.paint,
        x + 46.0,
        r1,
        (w - 290.0).max(100.0),
        app_row_h,
        &ui::t("App theme"),
        &ui::t("Follow Windows 11 system theme or pick Light / Dark"),
    );
    let theme_items = [
        (
            ui::t("System"),
            model.appearance == "system",
            Action::SetTheme("system".into()),
        ),
        (
            ui::t("Dark"),
            model.appearance == "dark",
            Action::SetTheme("dark".into()),
        ),
        (
            ui::t("Light"),
            model.appearance == "light",
            Action::SetTheme("light".into()),
        ),
    ];
    let theme_refs: Vec<(&str, bool, Action)> = theme_items
        .iter()
        .map(|(l, a, act)| (l.as_str(), *a, act.clone()))
        .collect();
    ctx.segmented_right(x + w - 16.0, r1 + 13.0, 32.0, &theme_refs);

    // Row 2: Window material
    let r2 = cur_y + app_row_h;
    ui::draw_row_divider(ctx.r, &ctx.paint, x + 46.0, r2, w - 62.0);
    ctx.r
        .draw_icon(&icons::LAYERS, x + 16.0, r2 + 21.0, 16.0, ctx.paint.subdued);
    ui::draw_settings_row_text(
        ctx.r,
        &ctx.paint,
        x + 46.0,
        r2,
        (w - 290.0).max(100.0),
        app_row_h,
        &ui::t("Window material"),
        &ui::t("Native DWM Acrylic, Mica, or opaque Solid backdrop"),
    );
    let mat_items = [
        (
            ui::t("Acrylic"),
            model.material == Material::Acrylic,
            Action::SetMaterial(Material::Acrylic),
        ),
        (
            ui::t("Mica"),
            model.material == Material::Mica,
            Action::SetMaterial(Material::Mica),
        ),
        (
            ui::t("Solid"),
            model.material == Material::Solid,
            Action::SetMaterial(Material::Solid),
        ),
    ];
    let mat_refs: Vec<(&str, bool, Action)> = mat_items
        .iter()
        .map(|(l, a, act)| (l.as_str(), *a, act.clone()))
        .collect();
    ctx.segmented_right(x + w - 16.0, r2 + 13.0, 32.0, &mat_refs);

    // Row 3: Backdrop transparency slider
    let r3 = cur_y + app_row_h * 2.0;
    ui::draw_row_divider(ctx.r, &ctx.paint, x + 46.0, r3, w - 62.0);
    ctx.r.draw_icon(
        &icons::SETTINGS,
        x + 16.0,
        r3 + 21.0,
        16.0,
        ctx.paint.subdued,
    );
    ui::draw_settings_row_text(
        ctx.r,
        &ctx.paint,
        x + 46.0,
        r3,
        (w - 280.0).max(100.0),
        app_row_h,
        &ui::t("Backdrop transparency"),
        &ui::t("Drag slider to tune glass tint"),
    );
    let slider_rect = RectF::new(x + w - 224.0, r3 + 15.0, 164.0, 28.0);
    *ctx.slider_rect = Some(slider_rect);
    ui::draw_slider(
        ctx.r,
        &ctx.paint,
        slider_rect,
        f32::from(model.transparency.min(100)) / 100.0,
        ctx.slider_hovered,
        ctx.slider_dragging,
    );
    ctx.r.draw_text(
        &format!("{}%", model.transparency),
        x + w - 54.0,
        r3 + 15.0,
        38.0,
        28.0,
        12.0,
        600,
        ctx.paint.subdued,
        TextAlign::Right,
        VAlign::Center,
        false,
    );

    // Row 4: Language
    let r4 = cur_y + app_row_h * 3.0;
    ui::draw_row_divider(ctx.r, &ctx.paint, x + 46.0, r4, w - 62.0);
    ctx.r
        .draw_icon(&icons::INFO, x + 16.0, r4 + 21.0, 16.0, ctx.paint.subdued);
    ui::draw_settings_row_text(
        ctx.r,
        &ctx.paint,
        x + 46.0,
        r4,
        (w - 290.0).max(100.0),
        app_row_h,
        &ui::t("Language"),
        &ui::t("Display language for Conduit desktop"),
    );
    let lang_items = [
        (
            ui::t("System"),
            model.language == "system",
            Action::SetLanguage("system".into()),
        ),
        (
            "English".to_owned(),
            model.language == "en",
            Action::SetLanguage("en".into()),
        ),
        (
            "简体中文".to_owned(),
            model.language == "zh",
            Action::SetLanguage("zh".into()),
        ),
    ];
    let lang_refs: Vec<(&str, bool, Action)> = lang_items
        .iter()
        .map(|(l, a, act)| (l.as_str(), *a, act.clone()))
        .collect();
    ctx.segmented_right(x + w - 16.0, r4 + 13.0, 32.0, &lang_refs);

    cur_y += app_row_h * 4.0 + 22.0;

    // 2. Windows Integration & Sync toggles (single grouped surface)
    ui::draw_section_label(
        ctx.r,
        &ctx.paint,
        x,
        cur_y,
        w,
        &ui::t("Behavior & Windows integration"),
    );
    cur_y += 24.0;

    let toggles: [(&icons::Icon, &str, &str, bool, Action); 7] = [
        (
            &icons::POWER,
            "Launch on sign-in",
            "Start Conduit background daemon automatically when Windows starts",
            model.autostart,
            Action::ToggleAutostart,
        ),
        (
            &icons::SEND,
            "Explorer context menu",
            "Show Send with Conduit when right-clicking files in File Explorer",
            model.explorer,
            Action::ToggleExplorer,
        ),
        (
            &icons::MONITOR,
            "System tray resident",
            "Keep Conduit icon in the Windows notification area",
            model.tray_icon,
            Action::ToggleTrayIcon,
        ),
        (
            &icons::LOCK,
            "Auto-copy OTP codes",
            "Automatically copy incoming verification codes from phone notifications",
            model.auto_copy_otp,
            Action::ToggleAutoCopyOtp,
        ),
        (
            &icons::COPY,
            "Sync clipboard images & files",
            "Mirror copied screenshots and small files between PC and phone",
            model.clipboard_files,
            Action::ToggleClipboardFiles,
        ),
        (
            &icons::IMAGE,
            "Desktop image preview notifications",
            "Show a Conduit preview toast when another computer syncs an image to your clipboard",
            model.image_preview_toasts,
            Action::ToggleImagePreviewToasts,
        ),
        (
            &icons::WIFI,
            "LocalSend discovery",
            "Discover and send files to nearby LocalSend devices on LAN",
            model.localsend_enabled,
            Action::ToggleLocalSend,
        ),
    ];
    let tog_h = 56.0;
    let tog_count = toggles.len() as f32;
    ui::draw_grouped_surface(
        ctx.r,
        &ctx.paint,
        RectF::new(x, cur_y, w, tog_h * tog_count),
    );
    for (idx, (icon, title, sub, val, act)) in toggles.into_iter().enumerate() {
        let ry = cur_y + idx as f32 * tog_h;
        if idx > 0 {
            ui::draw_row_divider(ctx.r, &ctx.paint, x + 46.0, ry, w - 62.0);
        }
        ctx.r
            .draw_icon(icon, x + 16.0, ry + 20.0, 16.0, ctx.paint.subdued);
        ui::draw_settings_row_text(
            ctx.r,
            &ctx.paint,
            x + 46.0,
            ry,
            (w - 116.0).max(100.0),
            tog_h,
            &ui::t(title),
            &ui::t(sub),
        );
        ctx.toggle(x + w - 54.0, ry + 18.0, val, false, act);
    }
    cur_y += tog_h * tog_count + 22.0;

    // 3. Storage & History (single grouped surface)
    ui::draw_section_label(ctx.r, &ctx.paint, x, cur_y, w, &ui::t("Storage & history"));
    cur_y += 24.0;

    let dir_h = 78.0;
    let ret_h = 58.0;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, dir_h + ret_h));

    ctx.r.draw_text(
        &ui::t("Received files folder"),
        x + 16.0,
        cur_y + 10.0,
        w - 32.0,
        20.0,
        13.0,
        500,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    let dir_w = (w - 72.0).max(160.0);
    ctx.text_box(
        RectF::new(x + 16.0, cur_y + 36.0, dir_w, 32.0),
        FieldId::ReceiveDir,
        &model.receive_dir,
        &ui::t(r"Default Downloads\Conduit"),
    );
    ctx.icon_button(
        RectF::new(x + 24.0 + dir_w, cur_y + 36.0, 32.0, 32.0),
        &icons::FOLDER_OPEN,
        &ui::t("Browse"),
        ButtonStyle::Standard,
        Action::BrowseReceiveDir,
        false,
    );

    let ret_y = cur_y + dir_h;
    ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, ret_y, w - 32.0);
    ctx.r.draw_icon(
        &icons::BELL,
        x + 16.0,
        ret_y + 21.0,
        16.0,
        ctx.paint.subdued,
    );
    ui::draw_settings_row_text(
        ctx.r,
        &ctx.paint,
        x + 46.0,
        ret_y,
        (w - 156.0).max(100.0),
        ret_h,
        &ui::t("Notification retention (days)"),
        &ui::t("Number of days to retain notification history locally"),
    );
    ctx.text_box(
        RectF::new(x + w - 104.0, ret_y + 13.0, 88.0, 32.0),
        FieldId::NotificationRetention,
        &model.notification_retention,
        "30",
    );
    cur_y += dir_h + ret_h + 22.0;

    // 4. Network & Relay (single grouped surface)
    ui::draw_section_label(ctx.r, &ctx.paint, x, cur_y, w, &ui::t("Network & relay"));
    cur_y += 24.0;

    let net_row_h = 112.0;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, net_row_h * 2.0));

    // Relay row
    ctx.r.draw_text(
        &ui::t("Relay mode"),
        x + 16.0,
        cur_y + 14.0,
        (w - 280.0).max(100.0),
        22.0,
        13.0,
        500,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    let rm_items = [
        (
            ui::t("Auto"),
            model.relay_mode == "default",
            Action::SetRelayMode("default".into()),
        ),
        (
            ui::t("LAN only"),
            model.relay_mode == "off",
            Action::SetRelayMode("off".into()),
        ),
        (
            ui::t("Custom"),
            model.relay_mode == "custom",
            Action::SetRelayMode("custom".into()),
        ),
    ];
    let rm_refs: Vec<(&str, bool, Action)> = rm_items
        .iter()
        .map(|(l, a, act)| (l.as_str(), *a, act.clone()))
        .collect();
    ctx.segmented_right(x + w - 16.0, cur_y + 10.0, 30.0, &rm_refs);
    ctx.r.draw_text(
        &ui::t("Custom relay addresses (one per line or comma-separated)"),
        x + 16.0,
        cur_y + 44.0,
        w - 32.0,
        16.0,
        11.5,
        400,
        ctx.paint.subdued,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    ctx.text_box(
        RectF::new(x + 16.0, cur_y + 66.0, w - 32.0, 32.0),
        FieldId::Relays,
        &model.relays,
        &ui::t("relay.example.com:443"),
    );

    // Proxy row
    let px_y = cur_y + net_row_h;
    ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, px_y, w - 32.0);
    ctx.r.draw_text(
        &ui::t("Proxy mode"),
        x + 16.0,
        px_y + 14.0,
        (w - 280.0).max(100.0),
        22.0,
        13.0,
        500,
        ctx.paint.text,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    let pm_items = [
        (
            ui::t("System"),
            model.proxy_mode == "system",
            Action::SetProxyMode("system".into()),
        ),
        (
            ui::t("Direct"),
            model.proxy_mode == "direct",
            Action::SetProxyMode("direct".into()),
        ),
        (
            ui::t("Manual"),
            model.proxy_mode == "manual",
            Action::SetProxyMode("manual".into()),
        ),
    ];
    let pm_refs: Vec<(&str, bool, Action)> = pm_items
        .iter()
        .map(|(l, a, act)| (l.as_str(), *a, act.clone()))
        .collect();
    ctx.segmented_right(x + w - 16.0, px_y + 10.0, 30.0, &pm_refs);
    ctx.r.draw_text(
        &ui::t("Manual proxy URL (used when Proxy mode is Manual)"),
        x + 16.0,
        px_y + 44.0,
        w - 32.0,
        16.0,
        11.5,
        400,
        ctx.paint.subdued,
        TextAlign::Left,
        VAlign::Center,
        false,
    );
    ctx.text_box(
        RectF::new(x + 16.0, px_y + 66.0, w - 32.0, 32.0),
        FieldId::ManualProxy,
        &model.manual_proxy,
        &ui::t("http://127.0.0.1:7890"),
    );
    cur_y += net_row_h * 2.0 + 22.0;

    // 5. Diagnostics & Doctor (unified grouped surface, zero-pill status dots)
    ui::draw_section_label(ctx.r, &ctx.paint, x, cur_y, w, &ui::t("Diagnostics"));
    cur_y += 24.0;

    let doc_head_h = 58.0;
    let check_h = 54.0;
    let doc_total_h = doc_head_h + model.snap.doctor_checks.len() as f32 * check_h;
    ui::draw_grouped_surface(ctx.r, &ctx.paint, RectF::new(x, cur_y, w, doc_total_h));

    ctx.r.draw_icon(
        &icons::SHIELD,
        x + 16.0,
        cur_y + 21.0,
        16.0,
        ctx.paint.accent,
    );
    ui::draw_settings_row_text(
        ctx.r,
        &ctx.paint,
        x + 46.0,
        cur_y,
        (w - 110.0).max(100.0),
        doc_head_h,
        &ui::t("Connection & firewall doctor"),
        &ui::t("Inspect firewall ports, LAN reachability, ADB, and daemon health"),
    );
    ctx.icon_button(
        RectF::new(x + w - 48.0, cur_y + 13.0, 32.0, 32.0),
        &icons::REFRESH,
        &ui::t("Run doctor"),
        ButtonStyle::Standard,
        Action::RunDoctor,
        false,
    );

    for (idx, check) in model.snap.doctor_checks.iter().enumerate() {
        let cy = cur_y + doc_head_h + idx as f32 * check_h;
        ui::draw_row_divider(ctx.r, &ctx.paint, x + 16.0, cy, w - 32.0);
        let dot_col = match check.severity.as_str() {
            "ok" | "pass" => ctx.paint.green,
            "warn" | "warning" => ctx.paint.amber,
            "error" | "fail" => ctx.paint.danger,
            _ => ctx.paint.faint,
        };
        ui::draw_status_dot(ctx.r, x + 24.0, cy + check_h * 0.5, dot_col);
        let detail = if check.hint.is_empty() {
            check.detail.clone()
        } else {
            format!("{} · {}", check.detail, check.hint)
        };
        ui::draw_settings_row_text(
            ctx.r,
            &ctx.paint,
            x + 42.0,
            cy,
            w - 58.0,
            check_h,
            &check.title,
            &detail,
        );
    }
    cur_y += doc_total_h + 12.0;

    cur_y - start_y
}
