//! Colours, as shapes and charts name them: fixed ones, and the theme's
//! with what lightens, darkens or fades them.
//!
//! This stands in for the theme colours all of Kernova will share; a
//! [`Color`] becomes an [`Rgba`] only as it is drawn, with the theme then
//! in use.

use serde::{Deserialize, Serialize};

/// A colour as it is drawn: sRGB and how opaque it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const BLACK: Rgba = Rgba::rgb(0, 0, 0);
    pub const WHITE: Rgba = Rgba::rgb(255, 255, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Rgba { r, g, b, a: 255 }
    }

    /// The colour, `share` as opaque.
    pub fn faded(self, share: f32) -> Rgba {
        Rgba {
            a: (f32::from(self.a) * share.clamp(0.0, 1.0)).round() as u8,
            ..self
        }
    }

    /// `share` of the way from this colour to `other`.
    pub fn mix(self, other: Rgba, share: f32) -> Rgba {
        let t = share.clamp(0.0, 1.0);
        let between =
            |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        Rgba {
            r: between(self.r, other.r),
            g: between(self.g, other.g),
            b: between(self.b, other.b),
            a: between(self.a, other.a),
        }
    }

    /// How light it looks, from 0 to 1: WCAG's relative luminance.
    pub fn luminance(self) -> f32 {
        let linear = |v: u8| to_linear(f64::from(v) / 255.0);
        (0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)) as f32
    }

    /// WCAG's contrast with another colour, from 1 to 21.
    pub fn contrast(self, other: Rgba) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

/// The twelve colours of a theme, in the order of its `a:clrScheme`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeSlot {
    Dark1,
    Light1,
    Dark2,
    Light2,
    Accent1,
    Accent2,
    Accent3,
    Accent4,
    Accent5,
    Accent6,
    Hyperlink,
    FollowedHyperlink,
}

impl ThemeSlot {
    /// The accents, in order.
    pub const ACCENTS: [ThemeSlot; 6] = [
        ThemeSlot::Accent1,
        ThemeSlot::Accent2,
        ThemeSlot::Accent3,
        ThemeSlot::Accent4,
        ThemeSlot::Accent5,
        ThemeSlot::Accent6,
    ];
}

/// A theme's colours, by [`ThemeSlot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette(pub [Rgba; 12]);

impl Default for Palette {
    /// The Office theme's, as Kernova's own slides use them.
    fn default() -> Self {
        let hex = |rgb: u32| Rgba::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
        Palette(
            [
                0x000000, 0xFFFFFF, 0x44546A, 0xE7E6E6, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000,
                0x5B9BD5, 0x70AD47, 0x0563C1, 0x954F72,
            ]
            .map(hex),
        )
    }
}

impl Palette {
    pub fn get(&self, slot: ThemeSlot) -> Rgba {
        self.0[slot as usize]
    }

    /// The same colours with dark and light changed over, for drawing on a
    /// dark page: what is written in the text colour stays readable.
    pub fn on_dark(mut self) -> Palette {
        self.0
            .swap(ThemeSlot::Dark1 as usize, ThemeSlot::Light1 as usize);
        self.0
            .swap(ThemeSlot::Dark2 as usize, ThemeSlot::Light2 as usize);
        self
    }
}

/// What a [`Color`] starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Base {
    Rgb(u8, u8, u8),
    Theme(ThemeSlot),
}

/// A colour of a shape: fixed, or the theme's, changed as DrawingML changes
/// colours. The changes apply in the order of the fields. Each is a share:
/// 1 changes nothing for all but `lum_off`, which adds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Color {
    pub base: Base,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub tint: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub shade: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub sat_mod: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub lum_mod: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lum_off: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub alpha: f32,
}

fn one() -> f32 {
    1.0
}

fn is_one(value: &f32) -> bool {
    *value == 1.0
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

impl Color {
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color::from_base(Base::Rgb(r, g, b))
    }

    pub const fn theme(slot: ThemeSlot) -> Self {
        Color::from_base(Base::Theme(slot))
    }

    const fn from_base(base: Base) -> Self {
        Color {
            base,
            tint: 1.0,
            shade: 1.0,
            sat_mod: 1.0,
            lum_mod: 1.0,
            lum_off: 0.0,
            alpha: 1.0,
        }
    }

    /// With its lightness times `lum_mod` and then `lum_off` more, as
    /// Office's palettes make a colour's lighter and darker rows.
    pub const fn lum(self, lum_mod: f32, lum_off: f32) -> Self {
        Color {
            lum_mod,
            lum_off,
            ..self
        }
    }

    pub const fn alpha(self, alpha: f32) -> Self {
        Color { alpha, ..self }
    }

    /// The colour to draw with, in a theme.
    pub fn resolve(&self, palette: &Palette) -> Rgba {
        let base = match self.base {
            Base::Rgb(r, g, b) => Rgba::rgb(r, g, b),
            Base::Theme(slot) => palette.get(slot),
        };
        let mut rgb = [base.r, base.g, base.b].map(|v| f64::from(v) / 255.0);
        if self.tint != 1.0 {
            let share = f64::from(self.tint).clamp(0.0, 1.0);
            rgb = rgb.map(|c| to_srgb(to_linear(c) * share + (1.0 - share)));
        }
        if self.shade != 1.0 {
            let share = f64::from(self.shade).clamp(0.0, 1.0);
            rgb = rgb.map(|c| to_srgb(to_linear(c) * share));
        }
        if self.sat_mod != 1.0 || self.lum_mod != 1.0 || self.lum_off != 0.0 {
            let (h, s, l) = to_hsl(rgb);
            rgb = from_hsl(
                h,
                (s * f64::from(self.sat_mod)).clamp(0.0, 1.0),
                (l * f64::from(self.lum_mod) + f64::from(self.lum_off)).clamp(0.0, 1.0),
            );
        }
        let [r, g, b] = rgb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        Rgba {
            r,
            g,
            b,
            a: (self.alpha.clamp(0.0, 1.0) * f32::from(base.a)).round() as u8,
        }
    }
}

fn to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Hue in turns, saturation and lightness from 0 to 1.
fn to_hsl([r, g, b]: [f64; 3]) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-9 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    ((h / 6.0).rem_euclid(1.0), s, l)
}

fn from_hsl(h: f64, s: f64, l: f64) -> [f64; 3] {
    let reach = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n: f64| {
        let k = (n + h * 12.0).rem_euclid(12.0);
        l - reach * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_palette_rows_come_out_as_office_shows_them() {
        let palette = Palette::default();
        let accent = Color::theme(ThemeSlot::Accent1);
        let hex = |c: Rgba| format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b);
        assert_eq!(hex(accent.resolve(&palette)), "4472C4");
        // 淡色 80%, 淡色 40%, 深色 25%, as PowerPoint's colour picker has them.
        assert_eq!(hex(accent.lum(0.2, 0.8).resolve(&palette)), "DAE3F3");
        assert_eq!(hex(accent.lum(0.6, 0.4).resolve(&palette)), "8FAADC");
        assert_eq!(hex(accent.lum(0.75, 0.0).resolve(&palette)), "2F5597");
    }

    #[test]
    fn a_dark_page_swaps_text_and_paper() {
        let palette = Palette::default().on_dark();
        assert_eq!(palette.get(ThemeSlot::Dark1), Rgba::WHITE);
        assert_eq!(palette.get(ThemeSlot::Accent2), Rgba::rgb(0xED, 0x7D, 0x31));
    }

    #[test]
    fn a_plain_colour_is_saved_without_its_changes() {
        let saved = serde_json::to_string(&Color::rgb(1, 2, 3)).unwrap();
        assert_eq!(saved, r#"{"base":{"rgb":[1,2,3]}}"#);
        assert_eq!(
            serde_json::from_str::<Color>(&saved).unwrap(),
            Color::rgb(1, 2, 3)
        );
    }
}
