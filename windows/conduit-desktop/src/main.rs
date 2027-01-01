//! Conduit native Windows 11 desktop (Rust + Win32 + Direct2D / DirectWrite).
//! Authentic Windows 11 Fluent 2 / WinUI 3 visual language, zero-blank-window cold start,
//! native DWM Acrylic/Mica backdrop, WIC image pipeline, and Chinese IME TextBox.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod actions;
mod bridge;
#[cfg(windows)]
mod d2d;
mod i18n;
mod icons;
mod model;
mod notices;
mod notification_time;
#[cfg(windows)]
mod pages;
mod pairing_qr;
mod surfaces;
#[cfg(windows)]
mod svg_d2d;
mod text_input;
mod theme;
#[cfg(windows)]
mod ui;
mod window_chrome;
#[cfg(windows)]
mod window_icon;
mod window_material;

#[cfg(windows)]
mod app {
    use crate::actions::{self, WM_APP_ACTION_RESULT, WorkerMessage};
    use crate::bridge::{self, IconStamp};
    use crate::d2d::D2dRenderer;
    use crate::i18n;
    use crate::model::{Action, FieldId, Model, Page};
    use crate::pages::{self, DrawCtx, HitRegion, TextBoxLayout, sidebar};
    use crate::pairing_qr;
    use crate::surfaces;
    use crate::text_input;
    use crate::theme::{self, Paint, Rgba};
    use crate::ui::{self, RectF};
    use crate::window_chrome::{self, CAPTION_HEIGHT, HotkeyAction, WM_CONDUIT_SHOW};
    use crate::window_icon;
    use crate::window_material;
    use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::time::{Duration, Instant};
    use windows::Win32::Graphics::Gdi::HDC as WinHdc;
    use windows_sys::Win32::Foundation::{
        ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM,
    };
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTOPRIMARY,
        MONITORINFO, MonitorFromPoint, PAINTSTRUCT,
    };
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, GetDpiForWindow,
        SetProcessDpiAwarenessContext,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
        VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN,
        VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW,
        DestroyWindow, DispatchMessageW, FindWindowW, GetClientRect, GetMessageW, HTCLIENT,
        IDC_ARROW, IDC_IBEAM, KillTimer, LoadCursorW, MSG, PostMessageW, PostQuitMessage,
        RegisterClassW, SW_RESTORE, SW_SHOW, SetCursor, SetForegroundWindow, SetTimer, ShowWindow,
        TranslateMessage, WM_APP, WM_CHAR, WM_CLOSE, WM_DPICHANGED, WM_IME_COMPOSITION,
        WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETCURSOR, WM_SETTINGCHANGE, WM_SIZE,
        WM_THEMECHANGED, WM_TIMER, WNDCLASSW, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW,
    };

    const WM_APP_SNAPSHOT: u32 = WM_APP + 1;
    const WM_MOUSELEAVE: u32 = 0x02A3;
    const WM_DWMCOLORIZATIONCOLORCHANGED: u32 = 0x0320;
    const WM_APP_DROP_FILES: u32 = WM_APP + 3;
    const TIMER_TICK_ID: usize = 101;
    const TIMER_SCROLL_ID: usize = 102;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: i32 = 2;
    const CLASS_NAME: &str = "ConduitDesktopWindow";

    struct LaunchOpts {
        background: bool,
        send_error: Option<String>,
        qa_scene: Option<String>,
        qa_theme: Option<String>,
        qa_lang: Option<String>,
        qa_dump: Option<PathBuf>,
        qa_hover: Option<(f32, f32)>,
        qa_audit: Option<PathBuf>,
        bench_file: Option<PathBuf>,
        bench_exit_ms: Option<u64>,
    }

    impl LaunchOpts {
        fn parse() -> Self {
            let mut opts = Self {
                background: false,
                send_error: None,
                qa_scene: None,
                qa_theme: None,
                qa_lang: None,
                qa_dump: None,
                qa_hover: None,
                qa_audit: None,
                bench_file: None,
                bench_exit_ms: None,
            };
            let args: Vec<String> = std::env::args().collect();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--background" => opts.background = true,
                    "--send-error" if i + 1 < args.len() => {
                        opts.send_error = Some(args[i + 1].clone());
                        i += 1;
                    }
                    "--qa-scene" if i + 1 < args.len() => {
                        opts.qa_scene = Some(args[i + 1].clone());
                        i += 1;
                    }
                    "--qa-theme" if i + 1 < args.len() => {
                        opts.qa_theme = Some(args[i + 1].clone());
                        i += 1;
                    }
                    "--qa-lang" if i + 1 < args.len() => {
                        opts.qa_lang = Some(args[i + 1].clone());
                        i += 1;
                    }
                    "--qa-dump" if i + 1 < args.len() => {
                        opts.qa_dump = Some(PathBuf::from(&args[i + 1]));
                        i += 1;
                    }
                    "--qa-hover" if i + 1 < args.len() => {
                        if let Some((xs, ys)) = args[i + 1].split_once(',') {
                            if let (Ok(x), Ok(y)) =
                                (xs.trim().parse::<f32>(), ys.trim().parse::<f32>())
                            {
                                opts.qa_hover = Some((x, y));
                            }
                        }
                        i += 1;
                    }
                    "--qa-audit" if i + 1 < args.len() => {
                        opts.qa_audit = Some(PathBuf::from(&args[i + 1]));
                        i += 1;
                    }
                    "--bench-file" if i + 1 < args.len() => {
                        opts.bench_file = Some(PathBuf::from(&args[i + 1]));
                        i += 1;
                    }
                    "--bench-exit-ms" if i + 1 < args.len() => {
                        opts.bench_exit_ms = args[i + 1].parse::<u64>().ok();
                        i += 1;
                    }
                    _ => {}
                }
                i += 1;
            }
            opts
        }
    }

    struct AppState {
        hwnd: HWND,
        dpi: u32,
        width_px: i32,
        height_px: i32,
        renderer: D2dRenderer,
        model: Model,
        sys_accent: Rgba,
        hits: Vec<HitRegion>,
        text_boxes: Vec<TextBoxLayout>,
        slider_rect: Option<RectF>,
        scrollbar_track: Option<RectF>,
        caret_anchor: Option<(f32, f32)>,
        mouse_pos: Option<(f32, f32)>,
        hovered_hit: Option<usize>,
        pressed_hit: Option<usize>,
        pressed_action: Option<Action>,
        mouse_tracked: bool,
        slider_hovered: bool,
        slider_dragging: bool,
        last_hovered_draw_count: usize,
        last_tooltip_drawn: Option<(RectF, String)>,
        scrollbar_hovered: bool,
        scrollbar_dragging: bool,
        scroll_anim_active: bool,
        scroll_last_tick: Instant,
        caret_visible: bool,
        started_at: Instant,
        last_blink: Instant,
        tx: Sender<WorkerMessage>,
        rx: Receiver<WorkerMessage>,
        _watcher: Option<RecommendedWatcher>,
        wallpaper_loaded: bool,
        peer_wallpaper_stamps: BTreeMap<String, IconStamp>,
        qr_cached_code: String,
        notif_icon_stamps: BTreeMap<String, IconStamp>,
        clipboard_thumb_stamps: BTreeMap<String, IconStamp>,
        last_thumb_page: Page,
    }

    thread_local! {
        static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
        static PENDING_DROPS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    }

    static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn key_down(vk: u16) -> bool {
        unsafe { (GetKeyState(i32::from(vk)) as u16 & 0x8000) != 0 }
    }

    fn on_global_hotkey(action: HotkeyAction) {
        match action {
            HotkeyAction::CommandPalette => {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        let hwnd_raw = app.hwnd as isize;
                        let tx = app.tx.clone();
                        actions::dispatch(&mut app.model, Action::OpenPalette, hwnd_raw, &tx);
                        unsafe {
                            ShowWindow(app.hwnd, SW_RESTORE);
                            SetForegroundWindow(app.hwnd);
                        }
                        app.request_redraw();
                    }
                });
            }
        }
    }

    fn on_window_show() {
        APP.with(|cell| {
            if let Some(app) = cell.borrow_mut().as_mut() {
                app.request_redraw();
            }
        });
    }

    fn on_file_drop(paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        PENDING_DROPS.with(|cell| {
            cell.borrow_mut().extend(paths);
        });
        let hwnd = MAIN_HWND.load(std::sync::atomic::Ordering::Relaxed) as HWND;
        if !hwnd.is_null() {
            unsafe {
                PostMessageW(hwnd, WM_APP_DROP_FILES, 0, 0);
            }
        }
    }

    impl AppState {
        fn scale(&self) -> f32 {
            self.dpi.max(96) as f32 / 96.0
        }

        fn request_redraw(&self) {
            unsafe {
                InvalidateRect(self.hwnd, std::ptr::null(), 0);
            }
        }

        fn start_scroll_anim(&mut self) {
            if !self.scroll_anim_active {
                self.scroll_anim_active = true;
                self.scroll_last_tick = Instant::now();
                unsafe {
                    SetTimer(self.hwnd, TIMER_SCROLL_ID, 10, None);
                }
            }
        }

        fn stop_scroll_anim(&mut self) {
            if self.scroll_anim_active {
                self.scroll_anim_active = false;
                unsafe {
                    KillTimer(self.hwnd, TIMER_SCROLL_ID);
                }
            }
        }

        fn effective_dark(&self) -> bool {
            window_material::effective_dark(&self.model.appearance)
        }

        fn current_paint(&self) -> Paint {
            let dark = self.effective_dark();
            Paint::with_accent(dark, self.sys_accent)
                .with_backdrop(self.model.backdrop_active, self.model.transparency)
        }

        fn sync_images(&mut self) {
            // 1. Legacy phone wallpaper (cached once or refreshed when snapshot updates).
            if !self.wallpaper_loaded {
                if let Some(bytes) = bridge::wallpaper_bytes() {
                    if self.renderer.cache_image_bytes("wallpaper", &bytes) {
                        self.wallpaper_loaded = true;
                    }
                }
            }
            // 1b. Per-peer wallpaper previews (phones and paired desktops).
            for peer in self.model.snap.peers.iter().take(32) {
                let Some(stamp) = bridge::peer_wallpaper_stamp(&peer.id) else {
                    continue;
                };
                if self.peer_wallpaper_stamps.get(&peer.id) != Some(&stamp) {
                    if let Some(bytes) = bridge::peer_wallpaper_bytes(&peer.id) {
                        let mut key = String::from("peer_wp_");
                        key.push_str(&peer.id);
                        if self.renderer.cache_image_bytes(&key, &bytes) {
                            self.peer_wallpaper_stamps.insert(peer.id.clone(), stamp);
                        }
                    }
                }
            }
            // 2. Pairing QR code bitmap.
            let code = self.model.snap.pairing.code.clone();
            if self.model.snap.pairing.active && !code.is_empty() {
                if pairing_qr::needs_refresh(
                    &self.qr_cached_code,
                    &code,
                    self.renderer.has_image("pairing_qr"),
                ) {
                    if let Ok(png) = pairing_qr::png_for_code(&code) {
                        if self.renderer.cache_image_bytes("pairing_qr", &png) {
                            self.qr_cached_code = code;
                        }
                    }
                }
            } else if !self.qr_cached_code.is_empty() {
                self.renderer.remove_image("pairing_qr");
                self.qr_cached_code.clear();
            }
            // 3. Notification app icons (stamp-checked for zero redundant disk reads).
            for n in self.model.snap.notifications.iter().take(48) {
                if n.package.is_empty() {
                    continue;
                }
                let Some(stamp) = bridge::notification_icon_stamp(&n.package) else {
                    continue;
                };
                if self.notif_icon_stamps.get(&n.package) != Some(&stamp) {
                    if let Some(bytes) = bridge::notification_icon_bytes(&n.package) {
                        let key = format!("notif:{}", n.package);
                        if self.renderer.cache_image_bytes(&key, &bytes) {
                            self.notif_icon_stamps.insert(n.package.clone(), stamp);
                        }
                    }
                }
            }
            // 4. Clipboard history thumbnails (lazy: only resident while on Clipboard page).
            self.sync_clipboard_thumbs();
        }

        fn sync_clipboard_thumbs(&mut self) {
            self.last_thumb_page = self.model.page;
            if self.model.page != Page::Clipboard {
                if !self.clipboard_thumb_stamps.is_empty() {
                    let old = std::mem::take(&mut self.clipboard_thumb_stamps);
                    for id in old.into_keys() {
                        self.renderer.remove_image(&format!("clip_thumb:{id}"));
                    }
                }
                return;
            }
            let active_ids: std::collections::HashSet<&str> = self
                .model
                .snap
                .clipboard
                .iter()
                .filter(|item| item.kind == "image")
                .take(50)
                .map(|item| item.id.as_str())
                .collect();
            let stale: Vec<String> = self
                .clipboard_thumb_stamps
                .keys()
                .filter(|id| !active_ids.contains(id.as_str()))
                .cloned()
                .collect();
            for id in stale {
                self.clipboard_thumb_stamps.remove(&id);
                self.renderer.remove_image(&format!("clip_thumb:{id}"));
            }
            for item in self
                .model
                .snap
                .clipboard
                .iter()
                .filter(|item| item.kind == "image")
                .take(50)
            {
                let Some(stamp) = bridge::clipboard_thumb_stamp(&item.id) else {
                    if self.clipboard_thumb_stamps.remove(&item.id).is_some() {
                        self.renderer
                            .remove_image(&format!("clip_thumb:{}", item.id));
                    }
                    continue;
                };
                if self.clipboard_thumb_stamps.get(&item.id) != Some(&stamp) {
                    if let Some(bytes) = bridge::clipboard_thumb_bytes(&item.id) {
                        let key = format!("clip_thumb:{}", item.id);
                        if self.renderer.cache_image_bytes(&key, &bytes) {
                            self.clipboard_thumb_stamps.insert(item.id.clone(), stamp);
                        }
                    }
                }
            }
        }

        fn render_frame(&mut self) -> Result<(), String> {
            if self.width_px <= 0 || self.height_px <= 0 {
                return Ok(());
            }
            if self.last_thumb_page != self.model.page {
                self.sync_clipboard_thumbs();
            }
            let paint = self.current_paint();
            let scale = self.scale();
            let w = self.width_px as f32 / scale;
            let h = self.height_px as f32 / scale;
            self.model.last_window_w = w;

            self.hits.clear();
            self.text_boxes.clear();
            self.slider_rect = None;
            self.scrollbar_track = None;
            self.caret_anchor = None;

            self.renderer.begin_frame(
                self.width_px,
                self.height_px,
                self.dpi as f32,
                paint.backdrop,
            )?;

            // Window root background fill.
            self.renderer.fill_rect(0.0, 0.0, w, h, paint.surface);

            let mut ctx = DrawCtx {
                r: &mut self.renderer,
                paint,
                hits: &mut self.hits,
                text_boxes: &mut self.text_boxes,
                slider_rect: &mut self.slider_rect,
                caret_anchor: &mut self.caret_anchor,
                hovered_hit: self.hovered_hit,
                pressed_hit: self.pressed_hit,
                focused: self.model.focused,
                caret_visible: self.caret_visible,
                slider_hovered: self.slider_hovered,
                slider_dragging: self.slider_dragging,
                current_clip: None,
                hovered_draw_count: 0,
                tooltip_drawn: None,
            };

            // 1. Collapsible NavigationView sidebar.
            let nav_w = sidebar::draw(&mut ctx, &self.model, w, h);
            // 2. Native-styled caption buttons (Minimize / Maximize / Close).
            pages::draw_caption(&mut ctx, w);

            // 3. Scrollable content viewport (all page hit regions are clipped to viewport!).
            let viewport = RectF::new(
                nav_w,
                CAPTION_HEIGHT,
                (w - nav_w).max(200.0),
                (h - CAPTION_HEIGHT).max(160.0),
            );
            ctx.current_clip = Some(viewport);
            ctx.r
                .push_clip(viewport.x, viewport.y, viewport.w, viewport.h);
            let content_h =
                pages::draw_active_page(&mut ctx, &self.model, viewport, self.model.scroll_y);
            ctx.r.pop_clip();
            ctx.current_clip = None;

            // Clip transparency slider rect to viewport so scrolled-out sliders cannot be hit.
            if let Some(sr) = *ctx.slider_rect {
                let cy = sr.y + sr.h * 0.5;
                if !viewport.contains(sr.x + sr.w * 0.5, cy) {
                    *ctx.slider_rect = None;
                }
            }

            let max_scroll = (content_h - viewport.h).max(0.0);
            self.model.max_scroll = max_scroll;
            self.model.clamp_scroll();
            if max_scroll > 1.0 {
                self.scrollbar_track = Some(RectF::new(
                    w - 14.0,
                    viewport.y + 6.0,
                    14.0,
                    (viewport.h - 12.0).max(24.0),
                ));
                let _ = ui::draw_scrollbar(
                    ctx.r,
                    &ctx.paint,
                    viewport,
                    content_h,
                    self.model.scroll_y,
                    self.scrollbar_hovered,
                    self.scrollbar_dragging,
                );
            }

            // 3.4 Floating toast & 3.5 hover tooltip (when no modal overlay is active).
            if !self.model.palette_open && self.model.confirm.is_none() && !self.model.drop_over {
                pages::draw_notice_toast(&mut ctx, &self.model, w, h);
                pages::draw_hover_tooltip(&mut ctx, w, h);
            }

            // 4. Overlays (drawn last so hit-testing hits top-most overlay first!).
            if self.model.palette_open {
                pages::palette::draw(&mut ctx, &self.model, w, h);
            }
            if let Some(confirm) = self.model.confirm.clone() {
                pages::draw_confirm_dialog(&mut ctx, &confirm, w, h);
            }
            if self.model.drop_over {
                pages::draw_drop_overlay(&mut ctx, w, h);
            }

            self.last_hovered_draw_count = ctx.hovered_draw_count;
            self.last_tooltip_drawn = ctx.tooltip_drawn;

            self.renderer.end_frame()?;
            if max_scroll <= 0.0 {
                self.stop_scroll_anim();
            }

            // Keep Windows IME candidate window aligned right below active TextBox caret.
            if let Some((cx, cy)) = self.caret_anchor {
                text_input::ime::position_candidate_window(
                    self.hwnd,
                    (cx * scale).round() as i32,
                    (cy * scale).round() as i32,
                );
            }
            Ok(())
        }

        fn hit_test(&self, dip_x: f32, dip_y: f32) -> Option<usize> {
            for (idx, hit) in self.hits.iter().enumerate().rev() {
                if hit.contains(dip_x, dip_y) {
                    return Some(idx);
                }
            }
            None
        }

        fn sync_hover_from_mouse(&mut self) -> bool {
            let Some((dx, dy)) = self.mouse_pos else {
                let changed =
                    self.hovered_hit.is_some() || self.slider_hovered || self.scrollbar_hovered;
                self.hovered_hit = None;
                self.slider_hovered = false;
                self.scrollbar_hovered = false;
                return changed;
            };
            let modal_open =
                self.model.palette_open || self.model.confirm.is_some() || self.model.drop_over;
            let sb_hov = !modal_open
                && self
                    .scrollbar_track
                    .is_some_and(|t| RectF::new(t.x - 4.0, t.y, t.w + 8.0, t.h).contains(dx, dy));
            let hit = self.hit_test(dx, dy);
            let sl_hov = !modal_open
                && hit.is_none()
                && self.slider_rect.is_some_and(|sr| sr.contains(dx, dy));
            let changed = hit != self.hovered_hit
                || sl_hov != self.slider_hovered
                || sb_hov != self.scrollbar_hovered;
            self.hovered_hit = hit;
            self.slider_hovered = sl_hov;
            self.scrollbar_hovered = sb_hov;
            changed
        }

        fn update_slider_at(&mut self, dip_x: f32) {
            let Some(sr) = self.slider_rect else {
                return;
            };
            let track_x = sr.x + 9.0;
            let track_w = (sr.w - 18.0).max(20.0);
            let frac = ((dip_x - track_x) / track_w).clamp(0.0, 1.0);
            let next = (frac * 100.0).round() as u8;
            if next != self.model.transparency {
                let hwnd_raw = self.hwnd as isize;
                let tx = self.tx.clone();
                actions::dispatch(
                    &mut self.model,
                    Action::SetTransparency(next),
                    hwnd_raw,
                    &tx,
                );
                self.request_redraw();
            }
        }

        fn update_scrollbar_at(&mut self, dip_y: f32) {
            let Some(track) = self.scrollbar_track else {
                return;
            };
            let frac = ((dip_y - track.y) / track.h.max(1.0)).clamp(0.0, 1.0);
            self.stop_scroll_anim();
            self.model
                .set_scroll_immediate(frac * self.model.max_scroll);
            self.request_redraw();
        }

        fn handle_keydown(&mut self, vk: u16) -> bool {
            let ctrl = key_down(VK_CONTROL);
            let shift = key_down(VK_SHIFT);

            // Global Ctrl+K opens/closes Command Palette.
            if ctrl && vk == b'K' as u16 {
                let hwnd_raw = self.hwnd as isize;
                let tx = self.tx.clone();
                let act = if self.model.palette_open {
                    Action::ClosePalette
                } else {
                    Action::OpenPalette
                };
                actions::dispatch(&mut self.model, act, hwnd_raw, &tx);
                return true;
            }

            if vk == VK_ESCAPE {
                if self.model.confirm.is_some() {
                    self.model.confirm = None;
                    return true;
                }
                if self.model.palette_open {
                    self.model.palette_open = false;
                    if self.model.focused == Some(FieldId::PaletteQuery) {
                        self.model.focused = None;
                    }
                    return true;
                }
                if self.model.renaming_peer.is_some() {
                    self.model.renaming_peer = None;
                    self.model.focused = None;
                    return true;
                }
                if self.model.focused.is_some() {
                    self.model.focused = None;
                    return true;
                }
                return false;
            }

            // Confirm modal traps keyboard focus so background inputs cannot be edited.
            if self.model.confirm.is_some() {
                if vk == VK_RETURN {
                    let hwnd_raw = self.hwnd as isize;
                    let tx = self.tx.clone();
                    actions::dispatch(&mut self.model, Action::ConfirmAccept, hwnd_raw, &tx);
                }
                return true;
            }

            // Command Palette navigation.
            if self.model.palette_open {
                let items =
                    surfaces::palette_items(&self.model.palette_query.value, &self.model.snap);
                let count = items.len().min(8);
                if vk == VK_DOWN && count > 0 {
                    self.model.palette_index = (self.model.palette_index + 1) % count;
                    return true;
                }
                if vk == VK_UP && count > 0 {
                    self.model.palette_index = if self.model.palette_index == 0 {
                        count - 1
                    } else {
                        self.model.palette_index - 1
                    };
                    return true;
                }
                if vk == VK_RETURN && count > 0 {
                    let idx = self.model.palette_index.min(count - 1);
                    let act = Action::PaletteSelect(items[idx].action.clone());
                    let hwnd_raw = self.hwnd as isize;
                    let tx = self.tx.clone();
                    actions::dispatch(&mut self.model, act, hwnd_raw, &tx);
                    return true;
                }
            }

            let Some(fid) = self.model.focused else {
                return false;
            };
            self.caret_visible = true;
            self.last_blink = Instant::now();

            if vk == VK_RETURN {
                let submit = match fid {
                    FieldId::ShareLink => Some(Action::SubmitShareLink),
                    FieldId::PhoneType => Some(Action::SendPhoneType),
                    FieldId::DialNumber => Some(Action::DialPhone),
                    FieldId::SmsBody => Some(Action::SendSms),
                    FieldId::NewFolder => Some(Action::StorageCreateFolder),
                    FieldId::RenamePeer => Some(Action::CommitRenamePeer),
                    FieldId::NotifReply => self
                        .model
                        .replying_notification
                        .clone()
                        .map(Action::SendNotificationReply),
                    FieldId::Relays
                    | FieldId::ManualProxy
                    | FieldId::ReceiveDir
                    | FieldId::NotificationRetention => Some(Action::SaveSettings),
                    _ => None,
                };
                if let Some(act) = submit {
                    let hwnd_raw = self.hwnd as isize;
                    let tx = self.tx.clone();
                    actions::dispatch(&mut self.model, act, hwnd_raw, &tx);
                    return true;
                }
                return false;
            }

            if vk == VK_TAB {
                self.model.focused = None;
                return true;
            }

            let mut edited = false;
            {
                let input = self.model.field_mut(fid);
                if ctrl {
                    match vk {
                        v if v == b'A' as u16 => {
                            input.select_all();
                            return true;
                        }
                        v if v == b'C' as u16 => {
                            let sel = input.selected_text().to_owned();
                            if !sel.is_empty() {
                                let _ok = bridge::copy_to_clipboard(&sel, false);
                            }
                            return true;
                        }
                        v if v == b'X' as u16 => {
                            let sel = input.selected_text().to_owned();
                            if !sel.is_empty() {
                                let _ok = bridge::copy_to_clipboard(&sel, false);
                                edited = input.delete_selection();
                            }
                        }
                        v if v == b'V' as u16 => {
                            if let Some(clip) = text_input::read_clipboard_text() {
                                edited = input.insert_str(&clip);
                            }
                        }
                        _ => return false,
                    }
                } else {
                    match vk {
                        VK_BACK => edited = input.backspace(),
                        VK_DELETE => edited = input.delete_forward(),
                        VK_LEFT => {
                            input.move_left(shift);
                            return true;
                        }
                        VK_RIGHT => {
                            input.move_right(shift);
                            return true;
                        }
                        VK_HOME => {
                            input.move_home(shift);
                            return true;
                        }
                        VK_END => {
                            input.move_end(shift);
                            return true;
                        }
                        _ => return false,
                    }
                }
            }
            if edited {
                if fid == FieldId::PaletteQuery {
                    self.model.palette_index = 0;
                }
                if Model::is_settings_field(fid) {
                    self.model.recompute_settings_dirty();
                }
            }
            true
        }

        fn handle_char(&mut self, code: u32) -> bool {
            if self.model.confirm.is_some() {
                return true;
            }
            let Some(fid) = self.model.focused else {
                return false;
            };
            if code < 0x20 || code == 0x7F {
                return false;
            }
            let Some(ch) = char::from_u32(code) else {
                return false;
            };
            self.caret_visible = true;
            self.last_blink = Instant::now();
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            let edited = self.model.field_mut(fid).insert_str(s);
            if edited {
                if fid == FieldId::PaletteQuery {
                    self.model.palette_index = 0;
                }
                if Model::is_settings_field(fid) {
                    self.model.recompute_settings_dirty();
                }
            }
            edited
        }
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_SIZE => {
                let w = (lp & 0xFFFF) as i32;
                let h = ((lp >> 16) & 0xFFFF) as i32;
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.width_px = w;
                        app.height_px = h;
                        app.request_redraw();
                    }
                });
                0
            }
            WM_DPICHANGED => {
                let dpi = (wp & 0xFFFF) as u32;
                let suggested = lp as *const RECT;
                if !suggested.is_null() {
                    let r = unsafe { *suggested };
                    unsafe {
                        windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos(
                            hwnd,
                            std::ptr::null_mut(),
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                                | windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                        );
                    }
                }
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.dpi = dpi.max(96);
                        let _ic = window_icon::refresh_hwnd(hwnd as *mut core::ffi::c_void);
                        app.request_redraw();
                    }
                });
                0
            }
            WM_MOUSEMOVE => {
                let px = (lp as u16 as i16) as f32;
                let py = ((lp >> 16) as u16 as i16) as f32;
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        if !app.mouse_tracked {
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            unsafe { TrackMouseEvent(&mut tme) };
                            app.mouse_tracked = true;
                        }
                        let s = app.scale();
                        let (dx, dy) = (px / s, py / s);
                        app.mouse_pos = Some((dx, dy));
                        if app.slider_dragging {
                            app.update_slider_at(dx);
                            return;
                        }
                        if app.scrollbar_dragging {
                            app.update_scrollbar_at(dy);
                            return;
                        }
                        if app.sync_hover_from_mouse() {
                            app.request_redraw();
                        }
                    }
                });
                0
            }
            WM_MOUSELEAVE => {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.mouse_tracked = false;
                        app.mouse_pos = None;
                        if app.sync_hover_from_mouse() {
                            app.request_redraw();
                        }
                    }
                });
                0
            }
            WM_SETCURSOR => {
                if (lp & 0xFFFF) as u32 == HTCLIENT {
                    let is_text = APP.with(|cell| {
                        cell.borrow().as_ref().is_some_and(|app| {
                            app.hovered_hit
                                .and_then(|idx| app.hits.get(idx))
                                .is_some_and(|h| matches!(h.action, Action::FocusField(..)))
                        })
                    });
                    unsafe {
                        let cursor = LoadCursorW(
                            std::ptr::null_mut(),
                            if is_text { IDC_IBEAM } else { IDC_ARROW },
                        );
                        SetCursor(cursor);
                    }
                    1
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
                }
            }
            WM_LBUTTONDOWN => {
                let px = (lp as u16 as i16) as f32;
                let py = ((lp >> 16) as u16 as i16) as f32;
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        let s = app.scale();
                        let (dx, dy) = (px / s, py / s);
                        app.mouse_pos = Some((dx, dy));

                        let modal_open = app.model.palette_open
                            || app.model.confirm.is_some()
                            || app.model.drop_over;
                        // Check scrollbar drag first (only when no modal overlay is open).
                        if !modal_open {
                            if let Some(track) = app.scrollbar_track {
                                let hit_track =
                                    RectF::new(track.x - 4.0, track.y, track.w + 8.0, track.h);
                                if hit_track.contains(dx, dy) {
                                    app.scrollbar_dragging = true;
                                    unsafe { SetCapture(hwnd) };
                                    app.update_scrollbar_at(dy);
                                    return;
                                }
                            }
                            // Check transparency slider drag.
                            if let Some(sr) = app.slider_rect {
                                if sr.contains(dx, dy) {
                                    app.slider_dragging = true;
                                    unsafe { SetCapture(hwnd) };
                                    app.update_slider_at(dx);
                                    return;
                                }
                            }
                        }

                        let hit_idx = app.hit_test(dx, dy);
                        let hit_action = hit_idx
                            .and_then(|idx| app.hits.get(idx))
                            .map(|h| h.action.clone());
                        // Clicking inside a TextBox focuses it and positions the caret immediately.
                        if let Some(Action::FocusField(fid)) = hit_action.clone() {
                            app.model.focused = Some(fid);
                            app.caret_visible = true;
                            app.last_blink = Instant::now();
                            if let Some(tb) = app.text_boxes.iter().find(|b| b.id == fid) {
                                let rel_x = (dx - (tb.rect.x + 10.0)).max(0.0);
                                let val = app.model.field_mut(fid).value.clone();
                                let idx = app.renderer.byte_index_at_x(&val, rel_x, 13.0, 400);
                                app.model.field_mut(fid).set_cursor(idx, key_down(VK_SHIFT));
                            }
                        } else if hit_action.is_none() || matches!(hit_action, Some(Action::Noop)) {
                            app.model.focused = None;
                        }
                        app.hovered_hit = hit_idx;
                        app.pressed_hit = hit_idx;
                        app.pressed_action = hit_action;
                        app.request_redraw();
                    }
                });
                0
            }
            WM_LBUTTONUP => {
                let px = (lp as u16 as i16) as f32;
                let py = ((lp >> 16) as u16 as i16) as f32;
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        if app.slider_dragging || app.scrollbar_dragging {
                            app.slider_dragging = false;
                            app.scrollbar_dragging = false;
                            unsafe { ReleaseCapture() };
                            app.sync_hover_from_mouse();
                            app.request_redraw();
                            return;
                        }
                        let s = app.scale();
                        let (dx, dy) = (px / s, py / s);
                        app.mouse_pos = Some((dx, dy));
                        let hit_idx = app.hit_test(dx, dy);
                        let pressed_idx = app.pressed_hit.take();
                        let pressed_act = app.pressed_action.take();
                        let triggered = if pressed_idx.is_some() && pressed_idx == hit_idx {
                            pressed_act.filter(|a| !matches!(a, Action::Noop))
                        } else {
                            None
                        };
                        if let Some(action) = triggered {
                            let hwnd_raw = app.hwnd as isize;
                            let tx = app.tx.clone();
                            let out = actions::dispatch(&mut app.model, action, hwnd_raw, &tx);
                            if out.refresh_accent {
                                app.sys_accent = theme::read_system_accent();
                            }
                            // Clear stale hit index after layout-mutating action; paint will re-sync.
                            app.hovered_hit = None;
                        } else {
                            app.sync_hover_from_mouse();
                        }
                        app.request_redraw();
                    }
                });
                0
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp >> 16) as u16 as i16) as f32;
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        if app.model.max_scroll > 0.0
                            && !app.model.palette_open
                            && app.model.confirm.is_none()
                            && app.model.queue_wheel_scroll(delta, app.scroll_anim_active)
                        {
                            let was_animating = app.scroll_anim_active;
                            app.start_scroll_anim();
                            if !was_animating && !app.model.step_smooth_scroll(0.012) {
                                app.stop_scroll_anim();
                            }
                            app.sync_hover_from_mouse();
                            app.request_redraw();
                        }
                    }
                });
                0
            }
            WM_KEYDOWN => {
                let vk = (wp & 0xFFFF) as u16;
                let handled = APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        if app.handle_keydown(vk) {
                            app.request_redraw();
                            return true;
                        }
                    }
                    false
                });
                if handled {
                    0
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
                }
            }
            WM_CHAR => {
                let code = wp as u32;
                let handled = APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        if app.handle_char(code) {
                            app.request_redraw();
                            return true;
                        }
                    }
                    false
                });
                if handled {
                    0
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
                }
            }
            WM_IME_STARTCOMPOSITION => {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        if let Some((cx, cy)) = app.caret_anchor {
                            let s = app.scale();
                            text_input::ime::position_candidate_window(
                                hwnd,
                                (cx * s).round() as i32,
                                (cy * s).round() as i32,
                            );
                        }
                    }
                });
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            }
            WM_IME_COMPOSITION => {
                if let Some(comp) = text_input::ime::read_composition_string(hwnd) {
                    APP.with(|cell| {
                        if let Some(app) = cell.borrow_mut().as_mut() {
                            if let Some(fid) = app.model.focused {
                                app.model.field_mut(fid).ime_preedit = comp;
                                app.request_redraw();
                            }
                        }
                    });
                }
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            }
            WM_IME_ENDCOMPOSITION => {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        if let Some(fid) = app.model.focused {
                            app.model.field_mut(fid).ime_preedit.clear();
                            app.request_redraw();
                        }
                    }
                });
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            }
            WM_TIMER => {
                if wp == TIMER_TICK_ID {
                    APP.with(|cell| {
                        if let Some(app) = cell.borrow_mut().as_mut() {
                            let mut dirty = false;
                            if app.model.focused.is_some()
                                && app.last_blink.elapsed() >= Duration::from_millis(520)
                            {
                                app.caret_visible = !app.caret_visible;
                                app.last_blink = Instant::now();
                                dirty = true;
                            }
                            let now_s = app.started_at.elapsed().as_secs_f64();
                            if let Some(notice) = app.model.notice.as_mut() {
                                if notice.tick(now_s).expired {
                                    app.model.notice = None;
                                    dirty = true;
                                }
                            }
                            // Expire ringing indicator after 15s.
                            let prev_ring = app.model.ringing_peers.len();
                            let now = Instant::now();
                            app.model.ringing_peers.retain(|_k, until| *until > now);
                            if app.model.ringing_peers.len() != prev_ring {
                                dirty = true;
                            }
                            if app.model.tick_pending_reconnect() {
                                dirty = true;
                            }
                            if dirty {
                                app.request_redraw();
                            }
                        }
                    });
                } else if wp == TIMER_SCROLL_ID {
                    APP.with(|cell| {
                        if let Some(app) = cell.borrow_mut().as_mut() {
                            let dt = app.scroll_last_tick.elapsed().as_secs_f32();
                            app.scroll_last_tick = Instant::now();
                            if !app.model.step_smooth_scroll(dt) {
                                app.stop_scroll_anim();
                            }
                            app.sync_hover_from_mouse();
                            app.request_redraw();
                        }
                    });
                }
                0
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.sys_accent = theme::read_system_accent();
                        app.model.backdrop_active = window_material::apply(
                            app.model.material,
                            &app.model.appearance,
                            app.model.transparency,
                        );
                        let _ic = window_icon::update_appearance(&app.model.appearance);
                        app.request_redraw();
                    }
                });
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            }
            WM_APP_SNAPSHOT => {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        let tx_c = app.tx.clone();
                        let hwnd_raw = app.hwnd as isize;
                        std::thread::spawn(move || {
                            let snap = bridge::snapshot();
                            actions::notify_ui(hwnd_raw, &tx_c, WorkerMessage::Snapshot(snap));
                        });
                    }
                });
                0
            }
            WM_APP_ACTION_RESULT => {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        let mut changed = false;
                        while let Ok(msg) = app.rx.try_recv() {
                            match msg {
                                WorkerMessage::Notice(n) => {
                                    if n.kind == crate::notices::Kind::Error {
                                        app.model.pending_reconnect = None;
                                    }
                                    app.model.notice = Some(n);
                                    changed = true;
                                }
                                WorkerMessage::Snapshot(snap) => {
                                    app.model.apply_snapshot(snap);
                                    app.sync_images();
                                    changed = true;
                                }
                                WorkerMessage::ReceiveDirPicked(dir) => {
                                    app.model.receive_dir.set_text(dir);
                                    app.model.recompute_settings_dirty();
                                    changed = true;
                                }
                            }
                        }
                        if changed {
                            app.request_redraw();
                        }
                    }
                });
                0
            }
            WM_APP_DROP_FILES => {
                let drops = PENDING_DROPS.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
                if !drops.is_empty() {
                    APP.with(|cell| {
                        if let Some(app) = cell.borrow_mut().as_mut() {
                            app.model.drop_over = false;
                            app.model.page = Page::Transfers;
                            app.model
                                .set_notice_progress(ui::t("Sending dropped files..."));
                            actions::spawn_send_paths(app.hwnd as isize, app.tx.clone(), drops);
                            app.request_redraw();
                        }
                    });
                }
                0
            }
            WM_PAINT => unsafe {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        if app.render_frame().is_ok() {
                            // If layout/scroll shifted under a stationary pointer, re-sync hover immediately!
                            if app.sync_hover_from_mouse() {
                                let _ = app.render_frame();
                            }
                            app.renderer
                                .present_to_dc(WinHdc(hdc as *mut core::ffi::c_void));
                        }
                    }
                });
                EndPaint(hwnd, &ps);
                0
            },
            WM_CLOSE => unsafe {
                KillTimer(hwnd, TIMER_TICK_ID);
                KillTimer(hwnd, TIMER_SCROLL_ID);
                DestroyWindow(hwnd);
                PostQuitMessage(0);
                0
            },
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    fn acquire_single_instance(skip: bool) -> Option<HANDLE> {
        if skip {
            return Some(std::ptr::null_mut());
        }
        let name = wide(r"Local\Conduit.Desktop.Stable.2026");
        let handle = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
        if !handle.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            let class_w = wide(CLASS_NAME);
            let existing = unsafe { FindWindowW(class_w.as_ptr(), std::ptr::null()) };
            if !existing.is_null() {
                unsafe {
                    PostMessageW(existing, WM_CONDUIT_SHOW, 0, 0);
                }
            }
            return None;
        }
        Some(handle)
    }

    fn start_data_watcher(hwnd_raw: isize) -> Option<RecommendedWatcher> {
        let dir = bridge::data_dir();
        let _mk = std::fs::create_dir_all(&dir);
        let mut watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
            if res.is_ok() {
                unsafe {
                    PostMessageW(hwnd_raw as HWND, WM_APP_SNAPSHOT, 0, 0);
                }
            }
        })
        .ok()?;
        let _w = watcher.watch(&dir, RecursiveMode::NonRecursive);
        let wp_dir = dir.join("wallpapers");
        let _mk_wp = std::fs::create_dir_all(&wp_dir);
        let _w_wp = watcher.watch(&wp_dir, RecursiveMode::NonRecursive);
        Some(watcher)
    }

    include!("qa_audit.rs");

    pub fn run() -> Result<(), String> {
        let t_start = Instant::now();
        let opts = LaunchOpts::parse();
        let automated =
            opts.qa_dump.is_some() || opts.qa_audit.is_some() || opts.bench_file.is_some();
        let _instance_mutex = match acquire_single_instance(automated) {
            Some(h) => h,
            None => return Ok(()),
        };

        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _com = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        }

        if !automated {
            let _daemon = bridge::ensure_daemon();
        }

        let mut model = Model::init(opts.send_error);
        if let Some(theme) = &opts.qa_theme {
            model.appearance = theme.clone();
        }
        if let Some(lang) = &opts.qa_lang {
            model.language = lang.clone();
            model.lang = i18n::resolve_lang(lang);
        }
        i18n::set_active_lang(model.lang);
        if let Some(scene) = &opts.qa_scene {
            model.apply_qa_scene(scene);
        }
        let t_snapshot = t_start.elapsed();

        let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let class_w = wide(CLASS_NAME);
        let title_w = wide("Conduit");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            lpszClassName: class_w.as_ptr(),
            hCursor: unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::LoadCursorW(
                    std::ptr::null_mut(),
                    windows_sys::Win32::UI::WindowsAndMessaging::IDC_ARROW,
                )
            },
            ..unsafe { std::mem::zeroed() }
        };
        unsafe { RegisterClassW(&wc) };

        let sys_dpi = unsafe { GetDpiForSystem() }.max(96);
        let init_scale = sys_dpi as f32 / 96.0;
        let win_w = (1040.0 * init_scale).round() as i32;
        let win_h = (700.0 * init_scale).round() as i32;
        let mut mon = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..unsafe { std::mem::zeroed() }
        };
        let (win_x, win_y) = unsafe {
            let hmon = MonitorFromPoint(
                windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
                MONITOR_DEFAULTTOPRIMARY,
            );
            if GetMonitorInfoW(hmon, &mut mon) != 0 {
                let mw = mon.rcWork.right - mon.rcWork.left;
                let mh = mon.rcWork.bottom - mon.rcWork.top;
                (
                    mon.rcWork.left + (mw - win_w) / 2,
                    mon.rcWork.top + (mh - win_h) / 2,
                )
            } else {
                (CW_USEDEFAULT, CW_USEDEFAULT)
            }
        };

        // Created hidden so Frame 1 renders cleanly before ShowWindow (zero blank window!).
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_w.as_ptr(),
                title_w.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                win_x,
                win_y,
                win_w,
                win_h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err("CreateWindowExW failed".to_owned());
        }
        MAIN_HWND.store(hwnd as isize, std::sync::atomic::Ordering::Relaxed);
        let t_hwnd = t_start.elapsed();

        unsafe {
            let corner = DWMWCP_ROUND;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const i32 as *const core::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }

        window_chrome::set_background_start(opts.background);
        window_chrome::set_tray_resident(model.tray_icon);
        let _ch = window_chrome::install(hwnd, on_global_hotkey, on_window_show);
        window_material::register_file_drop(on_file_drop);
        model.backdrop_active =
            window_material::install(hwnd, model.material, &model.appearance, model.transparency);
        let _ic = window_icon::install(hwnd as *mut core::ffi::c_void);
        let _ic2 = window_icon::update_appearance(&model.appearance);

        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        let mut cr = RECT::default();
        unsafe { GetClientRect(hwnd, &mut cr) };
        let width_px = (cr.right - cr.left).max(win_w);
        let height_px = (cr.bottom - cr.top).max(win_h);

        let renderer = D2dRenderer::new()?;
        let (tx, rx) = mpsc::channel();
        let watcher = if automated {
            None
        } else {
            start_data_watcher(hwnd as isize)
        };
        let sys_accent = theme::read_system_accent();
        let initial_page = model.page;
        let mut state = AppState {
            hwnd,
            dpi,
            width_px,
            height_px,
            renderer,
            model,
            sys_accent,
            hits: Vec::with_capacity(64),
            text_boxes: Vec::with_capacity(16),
            slider_rect: None,
            scrollbar_track: None,
            caret_anchor: None,
            mouse_pos: opts.qa_hover,
            hovered_hit: None,
            pressed_hit: None,
            pressed_action: None,
            mouse_tracked: false,
            slider_hovered: false,
            slider_dragging: false,
            last_hovered_draw_count: 0,
            last_tooltip_drawn: None,
            scrollbar_hovered: false,
            scrollbar_dragging: false,
            scroll_anim_active: false,
            scroll_last_tick: Instant::now(),
            caret_visible: true,
            started_at: t_start,
            last_blink: Instant::now(),
            tx,
            rx,
            _watcher: watcher,
            wallpaper_loaded: false,
            peer_wallpaper_stamps: BTreeMap::new(),
            qr_cached_code: String::new(),
            notif_icon_stamps: BTreeMap::new(),
            clipboard_thumb_stamps: BTreeMap::new(),
            last_thumb_page: initial_page,
        };
        state.sync_images();

        // Pre-render Frame 1 before revealing window!
        let t_draw_start = Instant::now();
        state.render_frame()?;
        if opts.qa_hover.is_some() && state.sync_hover_from_mouse() {
            state.render_frame()?;
        }
        let draw_ms = t_draw_start.elapsed();
        let t_first_frame = t_start.elapsed();

        // Exhaustive automated interactive & layout QA audit mode!
        if let Some(audit_path) = opts.qa_audit {
            let report = run_interactive_qa_audit(&mut state);
            let ok = report.is_ok();
            let text = match report {
                Ok(summary) => summary,
                Err(err) => format!(
                    "QA_AUDIT_FAILED
{err}"
                ),
            };
            let _w = std::fs::write(&audit_path, &text);
            unsafe {
                DestroyWindow(hwnd);
                window_icon::release();
                CoUninitialize();
            }
            if ok {
                return Ok(());
            }
            return Err(text);
        }

        // Headless QA screenshot dump mode: export crisp PNG and exit immediately!
        if let Some(dump_path) = opts.qa_dump {
            let dark = state.effective_dark();
            state.renderer.save_png(&dump_path, dark)?;
            unsafe {
                DestroyWindow(hwnd);
                window_icon::release();
                CoUninitialize();
            }
            return Ok(());
        }

        let backdrop_active = state.model.backdrop_active;
        let mat_name = state.model.material.name();
        APP.with(|cell| {
            *cell.borrow_mut() = Some(state);
        });

        if !opts.background {
            unsafe {
                ShowWindow(hwnd, SW_SHOW);
                SetTimer(hwnd, TIMER_TICK_ID, 250, None);
            }
        }
        let t_shown = t_start.elapsed();

        if let Some(path) = opts.bench_file {
            let report = format!(
                "snapshot_ms={:.2}
hwnd_ms={:.2}
first_frame_ms={:.2}
draw_frame1_ms={:.2}
shown_ms={:.2}
backdrop_active={}
material={}
dpi={}
size={}x{}
",
                t_snapshot.as_secs_f64() * 1000.0,
                t_hwnd.as_secs_f64() * 1000.0,
                t_first_frame.as_secs_f64() * 1000.0,
                draw_ms.as_secs_f64() * 1000.0,
                t_shown.as_secs_f64() * 1000.0,
                backdrop_active,
                mat_name,
                dpi,
                width_px,
                height_px,
            );
            let _w = std::fs::write(path, report);
        }

        if let Some(ms) = opts.bench_exit_ms {
            let hwnd_val = hwnd as isize;
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                unsafe {
                    PostMessageW(hwnd_val as HWND, WM_CLOSE, 0, 0);
                }
            });
        }

        unsafe {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            APP.with(|cell| {
                *cell.borrow_mut() = None;
            });
            window_icon::release();
            CoUninitialize();
        }
        Ok(())
    }
}

fn main() {
    #[cfg(windows)]
    if let Err(err) = app::run() {
        eprintln!("conduit-desktop error: {err}");
        std::process::exit(1);
    }
}
