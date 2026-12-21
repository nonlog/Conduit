//! Lightweight SVG fragment parser and Direct2D geometry cache for Lucide & Conduit icons.

#![cfg(windows)]

use crate::icons::Icon;
use std::collections::HashMap;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_FILL_MODE_WINDING,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND,
    D2D1_DASH_STYLE_SOLID, D2D1_LINE_JOIN_ROUND, D2D1_QUADRATIC_BEZIER_SEGMENT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, ID2D1Factory, ID2D1PathGeometry, ID2D1StrokeStyle,
};
use windows_numerics::Vector2;

#[derive(Clone)]
pub struct CachedIcon {
    pub view: f32,
    pub shapes: Vec<IconShape>,
}

#[derive(Clone)]
pub struct IconShape {
    pub geometry: ID2D1PathGeometry,
    pub fill: bool,
    pub stroke: bool,
    pub stroke_width: f32,
}

pub struct IconCache {
    factory: ID2D1Factory,
    pub stroke_style: ID2D1StrokeStyle,
    entries: HashMap<&'static str, CachedIcon>,
}

impl IconCache {
    pub fn new(factory: ID2D1Factory) -> Result<Self, String> {
        let props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 4.0,
            dashStyle: D2D1_DASH_STYLE_SOLID,
            dashOffset: 0.0,
        };
        let stroke_style = unsafe { factory.CreateStrokeStyle(&props, None) }
            .map_err(|e| format!("CreateStrokeStyle failed: {e}"))?;
        Ok(Self {
            factory,
            stroke_style,
            entries: HashMap::new(),
        })
    }

    pub fn get(&mut self, icon: &Icon) -> &CachedIcon {
        let factory = &self.factory;
        self.entries
            .entry(icon.name)
            .or_insert_with(|| compile_icon(factory, icon))
    }
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let bytes = tag.as_bytes();
    let needle = name.as_bytes();
    let mut i = 0usize;
    while i + needle.len() + 2 < bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            let prev_ok = i == 0 || bytes[i - 1].is_ascii_whitespace();
            let after = i + needle.len();
            if prev_ok && bytes.get(after) == Some(&b'=') {
                let q = *bytes.get(after + 1)?;
                if q == b'"' || q == b'\'' {
                    let start = after + 2;
                    let end = tag[start..].find(q as char)? + start;
                    return Some(&tag[start..end]);
                }
            }
        }
        i += 1;
    }
    None
}

fn attr_f32(tag: &str, name: &str, default: f32) -> f32 {
    attr(tag, name)
        .and_then(|v| v.trim().parse::<f32>().ok())
        .unwrap_or(default)
}

fn compile_icon(factory: &ID2D1Factory, icon: &Icon) -> CachedIcon {
    let mut shapes = Vec::new();
    let mut rest = icon.body;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('>') else {
            break;
        };
        let tag = after[..close].trim();
        rest = &after[close + 1..];
        if tag.starts_with('/') || tag.starts_with('!') {
            continue;
        }
        let name = tag
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        let fill_attr = attr(tag, "fill").unwrap_or("none");
        let stroke_attr = attr(tag, "stroke").unwrap_or("none");
        let fill = fill_attr != "none";
        let stroke = stroke_attr != "none";
        let stroke_width = attr_f32(tag, "stroke-width", 1.75);
        if !fill && !stroke {
            continue;
        }
        let geom = match name {
            "path" => attr(tag, "d").and_then(|d| build_path(factory, d, fill)),
            "rect" => {
                let x = attr_f32(tag, "x", 0.0);
                let y = attr_f32(tag, "y", 0.0);
                let w = attr_f32(tag, "width", 0.0);
                let h = attr_f32(tag, "height", 0.0);
                let rx = attr_f32(tag, "rx", 0.0).min(w * 0.5).min(h * 0.5);
                build_rounded_rect_path(factory, x, y, w, h, rx, fill)
            }
            "circle" => {
                let cx = attr_f32(tag, "cx", 0.0);
                let cy = attr_f32(tag, "cy", 0.0);
                let r = attr_f32(tag, "r", 0.0);
                build_ellipse_path(factory, cx, cy, r, r, fill)
            }
            "ellipse" => {
                let cx = attr_f32(tag, "cx", 0.0);
                let cy = attr_f32(tag, "cy", 0.0);
                let rx = attr_f32(tag, "rx", 0.0);
                let ry = attr_f32(tag, "ry", 0.0);
                build_ellipse_path(factory, cx, cy, rx, ry, fill)
            }
            _ => None,
        };
        if let Some(geometry) = geom {
            shapes.push(IconShape {
                geometry,
                fill,
                stroke,
                stroke_width,
            });
        }
    }
    CachedIcon {
        view: icon.view,
        shapes,
    }
}

fn pt(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn build_rounded_rect_path(
    factory: &ID2D1Factory,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    filled: bool,
) -> Option<ID2D1PathGeometry> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let d = if r > 0.01 {
        format!(
            "M {} {} H {} A {} {} 0 0 1 {} {} V {} A {} {} 0 0 1 {} {} H {} A {} {} 0 0 1 {} {} V {} A {} {} 0 0 1 {} {} Z",
            x + r,
            y,
            x + w - r,
            r,
            r,
            x + w,
            y + r,
            y + h - r,
            r,
            r,
            x + w - r,
            y + h,
            x + r,
            r,
            r,
            x,
            y + h - r,
            y + r,
            r,
            r,
            x + r,
            y
        )
    } else {
        format!("M {} {} H {} V {} H {} Z", x, y, x + w, y + h, x)
    };
    build_path(factory, &d, filled)
}

fn build_ellipse_path(
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    filled: bool,
) -> Option<ID2D1PathGeometry> {
    if rx <= 0.0 || ry <= 0.0 {
        return None;
    }
    let d = format!(
        "M {} {} A {} {} 0 1 0 {} {} A {} {} 0 1 0 {} {} Z",
        cx - rx,
        cy,
        rx,
        ry,
        cx + rx,
        cy,
        rx,
        ry,
        cx - rx,
        cy
    );
    build_path(factory, &d, filled)
}

struct PathScanner<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PathScanner<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            bytes: s.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_whitespace() || b == b',' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek_cmd(&mut self) -> Option<u8> {
        self.skip_ws();
        let b = *self.bytes.get(self.pos)?;
        if b.is_ascii_alphabetic() {
            Some(b)
        } else {
            None
        }
    }

    fn next_number(&mut self) -> Option<f32> {
        self.skip_ws();
        if self.pos >= self.bytes.len() {
            return None;
        }
        let start = self.pos;
        if matches!(self.bytes[self.pos], b'+' | b'-') {
            self.pos += 1;
        }
        let mut has_digit = false;
        let mut has_dot = false;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_digit() {
                has_digit = true;
                self.pos += 1;
            } else if b == b'.' && !has_dot {
                has_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if !has_digit {
            self.pos = start;
            return None;
        }
        if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'e' | b'E') {
            let exp_start = self.pos;
            self.pos += 1;
            if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'+' | b'-') {
                self.pos += 1;
            }
            let mut exp_digits = false;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                exp_digits = true;
                self.pos += 1;
            }
            if !exp_digits {
                self.pos = exp_start;
            }
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
    }

    fn next_flag(&mut self) -> Option<bool> {
        self.skip_ws();
        let b = self.bytes.get(self.pos)?;
        match b {
            b'0' => {
                self.pos += 1;
                Some(false)
            }
            b'1' => {
                self.pos += 1;
                Some(true)
            }
            _ => None,
        }
    }
}

fn build_path(factory: &ID2D1Factory, d: &str, filled: bool) -> Option<ID2D1PathGeometry> {
    unsafe {
        let geom = factory.CreatePathGeometry().ok()?;
        let sink = geom.Open().ok()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);

        let begin_mode = if filled {
            D2D1_FIGURE_BEGIN_FILLED
        } else {
            D2D1_FIGURE_BEGIN_HOLLOW
        };
        let mut scan = PathScanner::new(d);
        let mut cur = (0.0f32, 0.0f32);
        let mut start = (0.0f32, 0.0f32);
        let mut last_cubic_ctrl: Option<(f32, f32)> = None;
        let mut last_quad_ctrl: Option<(f32, f32)> = None;
        let mut in_figure = false;
        let mut cmd = 0u8;

        loop {
            if let Some(c) = scan.peek_cmd() {
                cmd = c;
                scan.pos += 1;
            } else if cmd == 0 {
                break;
            }
            match cmd {
                b'M' | b'm' => {
                    let Some(x) = scan.next_number() else { break };
                    let Some(y) = scan.next_number() else { break };
                    let (nx, ny) = if cmd == b'm' {
                        (cur.0 + x, cur.1 + y)
                    } else {
                        (x, y)
                    };
                    if in_figure {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(pt(nx, ny), begin_mode);
                    in_figure = true;
                    cur = (nx, ny);
                    start = cur;
                    last_cubic_ctrl = None;
                    last_quad_ctrl = None;
                    // Subsequent coordinate pairs after M/m are implicit L/l.
                    cmd = if cmd == b'm' { b'l' } else { b'L' };
                }
                b'L' | b'l' => {
                    let Some(x) = scan.next_number() else {
                        cmd = 0;
                        continue;
                    };
                    let Some(y) = scan.next_number() else { break };
                    let (nx, ny) = if cmd == b'l' {
                        (cur.0 + x, cur.1 + y)
                    } else {
                        (x, y)
                    };
                    if !in_figure {
                        sink.BeginFigure(pt(cur.0, cur.1), begin_mode);
                        in_figure = true;
                    }
                    sink.AddLine(pt(nx, ny));
                    cur = (nx, ny);
                    last_cubic_ctrl = None;
                    last_quad_ctrl = None;
                }
                b'H' | b'h' => {
                    let Some(x) = scan.next_number() else {
                        cmd = 0;
                        continue;
                    };
                    let nx = if cmd == b'h' { cur.0 + x } else { x };
                    if !in_figure {
                        sink.BeginFigure(pt(cur.0, cur.1), begin_mode);
                        in_figure = true;
                    }
                    sink.AddLine(pt(nx, cur.1));
                    cur.0 = nx;
                    last_cubic_ctrl = None;
                    last_quad_ctrl = None;
                }
                b'V' | b'v' => {
                    let Some(y) = scan.next_number() else {
                        cmd = 0;
                        continue;
                    };
                    let ny = if cmd == b'v' { cur.1 + y } else { y };
                    if !in_figure {
                        sink.BeginFigure(pt(cur.0, cur.1), begin_mode);
                        in_figure = true;
                    }
                    sink.AddLine(pt(cur.0, ny));
                    cur.1 = ny;
                    last_cubic_ctrl = None;
                    last_quad_ctrl = None;
                }
                b'C' | b'c' => {
                    let Some(x1) = scan.next_number() else {
                        cmd = 0;
                        continue;
                    };
                    let Some(y1) = scan.next_number() else { break };
                    let Some(x2) = scan.next_number() else { break };
                    let Some(y2) = scan.next_number() else { break };
                    let Some(x) = scan.next_number() else { break };
                    let Some(y) = scan.next_number() else { break };
                    let (p1, p2, p3) = if cmd == b'c' {
                        (
                            (cur.0 + x1, cur.1 + y1),
                            (cur.0 + x2, cur.1 + y2),
                            (cur.0 + x, cur.1 + y),
                        )
                    } else {
                        ((x1, y1), (x2, y2), (x, y))
                    };
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(p1.0, p1.1),
                        point2: pt(p2.0, p2.1),
                        point3: pt(p3.0, p3.1),
                    });
                    last_cubic_ctrl = Some(p2);
                    last_quad_ctrl = None;
                    cur = p3;
                }
                b'S' | b's' => {
                    let Some(x2) = scan.next_number() else {
                        cmd = 0;
                        continue;
                    };
                    let Some(y2) = scan.next_number() else { break };
                    let Some(x) = scan.next_number() else { break };
                    let Some(y) = scan.next_number() else { break };
                    let p1 = match last_cubic_ctrl {
                        Some((lx, ly)) => (2.0 * cur.0 - lx, 2.0 * cur.1 - ly),
                        None => cur,
                    };
                    let (p2, p3) = if cmd == b's' {
                        ((cur.0 + x2, cur.1 + y2), (cur.0 + x, cur.1 + y))
                    } else {
                        ((x2, y2), (x, y))
                    };
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(p1.0, p1.1),
                        point2: pt(p2.0, p2.1),
                        point3: pt(p3.0, p3.1),
                    });
                    last_cubic_ctrl = Some(p2);
                    last_quad_ctrl = None;
                    cur = p3;
                }
                b'Q' | b'q' => {
                    let Some(x1) = scan.next_number() else {
                        cmd = 0;
                        continue;
                    };
                    let Some(y1) = scan.next_number() else { break };
                    let Some(x) = scan.next_number() else { break };
                    let Some(y) = scan.next_number() else { break };
                    let (p1, p2) = if cmd == b'q' {
                        ((cur.0 + x1, cur.1 + y1), (cur.0 + x, cur.1 + y))
                    } else {
                        ((x1, y1), (x, y))
                    };
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: pt(p1.0, p1.1),
                        point2: pt(p2.0, p2.1),
                    });
                    last_quad_ctrl = Some(p1);
                    last_cubic_ctrl = None;
                    cur = p2;
                }
                b'T' | b't' => {
                    let Some(x) = scan.next_number() else {
                        cmd = 0;
                        continue;
                    };
                    let Some(y) = scan.next_number() else { break };
                    let p1 = match last_quad_ctrl {
                        Some((lx, ly)) => (2.0 * cur.0 - lx, 2.0 * cur.1 - ly),
                        None => cur,
                    };
                    let p2 = if cmd == b't' {
                        (cur.0 + x, cur.1 + y)
                    } else {
                        (x, y)
                    };
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: pt(p1.0, p1.1),
                        point2: pt(p2.0, p2.1),
                    });
                    last_quad_ctrl = Some(p1);
                    last_cubic_ctrl = None;
                    cur = p2;
                }
                b'A' | b'a' => {
                    let Some(rx) = scan.next_number() else {
                        cmd = 0;
                        continue;
                    };
                    let Some(ry) = scan.next_number() else { break };
                    let Some(rot) = scan.next_number() else { break };
                    let Some(large) = scan.next_flag() else { break };
                    let Some(sweep) = scan.next_flag() else { break };
                    let Some(x) = scan.next_number() else { break };
                    let Some(y) = scan.next_number() else { break };
                    let (nx, ny) = if cmd == b'a' {
                        (cur.0 + x, cur.1 + y)
                    } else {
                        (x, y)
                    };
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: pt(nx, ny),
                        size: windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F {
                            width: rx.abs(),
                            height: ry.abs(),
                        },
                        rotationAngle: rot,
                        sweepDirection: if sweep {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if large {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    });
                    cur = (nx, ny);
                    last_cubic_ctrl = None;
                    last_quad_ctrl = None;
                }
                b'Z' | b'z' => {
                    if in_figure {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        in_figure = false;
                    }
                    cur = start;
                    last_cubic_ctrl = None;
                    last_quad_ctrl = None;
                    cmd = 0;
                }
                _ => break,
            }
        }
        if in_figure {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close().ok()?;
        Some(geom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons;
    use windows::Win32::Graphics::Direct2D::{
        D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory,
    };

    #[test]
    fn every_lucide_and_conduit_icon_compiles_to_d2d_geometry() {
        let factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.unwrap();
        let mut cache = IconCache::new(factory).unwrap();
        for icon in [
            &icons::CONDUIT,
            &icons::HOME,
            &icons::TRANSFER,
            &icons::BELL,
            &icons::BELL_OFF,
            &icons::LINK,
            &icons::QR_CODE,
            &icons::SETTINGS,
            &icons::INFO,
            &icons::SMARTPHONE,
            &icons::MONITOR,
            &icons::SEND,
            &icons::FOLDER,
            &icons::BLOCKS,
            &icons::SHIELD,
            &icons::SEARCH,
            &icons::COPY,
            &icons::TRASH,
            &icons::REFRESH,
            &icons::PLAY,
            &icons::PAUSE,
            &icons::VOLUME_2,
            &icons::CAMERA,
            &icons::MESSAGE_SQUARE,
            &icons::MOUSE_POINTER,
            &icons::PHONE,
            &icons::DOWNLOAD,
            &icons::PLUS,
        ] {
            let compiled = cache.get(icon);
            assert!(
                !compiled.shapes.is_empty(),
                "icon {} produced zero shapes",
                icon.name
            );
        }
    }
}
