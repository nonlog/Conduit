fn run_interactive_qa_audit(state: &mut AppState) -> Result<String, String> {
    use crate::model::ConfirmKind;
    let mut failures: Vec<String> = Vec::new();
    let mut total_hits_checked: usize = 0;
    let mut total_frames: usize = 0;
    let mut trimmed_set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    let scenes = [
        "overview",
        "transfers",
        "notifications",
        "links",
        "clipboard",
        "extensions",
        "pairing",
        "settings",
        "about",
        "palette",
        "offline",
    ];
    let langs = [("en", i18n::Lang::En), ("zh", i18n::Lang::Zh)];
    let themes = ["light", "dark"];

    state.renderer.audit_overflows = Some(Vec::new());
    state.renderer.audit_trimmed = Some(Vec::new());

    for (lang_code, lang_enum) in langs {
        state.model.language = lang_code.to_string();
        state.model.lang = lang_enum;
        i18n::set_active_lang(lang_enum);

        for theme_name in themes {
            state.model.appearance = theme_name.to_string();
            for scene in scenes {
                state.model.apply_qa_scene(scene);
                state.model.sidebar_collapsed = Some(false);
                state.mouse_pos = None;
                state.hovered_hit = None;
                state.pressed_hit = None;
                state.slider_hovered = false;
                state.scrollbar_hovered = false;

                if let Some(t) = state.renderer.audit_trimmed.as_mut() {
                    t.clear();
                }
                state.render_frame()?;
                total_frames += 1;
                if theme_name == "light" {
                    if let Some(t) = state.renderer.audit_trimmed.as_mut() {
                        for item in t.drain(..) {
                            trimmed_set.insert(format!("[{scene}/{lang_code}] {item}"));
                        }
                    }
                }
                if state.last_hovered_draw_count != 0 || state.last_tooltip_drawn.is_some() {
                    failures.push(format!(
                        "{scene}/{lang_code}/{theme_name}: idle frame had hover={} tip={:?}",
                        state.last_hovered_draw_count, state.last_tooltip_drawn
                    ));
                }

                let modal = state.model.palette_open || state.model.confirm.is_some();
                if !modal {
                    let blank_x = sidebar::EXPANDED_W + 6.0;
                    let blank_y = CAPTION_HEIGHT + 6.0;
                    state.mouse_pos = Some((blank_x, blank_y));
                    state.sync_hover_from_mouse();
                    state.render_frame()?;
                    total_frames += 1;
                    if state.hovered_hit.is_some()
                        || state.last_hovered_draw_count != 0
                        || state.last_tooltip_drawn.is_some()
                    {
                        failures.push(format!(
                            "{scene}/{lang_code}/{theme_name}: blank area ({blank_x},{blank_y}) highlighted hit={:?} count={} tip={:?}",
                            state.hovered_hit, state.last_hovered_draw_count, state.last_tooltip_drawn
                        ));
                    }
                }

                let snapshot_hits: Vec<(usize, RectF, Option<RectF>)> = state
                    .hits
                    .iter()
                    .enumerate()
                    .map(|(i, h)| (i, h.rect, h.clip))
                    .collect();
                for (idx, rect, clip) in snapshot_hits {
                    let cx = rect.x + rect.w * 0.5;
                    let cy = rect.y + rect.h * 0.5;
                    if clip.is_some_and(|c| !c.contains(cx, cy)) {
                        continue;
                    }
                    state.mouse_pos = Some((cx, cy));
                    state.sync_hover_from_mouse();
                    let resolved_idx = state.hovered_hit;
                    let resolved_expected_tip = resolved_idx
                        .and_then(|i| state.hits.get(i))
                        .and_then(|h| h.tooltip.clone());
                    let resolved_expected_rect =
                        resolved_idx.and_then(|i| state.hits.get(i)).map(|h| h.rect);
                    state.render_frame()?;
                    total_frames += 1;
                    total_hits_checked += 1;

                    if state.last_hovered_draw_count > 1 {
                        failures.push(format!(
                            "{scene}/{lang_code}/{theme_name}: hover at ({cx:.1},{cy:.1}) idx={idx} highlighted {} widgets",
                            state.last_hovered_draw_count
                        ));
                    }
                    if !modal {
                        match (&resolved_expected_tip, &state.last_tooltip_drawn) {
                            (None, Some((.., drawn))) => {
                                failures.push(format!(
                                    "{scene}/{lang_code}/{theme_name}: non-tooltip widget idx={idx} popped spurious tooltip {drawn}"
                                ));
                            }
                            (Some(exp), Some((drawn_rect, drawn_tip))) => {
                                if exp != drawn_tip || resolved_expected_rect != Some(*drawn_rect) {
                                    failures.push(format!(
                                        "{scene}/{lang_code}/{theme_name}: tooltip mismatch exp={exp} got={drawn_tip}"
                                    ));
                                }
                            }
                            (Some(exp), None) => {
                                failures.push(format!(
                                    "{scene}/{lang_code}/{theme_name}: tooltip {exp} failed to render for idx={idx}"
                                ));
                            }
                            (None, None) => {}
                        }
                    }
                }
            }
        }

        state.model.appearance = "light".to_string();
        state.model.apply_qa_scene("overview");
        state.mouse_pos = None;
        state.hovered_hit = None;
        state.render_frame()?;
        let nav_notif_hits: Vec<(usize, RectF, Option<String>)> = state
            .hits
            .iter()
            .enumerate()
            .filter(|(idx, h)| *idx < usize::MAX && h.action == Action::Nav(Page::Notifications))
            .map(|(i, h)| (i, h.rect, h.tooltip.clone()))
            .collect();
        if nav_notif_hits.len() < 3 {
            failures.push(format!(
                "overview/{lang_code}: expected >=3 Nav(Notifications) hits, found {}",
                nav_notif_hits.len()
            ));
        }
        for (idx, rect, tip) in &nav_notif_hits {
            let cx = rect.x + rect.w * 0.5;
            let cy = rect.y + rect.h * 0.5;
            state.mouse_pos = Some((cx, cy));
            state.sync_hover_from_mouse();
            state.render_frame()?;
            total_frames += 1;
            if state.last_hovered_draw_count != 1 {
                failures.push(format!(
                    "overview/{lang_code}: Nav(Notifications) idx={idx} highlighted {} widgets instead of 1",
                    state.last_hovered_draw_count
                ));
            }
            if tip.is_none() && state.last_tooltip_drawn.is_some() {
                failures.push(format!(
                    "overview/{lang_code}: Nav(Notifications) idx={idx} drew spurious tooltip {:?}",
                    state.last_tooltip_drawn
                ));
            }
        }
    }

    // Scrolled viewport hit clipping test
    state.model.apply_qa_scene("settings");
    state.model.scroll_y = 200.0;
    state.mouse_pos = None;
    state.hovered_hit = None;
    state.render_frame()?;
    total_frames += 1;
    for (idx, hit) in state.hits.iter().enumerate() {
        if hit.clip.is_some() && hit.rect.y + hit.rect.h < CAPTION_HEIGHT {
            let cx = hit.rect.x + hit.rect.w * 0.5;
            let cy = hit.rect.y + hit.rect.h * 0.5;
            if hit.contains(cx, cy) {
                failures.push(format!(
                    "settings/scroll: clipped hit idx={idx} above viewport still hit"
                ));
            }
        }
    }

    // Modal scrim blocking test
    state.model.apply_qa_scene("overview");
    state.model.confirm = Some(ConfirmKind::ClearNotifications);
    state.mouse_pos = None;
    state.hovered_hit = None;
    state.render_frame()?;
    total_frames += 1;
    let bg_hit = state.hit_test(80.0, 140.0);
    let bg_act = bg_hit
        .and_then(|i| state.hits.get(i))
        .map(|h| h.action.clone());
    if bg_act != Some(Action::ConfirmCancel) {
        failures.push(format!(
            "confirm/modal: background sidebar click leaked through scrim: got {bg_act:?}"
        ));
    }

    // Collapsed sidebar tooltip test
    state.model.apply_qa_scene("overview");
    state.model.sidebar_collapsed = Some(true);
    state.mouse_pos = None;
    state.hovered_hit = None;
    state.render_frame()?;
    total_frames += 1;
    let collapsed_nav = state
        .hits
        .iter()
        .find(|h| h.action == Action::Nav(Page::Notifications) && h.rect.x < 56.0)
        .map(|h| (h.rect, h.tooltip.clone()));
    if let Some((rect, tip)) = collapsed_nav {
        if tip.is_none() {
            failures.push("collapsed sidebar nav missing tooltip".into());
        }
        state.mouse_pos = Some((rect.x + rect.w * 0.5, rect.y + rect.h * 0.5));
        state.sync_hover_from_mouse();
        state.render_frame()?;
        total_frames += 1;
        if state.last_hovered_draw_count != 1 || state.last_tooltip_drawn.is_none() {
            failures.push("collapsed sidebar hover/tooltip failed".into());
        }
    }

    // Narrow window 840x620 audit
    let orig_w = state.width_px;
    let orig_h = state.height_px;
    state.width_px = 840;
    state.height_px = 620;
    for (lang_code, lang_enum) in langs {
        state.model.language = lang_code.to_string();
        state.model.lang = lang_enum;
        i18n::set_active_lang(lang_enum);
        state.model.appearance = "light".to_string();
        for scene in scenes {
            state.model.apply_qa_scene(scene);
            state.model.sidebar_collapsed = None;
            state.mouse_pos = None;
            state.hovered_hit = None;
            if let Some(t) = state.renderer.audit_trimmed.as_mut() {
                t.clear();
            }
            state.render_frame()?;
            total_frames += 1;
            if let Some(t) = state.renderer.audit_trimmed.as_mut() {
                for item in t.drain(..) {
                    trimmed_set.insert(format!("[narrow/{scene}/{lang_code}] {item}"));
                }
            }
        }
    }
    state.width_px = orig_w;
    state.height_px = orig_h;

    // Interactive state transition checks
    let hwnd_raw = state.hwnd as isize;
    let tx = state.tx.clone();
    state.model.apply_qa_scene("overview");
    state.model.sidebar_collapsed = Some(false);
    actions::dispatch(
        &mut state.model,
        Action::Nav(Page::Transfers),
        hwnd_raw,
        &tx,
    );
    if state.model.page != Page::Transfers {
        failures.push("nav dispatch to Transfers failed".into());
    }
    actions::dispatch(&mut state.model, Action::ToggleSidebar, hwnd_raw, &tx);
    if state.model.sidebar_collapsed != Some(true) {
        failures.push("ToggleSidebar failed".into());
    }
    actions::dispatch(&mut state.model, Action::OpenPalette, hwnd_raw, &tx);
    if !state.model.palette_open || state.model.focused != Some(FieldId::PaletteQuery) {
        failures.push("OpenPalette failed".into());
    }
    state.handle_char(b's' as u32);
    state.handle_char(b'e' as u32);
    if state.model.palette_query.value != "se" {
        failures.push(format!(
            "palette typing failed: {}",
            state.model.palette_query.value
        ));
    }
    state.handle_keydown(VK_ESCAPE);
    if state.model.palette_open {
        failures.push("Escape failed to close palette".into());
    }
    state.model.confirm = Some(ConfirmKind::ClearNotifications);
    state.handle_keydown(VK_ESCAPE);
    if state.model.confirm.is_some() {
        failures.push("Escape failed to cancel confirm modal".into());
    }

    if let Some(overflows) = state.renderer.audit_overflows.take() {
        for ov in overflows {
            failures.push(ov);
        }
    }
    let _ = state.renderer.audit_trimmed.take();

    let nl = char::from(10);
    if failures.is_empty() {
        let mut out = format!(
            "QA-AUDIT-PASSED{nl}frames={total_frames}{nl}hits={total_hits_checked}{nl}chrome-overflows=0{nl}multi-hover=0{nl}spurious-tooltips=0{nl}trimmed-unique={}{nl}",
            trimmed_set.len()
        );
        for item in &trimmed_set {
            out.push_str(item);
            out.push(nl);
        }
        Ok(out)
    } else {
        let mut out = format!("failures={}{nl}", failures.len());
        for f in failures.iter().take(40) {
            out.push_str(f);
            out.push(nl);
        }
        Err(out)
    }
}
