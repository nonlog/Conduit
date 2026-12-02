//! Modern Windows 11 Fluent DWM tray flyout menu for Conduit.
//!
//! Replaces legacy Win32 `CreatePopupMenu`/`TrackPopupMenu` with a Per-Monitor-DPI-v2
//! hardware-rounded (`DWMWCP_ROUND`) popup window featuring analytical SDF anti-aliased
//! vector icons, rounded hover pills, Direct2D + DirectWrite `Segoe UI Variable Text`
//! grayscale subpixel typography, and a live peer connection header.

use std::cell::RefCell;
use std::f32::consts::PI;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows::core::PCWSTR;
use windows::Win32::Foundation::RECT as WinRect;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PIXEL_GEOMETRY_FLAT, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC as WinHdc;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint,
    GetMonitorInfoW, InvalidateRect, MonitorFromPoint, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const FLYOUT_CLASS: &str = "ConduitTrayFlyout";
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_BORDER_COLOR: u32 = 34;
const DWMWCP_ROUND: i32 = 2;
const TME_LEAVE: u32 = 0x0000_0002;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

const VK_RETURN_KEY: usize = 0x0D;
const VK_ESCAPE_KEY: usize = 0x1B;
const VK_SPACE_KEY: usize = 0x20;
const VK_UP_KEY: usize = 0x26;
const VK_DOWN_KEY: usize = 0x28;

#[repr(C)]
struct TrackMouseEventStruct {
    cb_size: u32,
    dw_flags: u32,
    hwnd_track: HWND,
    dw_hover_time: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn TrackMouseEvent(lp_event_track: *mut TrackMouseEventStruct) -> i32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconKind {
    AppWindow,
    Folder,
    ShareLink,
    Pause,
    Play,
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    Linked,
    Connecting,
    Paused,
    Idle,
}

#[derive(Clone, Debug)]
pub struct FlyoutItem {
    pub id: usize,
    pub label: String,
    pub hint: String,
    pub icon: IconKind,
    pub danger: bool,
    pub separator_before: bool,
}

#[derive(Clone, Debug)]
pub struct FlyoutModel {
    pub status_label: String,
    pub status_tone: StatusTone,
    pub light_theme: bool,
    pub items: Vec<FlyoutItem>,
}

#[derive(Clone, Copy, Debug)]
struct RowRect {
    item_idx: usize,
    top: i32,
    bottom: i32,
}

#[derive(Clone, Debug)]
struct FlyoutLayout {
    width: i32,
    height: i32,
    pad: i32,
    header_top: i32,
    header_bottom: i32,
    rows: Vec<RowRect>,
    dividers: Vec<i32>,
}

struct ActiveFlyout {
    hwnd: HWND,
    owner_hwnd: HWND,
    icon: HICON,
    dpi: u32,
    model: FlyoutModel,
    layout: FlyoutLayout,
    hovered: Option<usize>,
    header_hovered: bool,
    tracking_leave: bool,
}

struct DWriteEngine {
    dwrite: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
}

thread_local! {
    static ACTIVE: RefCell<Option<ActiveFlyout>> = const { RefCell::new(None) };
    static DWRITE: RefCell<Option<DWriteEngine>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy)]
struct Rgb(u8, u8, u8);

impl Rgb {
    const fn colorref(self) -> u32 {
        (self.0 as u32) | ((self.1 as u32) << 8) | ((self.2 as u32) << 16)
    }

    const fn bgra(self) -> u32 {
        (self.2 as u32) | ((self.1 as u32) << 8) | ((self.0 as u32) << 16) | 0xFF00_0000
    }

    const fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: (self.0 as f32) / 255.0,
            g: (self.1 as f32) / 255.0,
            b: (self.2 as f32) / 255.0,
            a: 1.0,
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    bg: Rgb,
    header_bg: Rgb,
    hover_bg: Rgb,
    danger_hover_bg: Rgb,
    border: Rgb,
    divider: Rgb,
    text: Rgb,
    muted: Rgb,
    icon: Rgb,
    accent: Rgb,
    danger: Rgb,
    dot_linked: Rgb,
    dot_connecting: Rgb,
    dot_paused: Rgb,
    dot_idle: Rgb,
}

fn palette(light: bool) -> Palette {
    if light {
        Palette {
            bg: Rgb(249, 250, 252),
            header_bg: Rgb(239, 243, 248),
            hover_bg: Rgb(232, 237, 243),
            danger_hover_bg: Rgb(254, 226, 226),
            border: Rgb(214, 221, 230),
            divider: Rgb(226, 232, 240),
            text: Rgb(15, 23, 42),
            muted: Rgb(100, 116, 139),
            icon: Rgb(51, 65, 85),
            accent: Rgb(13, 148, 136),
            danger: Rgb(220, 38, 38),
            dot_linked: Rgb(16, 185, 129),
            dot_connecting: Rgb(14, 165, 233),
            dot_paused: Rgb(217, 119, 6),
            dot_idle: Rgb(148, 163, 184),
        }
    } else {
        Palette {
            bg: Rgb(30, 34, 40),
            header_bg: Rgb(38, 44, 52),
            hover_bg: Rgb(46, 53, 63),
            danger_hover_bg: Rgb(58, 34, 39),
            border: Rgb(54, 61, 72),
            divider: Rgb(46, 52, 62),
            text: Rgb(241, 245, 249),
            muted: Rgb(139, 149, 165),
            icon: Rgb(190, 200, 214),
            accent: Rgb(45, 212, 191),
            danger: Rgb(248, 113, 113),
            dot_linked: Rgb(52, 211, 153),
            dot_connecting: Rgb(56, 189, 248),
            dot_paused: Rgb(245, 158, 11),
            dot_idle: Rgb(100, 116, 139),
        }
    }
}

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value
        .as_ref()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn px(dip: f32, dpi: u32) -> i32 {
    ((dip * (dpi.max(96) as f32)) / 96.0).round() as i32
}

fn compute_layout(model: &FlyoutModel, dpi: u32) -> FlyoutLayout {
    let width = px(268.0, dpi);
    let pad = px(6.0, dpi);
    let header_h = px(44.0, dpi);
    let row_h = px(36.0, dpi);
    let gap = px(5.0, dpi);
    let div_h = px(9.0, dpi);

    let header_top = pad;
    let header_bottom = header_top + header_h;
    let mut y = header_bottom + gap;
    let mut rows = Vec::with_capacity(model.items.len());
    let mut dividers = Vec::new();

    for (idx, item) in model.items.iter().enumerate() {
        if item.separator_before {
            dividers.push(y + div_h / 2);
            y += div_h;
        }
        rows.push(RowRect {
            item_idx: idx,
            top: y,
            bottom: y + row_h,
        });
        y += row_h + px(1.0, dpi);
    }

    let height = y + pad - px(1.0, dpi);
    FlyoutLayout {
        width,
        height,
        pad,
        header_top,
        header_bottom,
        rows,
        dividers,
    }
}

pub fn read_peer_status(config_dir: Option<&Path>, paused: bool) -> (String, StatusTone) {
    if paused {
        return ("Paused".into(), StatusTone::Paused);
    }
    let Some(dir) = config_dir else {
        return ("Ready".into(), StatusTone::Idle);
    };
    let Ok(raw) = std::fs::read_to_string(dir.join("status.txt")) else {
        return ("Ready".into(), StatusTone::Idle);
    };
    let mut state = "";
    let mut peer = "";
    let mut path = "";
    for line in raw.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "state" => state = v.trim(),
                "peer_name" => peer = v.trim(),
                "path" => path = v.trim(),
                _ => {}
            }
        }
    }
    match state {
        "linked" => {
            let dev = if peer.is_empty() { "Phone" } else { peer };
            let short_dev: String = dev.chars().take(14).collect();
            let route = match path {
                "lan" => "LAN",
                "usb" => "USB",
                "iroh" => "Direct",
                "relay" => "Relay",
                _ => "",
            };
            let label = if route.is_empty() {
                short_dev
            } else {
                format!("{short_dev} · {route}")
            };
            (label, StatusTone::Linked)
        }
        "connecting" => ("Connecting...".into(), StatusTone::Connecting),
        _ => ("Standby".into(), StatusTone::Idle),
    }
}

struct Canvas<'a> {
    buf: &'a mut [u32],
    w: i32,
    h: i32,
}

impl<'a> Canvas<'a> {
    fn clear(&mut self, color: Rgb) {
        self.buf.fill(color.bgra());
    }

    fn blend(&mut self, x: i32, y: i32, color: Rgb, alpha: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || alpha <= 0.0 {
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        let idx = (y * self.w + x) as usize;
        let dst = self.buf[idx];
        let db = (dst & 0xFF) as f32;
        let dg = ((dst >> 8) & 0xFF) as f32;
        let dr = ((dst >> 16) & 0xFF) as f32;
        let ob = (db + (color.2 as f32 - db) * a).round() as u32;
        let og = (dg + (color.1 as f32 - dg) * a).round() as u32;
        let or = (dr + (color.0 as f32 - dr) * a).round() as u32;
        self.buf[idx] = ob | (og << 8) | (or << 16) | 0xFF00_0000;
    }

    fn fill_round_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, c: Rgb, op: f32) {
        let min_x = (x0.floor() as i32 - 1).max(0);
        let max_x = (x1.ceil() as i32 + 1).min(self.w - 1);
        let min_y = (y0.floor() as i32 - 1).max(0);
        let max_y = (y1.ceil() as i32 + 1).min(self.h - 1);
        let cx = (x0 + x1) * 0.5;
        let cy = (y0 + y1) * 0.5;
        let hx = (x1 - x0) * 0.5 - r;
        let hy = (y1 - y0) * 0.5 - r;
        for py in min_y..=max_y {
            for px_i in min_x..=max_x {
                let dx = ((px_i as f32 + 0.5) - cx).abs() - hx;
                let dy = ((py as f32 + 0.5) - cy).abs() - hy;
                let out = (dx.max(0.0).hypot(dy.max(0.0))) + dx.max(dy).min(0.0) - r;
                let cov = (0.5 - out).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px_i, py, c, cov * op);
                }
            }
        }
    }

    fn stroke_round_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, ht: f32, c: Rgb) {
        let min_x = (x0.floor() as i32 - 3).max(0);
        let max_x = (x1.ceil() as i32 + 3).min(self.w - 1);
        let min_y = (y0.floor() as i32 - 3).max(0);
        let max_y = (y1.ceil() as i32 + 3).min(self.h - 1);
        let cx = (x0 + x1) * 0.5;
        let cy = (y0 + y1) * 0.5;
        let hx = (x1 - x0) * 0.5 - r;
        let hy = (y1 - y0) * 0.5 - r;
        for py in min_y..=max_y {
            for px_i in min_x..=max_x {
                let dx = ((px_i as f32 + 0.5) - cx).abs() - hx;
                let dy = ((py as f32 + 0.5) - cy).abs() - hy;
                let sd = (dx.max(0.0).hypot(dy.max(0.0))) + dx.max(dy).min(0.0) - r;
                let cov = (0.5 - (sd.abs() - ht)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px_i, py, c, cov);
                }
            }
        }
    }

    fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Rgb) {
        let min_x = ((cx - r).floor() as i32 - 1).max(0);
        let max_x = ((cx + r).ceil() as i32 + 1).min(self.w - 1);
        let min_y = ((cy - r).floor() as i32 - 1).max(0);
        let max_y = ((cy + r).ceil() as i32 + 1).min(self.h - 1);
        for py in min_y..=max_y {
            for px_i in min_x..=max_x {
                let d = ((px_i as f32 + 0.5) - cx).hypot((py as f32 + 0.5) - cy) - r;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px_i, py, c, cov);
                }
            }
        }
    }

    fn stroke_seg(&mut self, ax: f32, ay: f32, bx: f32, by: f32, ht: f32, c: Rgb) {
        let min_x = (ax.min(bx).floor() as i32 - 3).max(0);
        let max_x = (ax.max(bx).ceil() as i32 + 3).min(self.w - 1);
        let min_y = (ay.min(by).floor() as i32 - 3).max(0);
        let max_y = (ay.max(by).ceil() as i32 + 3).min(self.h - 1);
        let vx = bx - ax;
        let vy = by - ay;
        let len2 = (vx * vx + vy * vy).max(1e-5);
        for py in min_y..=max_y {
            for px_i in min_x..=max_x {
                let wx = (px_i as f32 + 0.5) - ax;
                let wy = (py as f32 + 0.5) - ay;
                let t = ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0);
                let dist = (wx - vx * t).hypot(wy - vy * t) - ht;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px_i, py, c, cov);
                }
            }
        }
    }

    fn stroke_power_arc(&mut self, cx: f32, cy: f32, r: f32, ht: f32, c: Rgb) {
        let min_x = ((cx - r).floor() as i32 - 3).max(0);
        let max_x = ((cx + r).ceil() as i32 + 3).min(self.w - 1);
        let min_y = ((cy - r).floor() as i32 - 3).max(0);
        let max_y = ((cy + r).ceil() as i32 + 3).min(self.h - 1);
        let gap_rad = 0.72f32;
        let c1x = cx + r * (-PI * 0.5 - gap_rad).cos();
        let c1y = cy + r * (-PI * 0.5 - gap_rad).sin();
        let c2x = cx + r * (-PI * 0.5 + gap_rad).cos();
        let c2y = cy + r * (-PI * 0.5 + gap_rad).sin();
        for py in min_y..=max_y {
            for px_i in min_x..=max_x {
                let fx = px_i as f32 + 0.5;
                let fy = py as f32 + 0.5;
                let dx = fx - cx;
                let dy = fy - cy;
                let mut diff = dy.atan2(dx) - (-PI * 0.5);
                while diff > PI {
                    diff -= 2.0 * PI;
                }
                while diff < -PI {
                    diff += 2.0 * PI;
                }
                let dist = if diff.abs() >= gap_rad {
                    (dx.hypot(dy) - r).abs() - ht
                } else {
                    let d1 = (fx - c1x).hypot(fy - c1y);
                    let d2 = (fx - c2x).hypot(fy - c2y);
                    d1.min(d2) - ht
                };
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px_i, py, c, cov);
                }
            }
        }
    }

    fn draw_icon(&mut self, kind: IconKind, cx: f32, cy: f32, s: f32, c: Rgb) {
        let ht = (0.76 * s).max(0.65);
        match kind {
            IconKind::AppWindow => {
                let w = 6.2 * s;
                let h = 5.2 * s;
                self.stroke_round_rect(cx - w, cy - h, cx + w, cy + h, 1.8 * s, ht, c);
                self.stroke_seg(cx - w, cy - 1.8 * s, cx + w, cy - 1.8 * s, ht * 0.9, c);
            }
            IconKind::Folder => {
                let w = 6.4 * s;
                let h = 4.6 * s;
                self.stroke_round_rect(cx - w, cy - h + 1.2 * s, cx + w, cy + h, 1.6 * s, ht, c);
                self.stroke_seg(cx - w + 1.0 * s, cy - h, cx - 1.2 * s, cy - h, ht, c);
                self.stroke_seg(cx - 1.2 * s, cy - h, cx + 0.4 * s, cy - h + 1.2 * s, ht, c);
            }
            IconKind::ShareLink => {
                let r = 5.4 * s;
                let a = 3.5 * s;
                let b = 4.2 * s;
                self.stroke_seg(cx - a, cy + a, cx + b, cy - b, ht, c);
                self.stroke_seg(cx + 0.2 * s, cy - b, cx + b, cy - b, ht, c);
                self.stroke_seg(cx + b, cy - b, cx + b, cy - 0.2 * s, ht, c);
                self.stroke_seg(cx - r, cy - 2.0 * s, cx - r, cy + r, ht, c);
                self.stroke_seg(cx - r, cy + r, cx + 2.0 * s, cy + r, ht, c);
            }
            IconKind::Pause => {
                let dx = 2.4 * s;
                let dy = 4.8 * s;
                self.stroke_seg(cx - dx, cy - dy, cx - dx, cy + dy, ht * 1.25, c);
                self.stroke_seg(cx + dx, cy - dy, cx + dx, cy + dy, ht * 1.25, c);
            }
            IconKind::Play => {
                let x0 = cx - 3.2 * s;
                let x1 = cx + 4.4 * s;
                let y0 = cy - 4.6 * s;
                let y1 = cy + 4.6 * s;
                self.stroke_seg(x0, y0, x1, cy, ht * 1.1, c);
                self.stroke_seg(x1, cy, x0, y1, ht * 1.1, c);
                self.stroke_seg(x0, y1, x0, y0, ht * 1.1, c);
            }
            IconKind::Power => {
                self.stroke_power_arc(cx, cy + 0.5 * s, 5.2 * s, ht, c);
                self.stroke_seg(cx, cy - 5.6 * s, cx, cy - 0.4 * s, ht, c);
            }
        }
    }

    fn draw_divider(&mut self, y: i32, x0: i32, x1: i32, c: Rgb) {
        if y < 0 || y >= self.h {
            return;
        }
        let start = x0.clamp(0, self.w);
        let end = x1.clamp(0, self.w);
        for x in start..end {
            self.buf[(y * self.w + x) as usize] = c.bgra();
        }
    }
}

fn render_backdrop(state: &ActiveFlyout, pixels: &mut [u32], measured_status_w: Option<f32>) {
    let pal = palette(state.model.light_theme);
    let scale = (state.dpi.max(96) as f32) / 96.0;
    let mut cv = Canvas {
        buf: pixels,
        w: state.layout.width,
        h: state.layout.height,
    };
    cv.clear(pal.bg);

    let hx0 = state.layout.pad as f32;
    let hx1 = (state.layout.width - state.layout.pad) as f32;
    let header_fill = if state.header_hovered {
        pal.hover_bg
    } else {
        pal.header_bg
    };
    cv.fill_round_rect(
        hx0,
        state.layout.header_top as f32,
        hx1,
        state.layout.header_bottom as f32,
        8.0 * scale,
        header_fill,
        1.0,
    );

    let dot_color = match state.model.status_tone {
        StatusTone::Linked => pal.dot_linked,
        StatusTone::Connecting => pal.dot_connecting,
        StatusTone::Paused => pal.dot_paused,
        StatusTone::Idle => pal.dot_idle,
    };
    let h_cy = (state.layout.header_top + state.layout.header_bottom) as f32 * 0.5;
    let status_w_px = measured_status_w.unwrap_or_else(|| {
        let chars = state.model.status_label.chars().count() as f32;
        chars * 7.2 * scale
    });
    let right_edge = (state.layout.width - state.layout.pad - px(11.0, state.dpi)) as f32;
    let dot_x = right_edge - status_w_px - 7.5 * scale;
    cv.fill_circle(dot_x, h_cy, 3.4 * scale, dot_color);

    for &div_y in &state.layout.dividers {
        let inset = px(14.0, state.dpi);
        cv.draw_divider(div_y, inset, state.layout.width - inset, pal.divider);
    }

    for row in &state.layout.rows {
        let item = &state.model.items[row.item_idx];
        let is_hover = state.hovered == Some(row.item_idx);
        if is_hover {
            let pill_c = if item.danger {
                pal.danger_hover_bg
            } else {
                pal.hover_bg
            };
            cv.fill_round_rect(
                hx0,
                row.top as f32,
                hx1,
                row.bottom as f32,
                7.0 * scale,
                pill_c,
                1.0,
            );
        }
        let icon_c = if item.danger && is_hover {
            pal.danger
        } else if row.item_idx == 0 {
            pal.accent
        } else {
            pal.icon
        };
        let icx = hx0 + 17.0 * scale;
        let icy = (row.top + row.bottom) as f32 * 0.5;
        cv.draw_icon(item.icon, icx, icy, scale, icon_c);
    }
}

unsafe fn init_dwrite_engine() -> Option<DWriteEngine> {
    let factory: ID2D1Factory =
        D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
    let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_IGNORE,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        usage: D2D1_RENDER_TARGET_USAGE_NONE,
        minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
    };
    let rt = factory.CreateDCRenderTarget(&props).ok()?;
    rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    if let Ok(params) = dwrite.CreateCustomRenderingParams(
        1.8,
        0.5,
        0.0,
        DWRITE_PIXEL_GEOMETRY_FLAT,
        DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
    ) {
        rt.SetTextRenderingParams(&params);
    }
    Some(DWriteEngine { dwrite, rt })
}

unsafe fn make_text_format(
    dwrite: &IDWriteFactory,
    size_px: f32,
    weight: DWRITE_FONT_WEIGHT,
    align: DWRITE_TEXT_ALIGNMENT,
) -> Option<IDWriteTextFormat> {
    let locale = wide("en-us");
    let primary = wide("Segoe UI Variable Text");
    let fallback = wide("Segoe UI");
    let fmt = dwrite
        .CreateTextFormat(
            PCWSTR(primary.as_ptr()),
            Option::<&IDWriteFontCollection>::None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size_px,
            PCWSTR(locale.as_ptr()),
        )
        .or_else(|_| {
            dwrite.CreateTextFormat(
                PCWSTR(fallback.as_ptr()),
                Option::<&IDWriteFontCollection>::None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size_px,
                PCWSTR(locale.as_ptr()),
            )
        })
        .ok()?;
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    Some(fmt)
}

unsafe fn measure_dwrite_width(
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
) -> Option<f32> {
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let layout = dwrite.CreateTextLayout(&utf16, fmt, 400.0, 64.0).ok()?;
    let mut metrics = DWRITE_TEXT_METRICS::default();
    layout.GetMetrics(&mut metrics).ok()?;
    Some(metrics.widthIncludingTrailingWhitespace)
}

unsafe fn draw_dwrite_text(
    rt: &ID2D1DCRenderTarget,
    fmt: &IDWriteTextFormat,
    text: &str,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    color: Rgb,
) {
    let col = color.d2d();
    let Ok(brush) = rt.CreateSolidColorBrush(&col, None) else {
        return;
    };
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let rect = D2D_RECT_F {
        left: left as f32,
        top: top as f32,
        right: right as f32,
        bottom: bottom as f32,
    };
    rt.DrawText(
        &utf16,
        fmt,
        &rect,
        &brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}

unsafe fn paint_flyout(hwnd: HWND, state: &ActiveFlyout) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let screen_dc = BeginPaint(hwnd, &mut ps);
    if screen_dc.is_null() {
        return;
    }
    let w = state.layout.width;
    let h = state.layout.height;
    let mem_dc = CreateCompatibleDC(screen_dc);
    if !mem_dc.is_null() && w > 0 && h > 0 {
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut core::ffi::c_void = null_mut();
        let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if !dib.is_null() && !bits.is_null() {
            let old_bmp = SelectObject(mem_dc, dib as HGDIOBJ);
            let pal = palette(state.model.light_theme);
            let dpi = state.dpi;
            let scale = (dpi.max(96) as f32) / 96.0;

            DWRITE.with(|cell| {
                let mut eng_opt = cell.borrow_mut();
                if eng_opt.is_none() {
                    *eng_opt = init_dwrite_engine();
                }
                let Some(eng) = eng_opt.as_ref() else {
                    let slice =
                        std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
                    render_backdrop(state, slice, None);
                    return;
                };

                let fmt_title = make_text_format(
                    &eng.dwrite,
                    13.2 * scale,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                );
                let fmt_row = make_text_format(
                    &eng.dwrite,
                    13.2 * scale,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                );
                let fmt_small = make_text_format(
                    &eng.dwrite,
                    11.5 * scale,
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                );

                let exact_status_w = fmt_small.as_ref().and_then(|f| {
                    measure_dwrite_width(&eng.dwrite, f, &state.model.status_label)
                });

                let slice = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
                render_backdrop(state, slice, exact_status_w);

                if !state.icon.is_null() {
                    let ico_sz = px(16.0, dpi);
                    let ico_x = state.layout.pad + px(11.0, dpi);
                    let ico_y =
                        (state.layout.header_top + state.layout.header_bottom - ico_sz) / 2;
                    let _ = DrawIconEx(
                        mem_dc,
                        ico_x,
                        ico_y,
                        state.icon,
                        ico_sz,
                        ico_sz,
                        0,
                        null_mut(),
                        DI_NORMAL,
                    );
                }

                let sub_rect = WinRect {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                };
                if eng.rt.BindDC(WinHdc(mem_dc as *mut _), &sub_rect).is_ok() {
                    eng.rt.BeginDraw();
                    if let Some(ref f_title) = fmt_title {
                        draw_dwrite_text(
                            &eng.rt,
                            f_title,
                            "Conduit",
                            state.layout.pad + px(34.0, dpi),
                            state.layout.header_top,
                            w / 2 + px(6.0, dpi),
                            state.layout.header_bottom,
                            pal.text,
                        );
                    }
                    if let Some(ref f_small) = fmt_small {
                        let status_c = match state.model.status_tone {
                            StatusTone::Linked => pal.dot_linked,
                            StatusTone::Connecting => pal.dot_connecting,
                            StatusTone::Paused => pal.dot_paused,
                            StatusTone::Idle => pal.muted,
                        };
                        draw_dwrite_text(
                            &eng.rt,
                            f_small,
                            &state.model.status_label,
                            w / 2 - px(24.0, dpi),
                            state.layout.header_top,
                            w - state.layout.pad - px(11.0, dpi),
                            state.layout.header_bottom,
                            status_c,
                        );
                    }
                    for row in &state.layout.rows {
                        let item = &state.model.items[row.item_idx];
                        let hovered = state.hovered == Some(row.item_idx);
                        let row_fmt = if row.item_idx == 0 {
                            fmt_title.as_ref()
                        } else {
                            fmt_row.as_ref()
                        };
                        let txt_c = if item.danger && hovered {
                            pal.danger
                        } else {
                            pal.text
                        };
                        let right_limit = if item.hint.is_empty() {
                            w - state.layout.pad - px(10.0, dpi)
                        } else {
                            w - state.layout.pad - px(90.0, dpi)
                        };
                        if let Some(f) = row_fmt {
                            draw_dwrite_text(
                                &eng.rt,
                                f,
                                &item.label,
                                state.layout.pad + px(34.0, dpi),
                                row.top,
                                right_limit,
                                row.bottom,
                                txt_c,
                            );
                        }
                        if !item.hint.is_empty() {
                            if let Some(ref f_small) = fmt_small {
                                draw_dwrite_text(
                                    &eng.rt,
                                    f_small,
                                    &item.hint,
                                    right_limit,
                                    row.top,
                                    w - state.layout.pad - px(11.0, dpi),
                                    row.bottom,
                                    pal.muted,
                                );
                            }
                        }
                    }
                    let _ = eng.rt.EndDraw(None, None);
                }
            });

            let _ = BitBlt(screen_dc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
            SelectObject(mem_dc, old_bmp);
            DeleteObject(dib as HGDIOBJ);
        } else if !dib.is_null() {
            DeleteObject(dib as HGDIOBJ);
        }
        DeleteDC(mem_dc);
    }
    EndPaint(hwnd, &ps);
}

fn hit_test_item(layout: &FlyoutLayout, x: i32, y: i32) -> (Option<usize>, bool) {
    if x < layout.pad || x > layout.width - layout.pad {
        return (None, false);
    }
    if y >= layout.header_top && y < layout.header_bottom {
        return (None, true);
    }
    for row in &layout.rows {
        if y >= row.top && y < row.bottom {
            return (Some(row.item_idx), false);
        }
    }
    (None, false)
}

pub unsafe fn dismiss() {
    let existing = ACTIVE.with(|cell| cell.borrow_mut().take());
    if let Some(st) = existing {
        if IsWindow(st.hwnd) != 0 {
            let _ = DestroyWindow(st.hwnd);
        }
    }
}

pub unsafe fn show(owner_hwnd: HWND, icon: HICON, model: FlyoutModel) {
    dismiss();
    let per_mon = (-4isize) as DPI_AWARENESS_CONTEXT;
    let prev_dpi_ctx = SetThreadDpiAwarenessContext(per_mon);

    let instance = GetModuleHandleW(null());
    let cls = wide(FLYOUT_CLASS);
    let mut wc: WNDCLASSW = std::mem::zeroed();
    wc.style = CS_DROPSHADOW;
    wc.lpfnWndProc = Some(flyout_proc);
    wc.hInstance = instance;
    wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
    wc.lpszClassName = cls.as_ptr();
    let _ = RegisterClassW(&wc);

    let mut cursor = POINT::default();
    if GetCursorPos(&mut cursor) == 0 {
        cursor = POINT { x: 960, y: 980 };
    }

    let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let has_mi = GetMonitorInfoW(monitor, &mut mi) != 0;

    let initial_dpi = GetDpiForSystem().max(96);
    let layout = compute_layout(&model, initial_dpi);

    let (x, y) = if has_mi {
        let work = mi.rcWork;
        let margin = px(8.0, initial_dpi);
        let pos_x = (cursor.x - layout.width / 2)
            .max(work.left + margin)
            .min((work.right - layout.width - margin).max(work.left));
        let pos_y = if cursor.y + layout.height + margin > work.bottom {
            (cursor.y - layout.height - margin).max(work.top + margin)
        } else {
            cursor.y + margin
        };
        (pos_x, pos_y)
    } else {
        (cursor.x - layout.width / 2, cursor.y - layout.height - 8)
    };

    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        cls.as_ptr(),
        cls.as_ptr(),
        WS_POPUP,
        x,
        y,
        layout.width,
        layout.height,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );

    if hwnd.is_null() {
        if !prev_dpi_ctx.is_null() {
            SetThreadDpiAwarenessContext(prev_dpi_ctx);
        }
        return;
    }

    let win_dpi = GetDpiForWindow(hwnd).max(96);
    let final_layout = if win_dpi != initial_dpi {
        compute_layout(&model, win_dpi)
    } else {
        layout
    };

    let pal = palette(model.light_theme);
    let dark_mode: i32 = if model.light_theme { 0 } else { 1 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
        &dark_mode as *const _ as *const _,
        4,
    );
    let corner_pref: i32 = DWMWCP_ROUND;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        &corner_pref as *const _ as *const _,
        4,
    );
    let border_ref: u32 = pal.border.colorref();
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        &border_ref as *const _ as *const _,
        4,
    );

    ACTIVE.with(|cell| {
        *cell.borrow_mut() = Some(ActiveFlyout {
            hwnd,
            owner_hwnd,
            icon,
            dpi: win_dpi,
            model,
            layout: final_layout.clone(),
            hovered: None,
            header_hovered: false,
            tracking_leave: false,
        });
    });

    SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        x,
        y,
        final_layout.width,
        final_layout.height,
        SWP_SHOWWINDOW,
    );
    ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);

    if !prev_dpi_ctx.is_null() {
        SetThreadDpiAwarenessContext(prev_dpi_ctx);
    }
}

unsafe extern "system" fn flyout_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            ACTIVE.with(|cell| {
                if let Some(st) = cell.borrow().as_ref() {
                    if st.hwnd == hwnd {
                        paint_flyout(hwnd, st);
                    }
                }
            });
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam as u16 as i16) as i32;
            let y = ((lparam >> 16) as u16 as i16) as i32;
            let mut changed = false;
            ACTIVE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if st.hwnd == hwnd {
                        if !st.tracking_leave {
                            let mut tme = TrackMouseEventStruct {
                                cb_size: std::mem::size_of::<TrackMouseEventStruct>() as u32,
                                dw_flags: TME_LEAVE,
                                hwnd_track: hwnd,
                                dw_hover_time: 0,
                            };
                            if TrackMouseEvent(&mut tme) != 0 {
                                st.tracking_leave = true;
                            }
                        }
                        let (hit, hdr) = hit_test_item(&st.layout, x, y);
                        if st.hovered != hit || st.header_hovered != hdr {
                            st.hovered = hit;
                            st.header_hovered = hdr;
                            changed = true;
                        }
                    }
                }
            });
            if changed {
                let _ = InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_MOUSELEAVE_MSG => {
            let mut changed = false;
            ACTIVE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if st.hwnd == hwnd {
                        st.tracking_leave = false;
                        if st.hovered.is_some() || st.header_hovered {
                            st.hovered = None;
                            st.header_hovered = false;
                            changed = true;
                        }
                    }
                }
            });
            if changed {
                let _ = InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_SETCURSOR => {
            let is_interactive = ACTIVE.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .is_some_and(|st| st.hovered.is_some() || st.header_hovered)
            });
            let cur = LoadCursorW(
                null_mut(),
                if is_interactive { IDC_HAND } else { IDC_ARROW },
            );
            SetCursor(cur);
            1
        }
        WM_LBUTTONUP => {
            let x = (lparam as u16 as i16) as i32;
            let y = ((lparam >> 16) as u16 as i16) as i32;
            let target = ACTIVE.with(|cell| {
                let borrow = cell.borrow();
                let st = borrow.as_ref()?;
                if st.hwnd != hwnd {
                    return None;
                }
                let (hit, hdr) = hit_test_item(&st.layout, x, y);
                if let Some(idx) = hit {
                    Some((st.owner_hwnd, st.model.items[idx].id))
                } else if hdr && !st.model.items.is_empty() {
                    Some((st.owner_hwnd, st.model.items[0].id))
                } else {
                    None
                }
            });
            dismiss();
            if let Some((owner, cmd)) = target {
                let _ = PostMessageW(owner, WM_COMMAND, cmd, 0);
            }
            0
        }
        WM_KEYDOWN => {
            let vk = wparam & 0xFFFF;
            if vk == VK_ESCAPE_KEY {
                dismiss();
                return 0;
            }
            if vk == VK_DOWN_KEY || vk == VK_UP_KEY {
                let mut changed = false;
                ACTIVE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        let count = st.model.items.len();
                        if count > 0 {
                            let next = match (st.hovered, vk == VK_DOWN_KEY) {
                                (None, true) => 0,
                                (None, false) => count - 1,
                                (Some(i), true) => (i + 1) % count,
                                (Some(i), false) => (i + count - 1) % count,
                            };
                            st.hovered = Some(next);
                            changed = true;
                        }
                    }
                });
                if changed {
                    let _ = InvalidateRect(hwnd, null(), 0);
                }
                return 0;
            }
            if vk == VK_RETURN_KEY || vk == VK_SPACE_KEY {
                let target = ACTIVE.with(|cell| {
                    let borrow = cell.borrow();
                    let st = borrow.as_ref()?;
                    let idx = st.hovered?;
                    Some((st.owner_hwnd, st.model.items[idx].id))
                });
                dismiss();
                if let Some((owner, cmd)) = target {
                    let _ = PostMessageW(owner, WM_COMMAND, cmd, 0);
                }
                return 0;
            }
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) == WA_INACTIVE as usize {
                dismiss();
            }
            0
        }
        WM_KILLFOCUS => {
            dismiss();
            0
        }
        WM_DESTROY => {
            ACTIVE.with(|cell| {
                let should_clear = cell.borrow().as_ref().is_some_and(|st| st.hwnd == hwnd);
                if should_clear {
                    *cell.borrow_mut() = None;
                }
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flyout_layout_and_sdf_render_cleanly() {
        let model = FlyoutModel {
            status_label: "OnePlus 12 · LAN".into(),
            status_tone: StatusTone::Linked,
            light_theme: false,
            items: vec![
                FlyoutItem {
                    id: 1001,
                    label: "Open Conduit".into(),
                    hint: "Double-click".into(),
                    icon: IconKind::AppWindow,
                    danger: false,
                    separator_before: false,
                },
                FlyoutItem {
                    id: 1003,
                    label: "Open Downloads".into(),
                    hint: String::new(),
                    icon: IconKind::Folder,
                    danger: false,
                    separator_before: false,
                },
                FlyoutItem {
                    id: 1005,
                    label: "Pause connection".into(),
                    hint: String::new(),
                    icon: IconKind::Pause,
                    danger: false,
                    separator_before: false,
                },
                FlyoutItem {
                    id: 1002,
                    label: "Exit Conduit".into(),
                    hint: String::new(),
                    icon: IconKind::Power,
                    danger: true,
                    separator_before: true,
                },
            ],
        };
        let layout = compute_layout(&model, 120);
        assert!(layout.width >= 300 && layout.height >= 220);
        assert_eq!(layout.rows.len(), 4);
        assert_eq!(layout.dividers.len(), 1);

        let r0 = layout.rows[0];
        let (hit, hdr) = hit_test_item(&layout, layout.width / 2, (r0.top + r0.bottom) / 2);
        assert_eq!(hit, Some(0));
        assert!(!hdr);

        let state = ActiveFlyout {
            hwnd: null_mut(),
            owner_hwnd: null_mut(),
            icon: null_mut(),
            dpi: 120,
            model,
            layout: layout.clone(),
            hovered: Some(3),
            header_hovered: false,
            tracking_leave: false,
        };
        let mut pixels = vec![0u32; (layout.width * layout.height) as usize];
        render_backdrop(&state, &mut pixels, None);
        assert!(pixels.iter().all(|&p| (p >> 24) == 0xFF));
    }
}
