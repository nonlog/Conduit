//! Direct2D + DirectWrite + WIC rendering engine backed by a 32-bit premultiplied DIBSection.
//! Supports WinUI 3 Fluent 2 elevation rims, cached SVG Lucide icons, WIC image bitmaps
//! (JPEG/PNG/WebP wallpaper, notification icons, QR), exact CJK text hit-testing, and QA PNG capture.

#![cfg(windows)]

use crate::icons::Icon;
use crate::svg_d2d::IconCache;
use crate::theme::{Paint, Rgba};
use std::collections::HashMap;
use std::path::Path;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_BITMAP_PROPERTIES,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory,
    ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_HIT_TEST_METRICS, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, HBITMAP, HDC, HGDIOBJ, SRCCOPY, SelectObject,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapCacheOnLoad, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::PCWSTR;
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VAlign {
    Top,
    Center,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct FormatKey {
    size_tenths: u16,
    weight: u16,
    align: TextAlign,
    valign: VAlign,
    wrap: bool,
    trim: bool,
}

struct BackBuffer {
    dc: HDC,
    bitmap: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl BackBuffer {
    fn new(width: i32, height: i32) -> Result<Self, String> {
        let width = width.max(1);
        let height = height.max(1);
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err("CreateCompatibleDC failed".into());
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| format!("CreateDIBSection failed: {e}"))?;
            let old_obj = SelectObject(dc, bitmap.into());
            Ok(Self {
                dc,
                bitmap,
                old_obj,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }
}

impl Drop for BackBuffer {
    fn drop(&mut self) {
        unsafe {
            if !self.dc.is_invalid() {
                if !self.old_obj.is_invalid() {
                    let _ = SelectObject(self.dc, self.old_obj);
                }
                if !self.bitmap.is_invalid() {
                    let _ = DeleteObject(self.bitmap.into());
                }
                let _ = DeleteDC(self.dc);
            }
        }
    }
}

pub struct CachedBitmap {
    pub bitmap: ID2D1Bitmap,
    pub width: f32,
    pub height: f32,
    wic_bitmap: Option<IWICBitmap>,
    scaled: HashMap<(u32, u32, u32), ID2D1Bitmap>,
}

pub struct D2dRenderer {
    _d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    wic_factory: Option<IWICImagingFactory>,
    rt: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    formats: HashMap<FormatKey, IDWriteTextFormat>,
    icons: IconCache,
    bitmaps: HashMap<String, CachedBitmap>,
    back: Option<BackBuffer>,
    current_dpi: f32,
    font_family_wide: Vec<u16>,
    locale_wide: Vec<u16>,
    pub audit_overflows: Option<Vec<String>>,
    pub audit_trimmed: Option<Vec<String>>,
}

impl D2dRenderer {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;
            let wic_factory: Option<IWICImagingFactory> =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok();
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = d2d_factory
                .CreateDCRenderTarget(&props)
                .map_err(|e| format!("CreateDCRenderTarget failed: {e}"))?;
            let brush = rt
                .CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                    None,
                )
                .map_err(|e| format!("CreateSolidColorBrush failed: {e}"))?;
            let icons = IconCache::new(d2d_factory.clone())?;

            let font_family_wide: Vec<u16> = "Segoe UI Variable Text\0".encode_utf16().collect();
            let locale_wide: Vec<u16> = "\0".encode_utf16().collect();

            Ok(Self {
                _d2d_factory: d2d_factory,
                dwrite_factory,
                wic_factory,
                rt,
                brush,
                formats: HashMap::new(),
                icons,
                bitmaps: HashMap::new(),
                back: None,
                current_dpi: 96.0,
                font_family_wide,
                locale_wide,
                audit_overflows: None,
                audit_trimmed: None,
            })
        }
    }

    pub fn begin_frame(
        &mut self,
        width_px: i32,
        height_px: i32,
        dpi: f32,
        backdrop_active: bool,
    ) -> Result<(), String> {
        let width_px = width_px.max(1);
        let height_px = height_px.max(1);
        let needs_resize = self
            .back
            .as_ref()
            .is_none_or(|b| b.width != width_px || b.height != height_px);
        if needs_resize {
            self.back = Some(BackBuffer::new(width_px, height_px)?);
        }
        let dc = self.back.as_ref().expect("back buffer initialized").dc;
        let subrect = RECT {
            left: 0,
            top: 0,
            right: width_px,
            bottom: height_px,
        };
        unsafe {
            self.rt
                .BindDC(dc, &subrect)
                .map_err(|e| format!("BindDC failed: {e}"))?;
            self.current_dpi = dpi.max(96.0);
            self.rt.SetDpi(self.current_dpi, self.current_dpi);
            self.rt.SetTextAntialiasMode(if backdrop_active {
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
            } else {
                D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE
            });
            self.rt.BeginDraw();
            self.rt.SetTransform(&Matrix3x2::identity());
            self.rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }
        Ok(())
    }

    pub fn end_frame(&mut self) -> Result<(), String> {
        unsafe {
            self.rt
                .EndDraw(None, None)
                .map_err(|e| format!("EndDraw failed: {e}"))
        }
    }

    pub fn present_to_dc(&self, target_dc: HDC) -> bool {
        let Some(back) = &self.back else {
            return false;
        };
        unsafe {
            BitBlt(
                target_dc,
                0,
                0,
                back.width,
                back.height,
                Some(back.dc),
                0,
                0,
                SRCCOPY,
            )
            .is_ok()
        }
    }

    /// Export the current rendered frame to PNG for automated visual verification.
    pub fn save_png(&self, path: &Path, dark_backdrop: bool) -> Result<(), String> {
        let Some(back) = &self.back else {
            return Err("No rendered frame to export".into());
        };
        if back.bits.is_null() {
            return Err("Backbuffer bits null".into());
        }
        unsafe {
            let _ = GdiFlush();
        }
        let w = back.width as usize;
        let h = back.height as usize;
        let bg = if dark_backdrop {
            [0x19u8, 0x1d, 0x26]
        } else {
            [0xe6u8, 0xeb, 0xf2]
        };
        let mut rgba = vec![0u8; w * h * 4];
        let src = unsafe { std::slice::from_raw_parts(back.bits, w * h * 4) };
        for i in 0..(w * h) {
            let b = src[i * 4] as u32;
            let g = src[i * 4 + 1] as u32;
            let r = src[i * 4 + 2] as u32;
            let a = src[i * 4 + 3] as u32;
            let inv = 255 - a;
            rgba[i * 4] = (r + (bg[0] as u32 * inv + 127) / 255).min(255) as u8;
            rgba[i * 4 + 1] = (g + (bg[1] as u32 * inv + 127) / 255).min(255) as u8;
            rgba[i * 4 + 2] = (b + (bg[2] as u32 * inv + 127) / 255).min(255) as u8;
            rgba[i * 4 + 3] = 255;
        }
        let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(file, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&rgba).map_err(|e| e.to_string())
    }

    pub fn push_clip(&self, x: f32, y: f32, w: f32, h: f32) {
        let rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w.max(0.0),
            bottom: y + h.max(0.0),
        };
        unsafe {
            self.rt
                .PushAxisAlignedClip(&rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    pub fn pop_clip(&self) {
        unsafe {
            self.rt.PopAxisAlignedClip();
        }
    }

    #[inline]
    fn set_color(&self, color: Rgba) {
        unsafe {
            self.brush.SetColor(&D2D1_COLOR_F {
                r: color.r,
                g: color.g,
                b: color.b,
                a: color.a,
            });
        }
    }

    pub fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, color: Rgba) {
        if color.a <= 0.0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        self.set_color(color);
        let rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        unsafe {
            self.rt.FillRectangle(&rect, &self.brush);
        }
    }

    pub fn fill_rounded_rect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Rgba) {
        if color.a <= 0.0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        self.set_color(color);
        let rrect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.rt.FillRoundedRectangle(&rrect, &self.brush);
        }
    }

    pub fn stroke_rounded_rect(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        stroke_width: f32,
        color: Rgba,
    ) {
        if color.a <= 0.0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        self.set_color(color);
        let inset = stroke_width * 0.5;
        let rrect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x + inset,
                top: y + inset,
                right: x + w - inset,
                bottom: y + h - inset,
            },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.rt
                .DrawRoundedRectangle(&rrect, &self.brush, stroke_width, None);
        }
    }

    /// Authentic WinUI 3 Fluent 2 elevated surface (fill + border + subtle 1px top/bottom rim).
    #[allow(dead_code)]
    pub fn draw_fluent_card(&self, paint: &Paint, x: f32, y: f32, w: f32, h: f32, radius: f32) {
        self.fill_rounded_rect(x, y, w, h, radius, paint.card);
        self.stroke_rounded_rect(x, y, w, h, radius, 1.0, paint.line);
        let rim_x0 = x + radius;
        let rim_x1 = (x + w - radius).max(rim_x0);
        if rim_x1 > rim_x0 + 2.0 {
            if paint.dark {
                self.draw_line(rim_x0, y + 0.5, rim_x1, y + 0.5, 1.0, paint.border_top);
            } else {
                self.draw_line(
                    rim_x0,
                    y + h - 0.5,
                    rim_x1,
                    y + h - 0.5,
                    1.0,
                    paint.border_bottom,
                );
            }
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, radius: f32, color: Rgba) {
        if color.a <= 0.0 || radius <= 0.0 {
            return;
        }
        self.set_color(color);
        let ellipse = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.rt.FillEllipse(&ellipse, &self.brush);
        }
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, radius: f32, stroke_width: f32, color: Rgba) {
        if color.a <= 0.0 || radius <= 0.0 {
            return;
        }
        self.set_color(color);
        let ellipse = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.rt
                .DrawEllipse(&ellipse, &self.brush, stroke_width, None);
        }
    }

    pub fn draw_line(&self, x0: f32, y0: f32, x1: f32, y1: f32, stroke_width: f32, color: Rgba) {
        if color.a <= 0.0 {
            return;
        }
        self.set_color(color);
        unsafe {
            self.rt.DrawLine(
                Vector2 { X: x0, Y: y0 },
                Vector2 { X: x1, Y: y1 },
                &self.brush,
                stroke_width,
                None,
            );
        }
    }

    pub fn draw_icon(&mut self, icon: &Icon, x: f32, y: f32, size: f32, color: Rgba) {
        if color.a <= 0.0 || size <= 0.0 {
            return;
        }
        let stroke_style = self.icons.stroke_style.clone();
        let compiled = self.icons.get(icon).clone();
        let scale = size / compiled.view.max(1.0);
        self.set_color(color);
        let xf = Matrix3x2 {
            M11: scale,
            M12: 0.0,
            M21: 0.0,
            M22: scale,
            M31: x,
            M32: y,
        };
        unsafe {
            self.rt.SetTransform(&xf);
            for shape in &compiled.shapes {
                if shape.fill {
                    self.rt.FillGeometry(&shape.geometry, &self.brush, None);
                }
                if shape.stroke {
                    self.rt.DrawGeometry(
                        &shape.geometry,
                        &self.brush,
                        shape.stroke_width,
                        &stroke_style,
                    );
                }
            }
            self.rt.SetTransform(&Matrix3x2::identity());
        }
    }

    pub fn cache_image_bytes(&mut self, key: &str, bytes: &[u8]) -> bool {
        let Some(wic) = &self.wic_factory else {
            return false;
        };
        unsafe {
            let Ok(stream) = wic.CreateStream() else {
                return false;
            };
            if stream.InitializeFromMemory(bytes).is_err() {
                return false;
            }
            let Ok(decoder) = wic.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnLoad,
            ) else {
                return false;
            };
            let Ok(frame) = decoder.GetFrame(0) else {
                return false;
            };
            let Ok(converter) = wic.CreateFormatConverter() else {
                return false;
            };
            if converter
                .Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeMedianCut,
                )
                .is_err()
            {
                return false;
            }
            let wic_bitmap = wic
                .CreateBitmapFromSource(&converter, WICBitmapCacheOnLoad)
                .ok();
            let base_props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let Ok(bitmap) = self
                .rt
                .CreateBitmapFromWicBitmap(&converter, Some(&base_props))
            else {
                return false;
            };
            let px = bitmap.GetPixelSize();
            self.bitmaps.insert(
                key.to_owned(),
                CachedBitmap {
                    bitmap,
                    width: (px.width as f32).max(1.0),
                    height: (px.height as f32).max(1.0),
                    wic_bitmap,
                    scaled: HashMap::new(),
                },
            );
            true
        }
    }

    pub fn has_image(&self, key: &str) -> bool {
        self.bitmaps.contains_key(key)
    }

    pub fn remove_image(&mut self, key: &str) {
        self.bitmaps.remove(key);
    }

    /// Draw a cached bitmap with rounded corners using high-quality WIC Fant downscaling when
    /// shrinking and physical-pixel alignment for razor-sharp icons at any DPI.
    pub fn draw_image_rounded(
        &mut self,
        key: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        cover: bool,
        nearest: bool,
    ) -> bool {
        let dpi = self.current_dpi.max(96.0);
        let dpi_scale = dpi / 96.0;
        let snap = |v: f32| (v * dpi_scale).round() / dpi_scale;
        let sx_pos = snap(x);
        let sy_pos = snap(y);
        let sw = (w * dpi_scale).round().max(1.0) / dpi_scale;
        let sh = (h * dpi_scale).round().max(1.0) / dpi_scale;

        let Some((src_w, src_h)) = self.bitmaps.get(key).map(|e| (e.width, e.height)) else {
            return false;
        };
        let sx = sw / src_w;
        let sy = sh / src_h;
        let scale = if cover { sx.max(sy) } else { sx.min(sy) };
        let draw_w = src_w * scale;
        let draw_h = src_h * scale;
        let target_px_w = (draw_w * dpi_scale).round().max(1.0) as u32;
        let target_px_h = (draw_h * dpi_scale).round().max(1.0) as u32;
        let final_w = target_px_w as f32 / dpi_scale;
        let final_h = target_px_h as f32 / dpi_scale;
        let dpi_key = (dpi * 10.0).round() as u32;
        let needs_hq_downscale =
            !nearest && (src_w > target_px_w as f32 * 1.05 || src_h > target_px_h as f32 * 1.05);

        let (bmp, brush_scale_x, brush_scale_y) = if needs_hq_downscale {
            let cache_key = (target_px_w, target_px_h, dpi_key);
            let cached_hq = self
                .bitmaps
                .get(key)
                .and_then(|e| e.scaled.get(&cache_key).cloned());
            let hq_bmp = if let Some(b) = cached_hq {
                Some(b)
            } else if let (Some(wic), Some(wic_src)) = (
                self.wic_factory.clone(),
                self.bitmaps.get(key).and_then(|e| e.wic_bitmap.clone()),
            ) {
                let created = unsafe {
                    wic.CreateBitmapScaler().ok().and_then(|scaler| {
                        scaler
                            .Initialize(
                                &wic_src,
                                target_px_w,
                                target_px_h,
                                WICBitmapInterpolationModeFant,
                            )
                            .ok()?;
                        let props = D2D1_BITMAP_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: dpi,
                            dpiY: dpi,
                        };
                        self.rt
                            .CreateBitmapFromWicBitmap(&scaler, Some(&props))
                            .ok()
                    })
                };
                if let Some(ref bmp) = created
                    && let Some(entry) = self.bitmaps.get_mut(key)
                {
                    if entry.scaled.len() >= 8 {
                        entry.scaled.clear();
                    }
                    entry.scaled.insert(cache_key, bmp.clone());
                }
                created
            } else {
                None
            };
            if let Some(hq) = hq_bmp {
                (hq, 1.0, 1.0)
            } else {
                let Some(entry) = self.bitmaps.get(key) else {
                    return false;
                };
                (entry.bitmap.clone(), final_w / src_w, final_h / src_h)
            }
        } else {
            let Some(entry) = self.bitmaps.get(key) else {
                return false;
            };
            (entry.bitmap.clone(), final_w / src_w, final_h / src_h)
        };
        let ox = snap(sx_pos + (sw - final_w) * 0.5);
        let oy = snap(sy_pos + (sh - final_h) * 0.5);

        unsafe {
            if radius <= 0.5 {
                let dest = D2D_RECT_F {
                    left: ox,
                    top: oy,
                    right: ox + final_w,
                    bottom: oy + final_h,
                };
                let interp = if nearest {
                    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
                } else {
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
                };
                self.push_clip(sx_pos, sy_pos, sw, sh);
                self.rt.DrawBitmap(&bmp, Some(&dest), 1.0, interp, None);
                self.pop_clip();
                return true;
            }
            let Ok(brush) = self.rt.CreateBitmapBrush(Some(&bmp), None, None) else {
                return false;
            };
            if nearest {
                brush.SetInterpolationMode(D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR);
            } else {
                brush.SetInterpolationMode(D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
            }
            brush.SetTransform(&Matrix3x2 {
                M11: brush_scale_x,
                M12: 0.0,
                M21: 0.0,
                M22: brush_scale_y,
                M31: ox,
                M32: oy,
            });
            let rrect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: sx_pos,
                    top: sy_pos,
                    right: sx_pos + sw,
                    bottom: sy_pos + sh,
                },
                radiusX: radius,
                radiusY: radius,
            };
            self.rt.FillRoundedRectangle(&rrect, &brush);
            true
        }
    }

    fn get_format(
        &mut self,
        size: f32,
        weight: u16,
        align: TextAlign,
        valign: VAlign,
        wrap: bool,
        trim: bool,
    ) -> Option<IDWriteTextFormat> {
        let trim = trim && !wrap;
        let key = FormatKey {
            size_tenths: (size * 10.0).round().clamp(60.0, 960.0) as u16,
            weight: weight.clamp(100, 900),
            align,
            valign,
            wrap,
            trim,
        };
        if let Some(existing) = self.formats.get(&key) {
            return Some(existing.clone());
        }
        unsafe {
            let format = self
                .dwrite_factory
                .CreateTextFormat(
                    PCWSTR(self.font_family_wide.as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(key.weight as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    f32::from(key.size_tenths) / 10.0,
                    PCWSTR(self.locale_wide.as_ptr()),
                )
                .ok()?;
            let _ = format.SetTextAlignment(match align {
                TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = format.SetParagraphAlignment(match valign {
                VAlign::Top => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                VAlign::Center => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            });
            let _ = format.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
            if trim {
                if let Ok(ellipsis) = self.dwrite_factory.CreateEllipsisTrimmingSign(&format) {
                    let trimming = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    let _ = format.SetTrimming(&trimming, &ellipsis);
                }
            }
            self.formats.insert(key, format.clone());
            Some(format)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size: f32,
        weight: u16,
        color: Rgba,
        align: TextAlign,
        valign: VAlign,
        wrap: bool,
    ) {
        self.draw_text_inner(
            text, x, y, w, h, size, weight, color, align, valign, wrap, !wrap,
        );
    }

    /// Draw single-line UI chrome text (buttons, tooltips, badges, tabs) without ellipsis trimming.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_exact(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size: f32,
        weight: u16,
        color: Rgba,
        align: TextAlign,
        valign: VAlign,
    ) {
        if self.audit_overflows.is_some() && !text.is_empty() {
            let (tw, _) = self.measure_text(text, 10000.0, size, weight, false);
            if tw > w + 1.5 {
                if let Some(list) = self.audit_overflows.as_mut() {
                    list.push(format!(
                        "chrome overflow: '{text}' need={tw:.1} avail={w:.1}"
                    ));
                }
            }
        }
        self.draw_text_inner(
            text, x, y, w, h, size, weight, color, align, valign, false, false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_inner(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size: f32,
        weight: u16,
        color: Rgba,
        align: TextAlign,
        valign: VAlign,
        wrap: bool,
        trim: bool,
    ) {
        if text.is_empty() || color.a <= 0.0 || w <= 1.0 || h <= 1.0 {
            return;
        }
        if trim && self.audit_trimmed.is_some() {
            let (tw, _) = self.measure_text(text, 10000.0, size, weight, false);
            if tw > w + 1.5 {
                if let Some(list) = self.audit_trimmed.as_mut() {
                    list.push(format!("trimmed: '{text}' need={tw:.1} avail={w:.1}"));
                }
            }
        }
        let Some(format) = self.get_format(size, weight, align, valign, wrap, trim) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        let rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        self.set_color(color);
        unsafe {
            self.rt.DrawText(
                &wide,
                &format,
                &rect,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn measure_text(
        &mut self,
        text: &str,
        max_w: f32,
        size: f32,
        weight: u16,
        wrap: bool,
    ) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, size * 1.35);
        }
        let Some(format) = self.get_format(size, weight, TextAlign::Left, VAlign::Top, wrap, false)
        else {
            return (0.0, size * 1.35);
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout_w = if wrap { max_w.max(1.0) } else { 10000.0 };
        unsafe {
            let Ok(layout) = self
                .dwrite_factory
                .CreateTextLayout(&wide, &format, layout_w, 4000.0)
            else {
                return (0.0, size * 1.35);
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_ok() {
                (
                    metrics.widthIncludingTrailingWhitespace.ceil() + 1.0,
                    metrics.height.ceil(),
                )
            } else {
                (0.0, size * 1.35)
            }
        }
    }

    /// Exact X offset (in DIPs) for a UTF-8 byte index in a single-line text box.
    pub fn caret_x_for_byte(&mut self, text: &str, byte_idx: usize, size: f32, weight: u16) -> f32 {
        if text.is_empty() || byte_idx == 0 {
            return 0.0;
        }
        let clamped = byte_idx.min(text.len());
        let utf16_pos = text[..clamped].encode_utf16().count() as u32;
        let Some(format) =
            self.get_format(size, weight, TextAlign::Left, VAlign::Center, false, false)
        else {
            return 0.0;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let Ok(layout) = self
                .dwrite_factory
                .CreateTextLayout(&wide, &format, 10000.0, 40.0)
            else {
                return 0.0;
            };
            let mut x = 0.0f32;
            let mut y = 0.0f32;
            let mut metrics = DWRITE_HIT_TEST_METRICS::default();
            if layout
                .HitTestTextPosition(utf16_pos, false, &mut x, &mut y, &mut metrics)
                .is_ok()
            {
                x
            } else {
                0.0
            }
        }
    }

    /// Map a click X coordinate (in DIPs) inside a single-line text box back to a UTF-8 byte index.
    pub fn byte_index_at_x(&mut self, text: &str, rel_x: f32, size: f32, weight: u16) -> usize {
        if text.is_empty() || rel_x <= 0.0 {
            return 0;
        }
        let Some(format) =
            self.get_format(size, weight, TextAlign::Left, VAlign::Center, false, false)
        else {
            return 0;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let Ok(layout) = self
                .dwrite_factory
                .CreateTextLayout(&wide, &format, 10000.0, 40.0)
            else {
                return 0;
            };
            let mut is_trailing = windows::core::BOOL(0);
            let mut is_inside = windows::core::BOOL(0);
            let mut metrics = DWRITE_HIT_TEST_METRICS::default();
            if layout
                .HitTestPoint(rel_x, 12.0, &mut is_trailing, &mut is_inside, &mut metrics)
                .is_err()
            {
                return text.len();
            }
            let target_u16 = (metrics.textPosition as usize)
                + if is_trailing.as_bool() {
                    metrics.length as usize
                } else {
                    0
                };
            let mut u16_acc = 0usize;
            for (byte_i, ch) in text.char_indices() {
                if u16_acc >= target_u16 {
                    return byte_i;
                }
                u16_acc += ch.len_utf16();
            }
            text.len()
        }
    }
}
