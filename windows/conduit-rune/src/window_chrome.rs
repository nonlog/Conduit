//! Client-drawn caption over the same single material as the sidebar and body.
//! Keep native resize/minimize/maximize styles so resize, system menu and snapping
//! remain Windows operations, not a borderless-window imitation.

pub const CAPTION_HEIGHT: f32 = 36.0;
pub const BUTTON_WIDTH: f32 = 46.0;

pub const HOTKEY_PALETTE_ID: i32 = 1;
pub const HOTKEY_SHELF_ID: i32 = 2;

/// Posted by `conduit-daemon` tray or a second launcher instance to reveal the warm resident UI
/// instantaneously without cold-starting DirectX/Vulkan/fonts.
pub const WM_CONDUIT_SHOW: u32 = 0x8000 + 41;
/// Posted by `conduit-daemon` tray `Exit Conduit` to terminate the resident UI cleanly.
pub const WM_CONDUIT_EXIT: u32 = 0x8000 + 42;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    CommandPalette,
    Shelf,
}

pub fn hotkey_action_for(id: usize) -> Option<HotkeyAction> {
    match id {
        1 => Some(HotkeyAction::CommandPalette),
        2 => Some(HotkeyAction::Shelf),
        _ => None,
    }
}

pub fn should_hide_on_close(tray_resident: bool, force_exit: bool) -> bool {
    tray_resident && !force_exit
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Client,
    Caption,
    Maximize,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

fn hit_test(x: i32, y: i32, width: i32, height: i32, dpi: u32, maximized: bool) -> Hit {
    let scale = dpi.max(96) as f32 / 96.0;
    let edge = if maximized {
        0
    } else {
        (6.0 * scale).round() as i32
    };
    let (left, right, top, bottom) = (x < edge, x >= width - edge, y < edge, y >= height - edge);
    match (left, right, top, bottom) {
        (true, _, true, _) => return Hit::TopLeft,
        (_, true, true, _) => return Hit::TopRight,
        (true, _, _, true) => return Hit::BottomLeft,
        (_, true, _, true) => return Hit::BottomRight,
        (true, _, _, _) => return Hit::Left,
        (_, true, _, _) => return Hit::Right,
        (_, _, true, _) => return Hit::Top,
        (_, _, _, true) => return Hit::Bottom,
        _ => {}
    }
    let caption = (CAPTION_HEIGHT * scale).round() as i32;
    let button = (BUTTON_WIDTH * scale).round() as i32;
    if y >= 0 && y < caption {
        if x < width - button * 3 {
            return Hit::Caption;
        }
        if x >= width - button * 2 && x < width - button {
            return Hit::Maximize;
        }
    }
    Hit::Client
}

#[cfg(windows)]
mod native {
    use super::*;
    use rune::raw_window_handle::RawWindowHandle;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::DwmDefWindowProc;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
    };
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static START_HIDDEN: AtomicBool = AtomicBool::new(false);
    static TRAY_RESIDENT: AtomicBool = AtomicBool::new(true);
    static FORCE_EXIT: AtomicBool = AtomicBool::new(false);
    static HOTKEY_CB: std::sync::OnceLock<fn(HotkeyAction)> = std::sync::OnceLock::new();
    static SHOW_CB: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();
    const SUBCLASS: usize = 0x4344_4348;
    const MOD_ALT: u32 = 0x0001;
    const MOD_CONTROL: u32 = 0x0002;
    const MOD_NOREPEAT: u32 = 0x4000;
    const VK_SPACE: u32 = 0x20;
    const VK_S: u32 = 0x53;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterHotKey(hwnd: HWND, id: i32, fs_modifiers: u32, vk: u32) -> i32;
        fn UnregisterHotKey(hwnd: HWND, id: i32) -> i32;
    }

    pub fn set_background_start(hidden: bool) {
        START_HIDDEN.store(hidden, Ordering::Release);
    }

    pub fn set_tray_resident(enabled: bool) {
        TRAY_RESIDENT.store(enabled, Ordering::Release);
    }

    fn window() -> HWND {
        WINDOW.load(Ordering::Acquire) as HWND
    }

    unsafe fn reveal_window(hwnd: HWND) {
        unsafe {
            START_HIDDEN.store(false, Ordering::Release);
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            } else {
                ShowWindow(hwnd, SW_SHOW);
            }
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            if let Some(cb) = SHOW_CB.get() {
                cb();
            }
        }
    }

    // The title bar is painted by Rune in the client area. Letting
    // DefWindowProc handle these messages draws the classic *inactive*
    // caption over it whenever focus leaves the window. Chromium's custom
    // frame follows the same rule: acknowledge activation without asking
    // User32 to repaint a system caption that this window does not have.
    fn custom_frame_paint_result(message: u32, minimized: bool) -> Option<LRESULT> {
        if minimized {
            // Windows still needs the native icon label when minimized.
            return None;
        }
        match message {
            WM_NCACTIVATE => Some(1),
            WM_NCPAINT => Some(0),
            _ => None,
        }
    }

    unsafe fn work_area(hwnd: HWND) -> Option<MONITORINFO> {
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            (GetMonitorInfoW(monitor, &mut info) != 0).then_some(info)
        }
    }

    unsafe extern "system" fn procedure(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        id: usize,
        _: usize,
    ) -> LRESULT {
        unsafe {
            if let Some(result) = custom_frame_paint_result(msg, IsIconic(hwnd) != 0) {
                return result;
            }
            match msg {
                WM_WINDOWPOSCHANGING => {
                    if START_HIDDEN.load(Ordering::Acquire) && lp != 0 {
                        let pos = &mut *(lp as *mut WINDOWPOS);
                        pos.flags &= !SWP_SHOWWINDOW;
                        pos.flags |= SWP_HIDEWINDOW | SWP_NOACTIVATE;
                    }
                }
                WM_CLOSE => {
                    if should_hide_on_close(
                        TRAY_RESIDENT.load(Ordering::Acquire),
                        FORCE_EXIT.load(Ordering::Acquire),
                    ) {
                        START_HIDDEN.store(true, Ordering::Release);
                        ShowWindow(hwnd, SW_HIDE);
                        return 0;
                    }
                }
                WM_CONDUIT_SHOW => {
                    reveal_window(hwnd);
                    return 0;
                }
                WM_CONDUIT_EXIT => {
                    START_HIDDEN.store(false, Ordering::Release);
                    FORCE_EXIT.store(true, Ordering::Release);
                    let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    return 0;
                }
                WM_NCCALCSIZE => {
                    // lp begins with RECT for both NCCALCSIZE forms. A maximized
                    // client must stop at the work area, not cover the taskbar.
                    if lp != 0 && IsZoomed(hwnd) != 0 {
                        if let Some(info) = work_area(hwnd) {
                            *(lp as *mut RECT) = info.rcWork;
                        }
                    }
                    return 0;
                }
                WM_GETMINMAXINFO => {
                    let result = DefSubclassProc(hwnd, msg, wp, lp);
                    if lp != 0 {
                        if let Some(info) = work_area(hwnd) {
                            let bounds = &mut *(lp as *mut MINMAXINFO);
                            bounds.ptMaxPosition.x = info.rcWork.left - info.rcMonitor.left;
                            bounds.ptMaxPosition.y = info.rcWork.top - info.rcMonitor.top;
                            bounds.ptMaxSize.x = info.rcWork.right - info.rcWork.left;
                            bounds.ptMaxSize.y = info.rcWork.bottom - info.rcWork.top;
                        }
                    }
                    return result;
                }
                WM_NCHITTEST => {
                    let mut point = POINT {
                        x: (lp as u16 as i16) as i32,
                        y: ((lp >> 16) as u16 as i16) as i32,
                    };
                    let mut rect = RECT::default();
                    if ScreenToClient(hwnd, &mut point) != 0 && GetClientRect(hwnd, &mut rect) != 0
                    {
                        let hit = hit_test(
                            point.x,
                            point.y,
                            rect.right,
                            rect.bottom,
                            GetDpiForWindow(hwnd),
                            IsZoomed(hwnd) != 0,
                        );
                        return match hit {
                            Hit::Client => HTCLIENT,
                            Hit::Caption => HTCAPTION,
                            Hit::Maximize => HTMAXBUTTON,
                            Hit::Left => HTLEFT,
                            Hit::Right => HTRIGHT,
                            Hit::Top => HTTOP,
                            Hit::Bottom => HTBOTTOM,
                            Hit::TopLeft => HTTOPLEFT,
                            Hit::TopRight => HTTOPRIGHT,
                            Hit::BottomLeft => HTBOTTOMLEFT,
                            Hit::BottomRight => HTBOTTOMRIGHT,
                        } as LRESULT;
                    }
                }
                WM_NCLBUTTONDOWN if wp == HTMAXBUTTON as usize => return 0,
                WM_NCLBUTTONUP if wp == HTMAXBUTTON as usize => {
                    toggle_maximize();
                    return 0;
                }
                WM_HOTKEY => {
                    if let Some(action) = hotkey_action_for(wp) {
                        reveal_window(hwnd);
                        if let Some(cb) = HOTKEY_CB.get() {
                            cb(action);
                        }
                        return 0;
                    }
                }
                WM_NCDESTROY => {
                    let _ = UnregisterHotKey(hwnd, HOTKEY_PALETTE_ID);
                    let _ = UnregisterHotKey(hwnd, HOTKEY_SHELF_ID);
                    RemoveWindowSubclass(hwnd, Some(procedure), id);
                    let _ = WINDOW.compare_exchange(
                        hwnd as isize,
                        0,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    );
                }
                _ => {}
            }
            // DWM still owns native caption hover/Snap affordances, Alt+Space,
            // drag/double-click, and non-client activation behavior.
            let mut result = 0;
            if DwmDefWindowProc(hwnd, msg, wp, lp, &mut result) != 0 {
                return result;
            }
            DefSubclassProc(hwnd, msg, wp, lp)
        }
    }

    unsafe fn hide_winit_helper_windows(main_hwnd: HWND) {
        unsafe {
            let mut main_pid = 0u32;
            let _ = GetWindowThreadProcessId(main_hwnd, &mut main_pid);
            if main_pid == 0 {
                return;
            }
            let cls: Vec<u16> = "Winit Thread Event Target\0".encode_utf16().collect();
            let mut cur: HWND = std::ptr::null_mut();
            loop {
                cur = FindWindowExW(std::ptr::null_mut(), cur, cls.as_ptr(), std::ptr::null());
                if cur.is_null() {
                    break;
                }
                let mut pid = 0u32;
                let _ = GetWindowThreadProcessId(cur, &mut pid);
                if pid == main_pid {
                    ShowWindow(cur, SW_HIDE);
                }
            }
        }
    }

    pub fn install(
        handle: &rune::WindowHandle,
        on_hotkey: fn(HotkeyAction),
        on_show: fn(),
    ) -> Result<(), String> {
        let _ = HOTKEY_CB.set(on_hotkey);
        let _ = SHOW_CB.set(on_show);
        handle
            .with_raw_handle(|raw| {
                let RawWindowHandle::Win32(raw) = raw.as_raw() else {
                    return Err("Not a Windows window".into());
                };
                let hwnd = raw.hwnd.get() as HWND;
                if window() == hwnd {
                    unsafe {
                        hide_winit_helper_windows(hwnd);
                        if START_HIDDEN.load(Ordering::Acquire) {
                            ShowWindow(hwnd, SW_HIDE);
                        }
                    }
                    return Ok(());
                }
                unsafe {
                    if SetWindowSubclass(hwnd, Some(procedure), SUBCLASS, 0) == 0 {
                        return Err("Could not install native caption".into());
                    }
                    // The client now paints the caption. Keeping WS_CAPTION makes
                    // DWM draw a second, faint set of native buttons over ours even
                    // though WM_NCCALCSIZE extends the client across that region.
                    // Retain THICKFRAME/SYSMENU/MINIMIZEBOX/MAXIMIZEBOX for native
                    // resize, taskbar, system-menu and Snap behavior.
                    let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                    SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_CAPTION as isize));
                    WINDOW.store(hwnd as isize, Ordering::Release);
                    let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
                    let _ = RegisterHotKey(hwnd, HOTKEY_PALETTE_ID, mods, VK_SPACE);
                    let _ = RegisterHotKey(hwnd, HOTKEY_SHELF_ID, mods, VK_S);
                    let mut flags =
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
                    if START_HIDDEN.load(Ordering::Acquire) {
                        flags |= SWP_HIDEWINDOW;
                    }
                    SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, flags);
                    hide_winit_helper_windows(hwnd);
                    if START_HIDDEN.load(Ordering::Acquire) {
                        ShowWindow(hwnd, SW_HIDE);
                    }
                }
                Ok(())
            })
            .unwrap_or_else(|_| Err("Native window is not ready".into()))
    }

    pub fn minimize() {
        let hwnd = window();
        if !hwnd.is_null() {
            unsafe {
                ShowWindow(hwnd, SW_MINIMIZE);
            }
        }
    }

    pub fn toggle_maximize() {
        let hwnd = window();
        if !hwnd.is_null() {
            unsafe {
                ShowWindow(
                    hwnd,
                    if IsZoomed(hwnd) != 0 {
                        SW_RESTORE
                    } else {
                        SW_MAXIMIZE
                    },
                );
            }
        }
    }

    pub fn close() {
        let hwnd = window();
        if !hwnd.is_null() {
            unsafe {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn custom_caption_never_falls_back_to_classic_inactive_paint() {
            assert_eq!(custom_frame_paint_result(WM_NCACTIVATE, false), Some(1));
            assert_eq!(custom_frame_paint_result(WM_NCPAINT, false), Some(0));
            assert_eq!(custom_frame_paint_result(WM_NCACTIVATE, true), None);
            assert_eq!(custom_frame_paint_result(WM_NCPAINT, true), None);
            assert_eq!(custom_frame_paint_result(WM_NCHITTEST, false), None);
        }
    }
}

#[cfg(windows)]
pub use native::{
    close, install, minimize, set_background_start, set_tray_resident, toggle_maximize,
};
#[cfg(not(windows))]
pub fn set_background_start(_: bool) {}
#[cfg(not(windows))]
pub fn set_tray_resident(_: bool) {}
#[cfg(not(windows))]
pub fn minimize() {}
#[cfg(not(windows))]
pub fn toggle_maximize() {}
#[cfg(not(windows))]
pub fn close() {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caption_buttons_resize_edges_and_snap_zone_share_dpi_geometry() {
        for dpi in [96, 120, 144, 192] {
            let scale = dpi as f32 / 96.0;
            let px = |n: f32| (n * scale).round() as i32;
            let hit = |x: f32, y: f32| hit_test(px(x), px(y), px(1000.0), px(700.0), dpi, false);
            assert_eq!(hit(150.0, 20.0), Hit::Caption);
            assert_eq!(hit(1000.0 - BUTTON_WIDTH * 1.5, 20.0), Hit::Maximize);
            assert_eq!(hit(1000.0 - BUTTON_WIDTH * 2.5, 20.0), Hit::Client);
            assert_eq!(hit(1000.0 - BUTTON_WIDTH * 0.5, 20.0), Hit::Client);
            assert_eq!(hit(2.0, 2.0), Hit::TopLeft);
            assert_eq!(hit(998.0, 698.0), Hit::BottomRight);
            assert_eq!(hit(150.0, 100.0), Hit::Client);
            assert_eq!(
                hit_test(2, 2, px(1000.0), px(700.0), dpi, true),
                Hit::Caption
            );
        }
    }

    #[test]
    fn hotkey_id_mapping_is_stable() {
        assert_eq!(hotkey_action_for(1), Some(HotkeyAction::CommandPalette));
        assert_eq!(hotkey_action_for(2), Some(HotkeyAction::Shelf));
        assert_eq!(hotkey_action_for(99), None);
    }

    #[test]
    fn tray_residency_hides_on_close_until_explicit_exit() {
        assert!(should_hide_on_close(true, false));
        assert!(!should_hide_on_close(true, true));
        assert!(!should_hide_on_close(false, false));
    }
}
