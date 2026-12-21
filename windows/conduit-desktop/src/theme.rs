//! Windows 11 Fluent 2 / WinUI 3 calibrated color system with live Windows Accent Color sync.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const WHITE: Self = Self {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };

    pub const BLACK: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };

    pub const TRANSPARENT: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    pub const fn from_rgb(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xFF) as f32 / 255.0,
            g: ((hex >> 8) & 0xFF) as f32 / 255.0,
            b: (hex & 0xFF) as f32 / 255.0,
            a: 1.0,
        }
    }

    pub const fn alpha(self, a: f32) -> Self {
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a,
        }
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    pub fn luminance(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }
}

/// Read Windows 11 system accent color from HKCU\Software\Microsoft\Windows\DWM\AccentColor.
/// Stored as ABGR DWORD. Falls back to Windows 11 default Fluent Blue (#0078D4).
#[cfg(windows)]
pub fn read_system_accent() -> Rgba {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let fallback = Rgba::from_rgb(0x0078D4);
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\DWM")
    else {
        return fallback;
    };
    let Ok(abgr): Result<u32, _> = key.get_value("AccentColor") else {
        return fallback;
    };
    let r = (abgr & 0xFF) as f32 / 255.0;
    let g = ((abgr >> 8) & 0xFF) as f32 / 255.0;
    let b = ((abgr >> 16) & 0xFF) as f32 / 255.0;
    // Avoid degenerate near-black or near-white accent values.
    let c = Rgba { r, g, b, a: 1.0 };
    let lum = c.luminance();
    if !(0.04..=0.92).contains(&lum) {
        return fallback;
    }
    c
}

#[cfg(not(windows))]
pub fn read_system_accent() -> Rgba {
    Rgba::from_rgb(0x0078D4)
}

#[derive(Clone, Copy, Debug)]
pub struct Paint {
    pub dark: bool,
    pub backdrop: bool,
    // Text hierarchy (WinUI 3 TextFillColor*)
    pub text: Rgba,
    pub subdued: Rgba,
    pub faint: Rgba,
    pub text_on_accent: Rgba,
    // Accent hierarchy (WinUI 3 AccentFillColor* synced to Windows Accent)
    pub accent: Rgba,
    pub accent_fill: Rgba,
    pub accent_hover: Rgba,
    pub accent_press: Rgba,
    pub accent_subtle: Rgba,
    // Surfaces (WinUI 3 Mica/Acrylic/Solid layer tokens)
    pub surface: Rgba,
    pub sidebar: Rgba,
    pub card: Rgba,
    pub card_secondary: Rgba,
    pub control: Rgba,
    pub control_hover: Rgba,
    pub control_press: Rgba,
    pub input_bg: Rgba,
    pub input_focus_bg: Rgba,
    pub selected: Rgba,
    pub hover_wash: Rgba,
    pub press_wash: Rgba,
    // WinUI 3 Elevation borders (1px subtle rim light)
    pub line: Rgba,
    pub border_top: Rgba,
    pub border_bottom: Rgba,
    pub divider: Rgba,
    // Semantic status colors (WinUI 3 InfoBar / Badge tokens)
    pub green: Rgba,
    pub green_bg: Rgba,
    pub amber: Rgba,
    pub amber_bg: Rgba,
    pub danger: Rgba,
    pub danger_bg: Rgba,
    pub close_hover: Rgba,
    pub scrim: Rgba,
    pub dialog_bg: Rgba,
    pub tooltip_bg: Rgba,
    pub tooltip_border: Rgba,
}

impl Paint {
    #[allow(dead_code)]
    pub fn new(dark: bool) -> Self {
        Self::with_accent(dark, read_system_accent())
    }

    pub fn with_accent(dark: bool, sys_accent: Rgba) -> Self {
        // Calibrate WinUI 3 AccentLight2 (dark mode) vs AccentDark1 (light mode).
        let (accent, accent_fill, accent_hover, accent_press, text_on_accent) = if dark {
            let light2 = sys_accent.mix(Rgba::WHITE, 0.36);
            let light1 = sys_accent.mix(Rgba::WHITE, 0.22);
            let hover = light2.mix(Rgba::BLACK, 0.08);
            let press = light2.mix(Rgba::BLACK, 0.18);
            let on_acc = if light1.luminance() > 0.48 {
                Rgba::from_rgb(0x0b0d11)
            } else {
                Rgba::WHITE
            };
            (light2, light1, hover, press, on_acc)
        } else {
            let dark1 = sys_accent.mix(Rgba::BLACK, 0.14);
            let hover = dark1.mix(Rgba::WHITE, 0.08);
            let press = dark1.mix(Rgba::BLACK, 0.12);
            let on_acc = if dark1.luminance() > 0.56 {
                Rgba::from_rgb(0x111827)
            } else {
                Rgba::WHITE
            };
            (dark1, dark1, hover, press, on_acc)
        };

        if dark {
            Self {
                dark: true,
                backdrop: false,
                text: Rgba::from_rgb(0xf3f5f8),
                subdued: Rgba::from_rgb(0x9ca4b3),
                faint: Rgba::from_rgb(0x707887),
                text_on_accent,
                accent,
                accent_fill,
                accent_hover,
                accent_press,
                accent_subtle: accent.alpha(0.15),
                surface: Rgba::from_rgb(0x14161a),
                sidebar: Rgba::from_rgb(0x101216),
                card: Rgba::from_rgb(0x1c1f26),
                card_secondary: Rgba::from_rgb(0x171a20),
                control: Rgba::WHITE.alpha(0.055),
                control_hover: Rgba::WHITE.alpha(0.092),
                control_press: Rgba::WHITE.alpha(0.035),
                input_bg: Rgba::WHITE.alpha(0.048),
                input_focus_bg: Rgba::from_rgb(0x15181e).alpha(0.94),
                selected: Rgba::WHITE.alpha(0.078),
                hover_wash: Rgba::WHITE.alpha(0.058),
                press_wash: Rgba::WHITE.alpha(0.036),
                line: Rgba::WHITE.alpha(0.068),
                border_top: Rgba::WHITE.alpha(0.088),
                border_bottom: Rgba::BLACK.alpha(0.22),
                divider: Rgba::WHITE.alpha(0.055),
                green: Rgba::from_rgb(0x4ade80),
                green_bg: Rgba::from_rgb(0x143322).alpha(0.75),
                amber: Rgba::from_rgb(0xfbbf24),
                amber_bg: Rgba::from_rgb(0x3a2a12).alpha(0.78),
                danger: Rgba::from_rgb(0xf87171),
                danger_bg: Rgba::from_rgb(0x3b1b1e).alpha(0.80),
                close_hover: Rgba::from_rgb(0xc42b1c),
                scrim: Rgba::BLACK.alpha(0.50),
                dialog_bg: Rgba::from_rgb(0x1f232b),
                tooltip_bg: Rgba::from_rgb(0x282d37),
                tooltip_border: Rgba::WHITE.alpha(0.12),
            }
        } else {
            Self {
                dark: false,
                backdrop: false,
                text: Rgba::from_rgb(0x111827),
                subdued: Rgba::from_rgb(0x525b6b),
                faint: Rgba::from_rgb(0x7c8596),
                text_on_accent,
                accent,
                accent_fill,
                accent_hover,
                accent_press,
                accent_subtle: accent.alpha(0.11),
                surface: Rgba::from_rgb(0xf5f6f8),
                sidebar: Rgba::from_rgb(0xedf0f4),
                card: Rgba::from_rgb(0xffffff),
                card_secondary: Rgba::from_rgb(0xf3f5f8),
                control: Rgba::from_rgb(0xffffff).alpha(0.88),
                control_hover: Rgba::from_rgb(0xf8fafc),
                control_press: Rgba::from_rgb(0xeef1f5),
                input_bg: Rgba::WHITE,
                input_focus_bg: Rgba::WHITE,
                selected: Rgba::from_rgb(0x0f172a).alpha(0.060),
                hover_wash: Rgba::from_rgb(0x0f172a).alpha(0.042),
                press_wash: Rgba::from_rgb(0x0f172a).alpha(0.072),
                line: Rgba::from_rgb(0x0f172a).alpha(0.075),
                border_top: Rgba::from_rgb(0x0f172a).alpha(0.065),
                border_bottom: Rgba::from_rgb(0x0f172a).alpha(0.12),
                divider: Rgba::from_rgb(0x0f172a).alpha(0.062),
                green: Rgba::from_rgb(0x15803d),
                green_bg: Rgba::from_rgb(0xdcfce7),
                amber: Rgba::from_rgb(0xb45309),
                amber_bg: Rgba::from_rgb(0xfef3c7),
                danger: Rgba::from_rgb(0xdc2626),
                danger_bg: Rgba::from_rgb(0xfee2e2),
                close_hover: Rgba::from_rgb(0xc42b1c),
                scrim: Rgba::from_rgb(0x0f172a).alpha(0.28),
                dialog_bg: Rgba::from_rgb(0xffffff),
                tooltip_bg: Rgba::from_rgb(0x1e2430),
                tooltip_border: Rgba::WHITE.alpha(0.10),
            }
        }
    }

    pub fn with_backdrop(mut self, active: bool, transparency: u8) -> Self {
        self.backdrop = active;
        if active {
            let t_norm = f32::from(transparency.min(100)) / 100.0;
            self.surface = self.surface.alpha((1.0 - t_norm).clamp(0.0, 0.92));
            self.sidebar = self.surface;
            if self.dark {
                let card_a = (0.58 - 0.20 * t_norm).clamp(0.36, 0.58);
                self.card = Rgba::from_rgb(0x1c1f26).alpha(card_a);
                self.card_secondary = Rgba::WHITE.alpha(0.042);
                self.control = Rgba::WHITE.alpha(0.062);
                self.control_hover = Rgba::WHITE.alpha(0.10);
                self.selected = Rgba::WHITE.alpha(0.095);
                self.line = Rgba::WHITE.alpha(0.085);
                self.border_top = Rgba::WHITE.alpha(0.11);
            } else {
                let card_a = (0.76 - 0.26 * t_norm).clamp(0.46, 0.76);
                self.card = Rgba::WHITE.alpha(card_a);
                self.card_secondary = Rgba::from_rgb(0x0f172a).alpha(0.032);
                self.control = Rgba::WHITE.alpha(0.72);
                self.control_hover = Rgba::WHITE.alpha(0.88);
                self.selected = Rgba::WHITE.alpha(0.64);
                self.line = Rgba::from_rgb(0x0f172a).alpha(0.080);
                self.border_bottom = Rgba::from_rgb(0x0f172a).alpha(0.13);
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winui_accent_keeps_readable_contrast_in_both_modes() {
        for dark in [false, true] {
            let p = Paint::with_accent(dark, Rgba::from_rgb(0x0078D4));
            assert!(p.accent_fill.a > 0.99);
            let contrast = (p.accent_fill.luminance() - p.text_on_accent.luminance()).abs();
            assert!(contrast > 0.25, "low button contrast in dark={dark}");
        }
    }
}
