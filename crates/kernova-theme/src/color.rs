//! [`Color`], and how a theme's colour is made lighter or darker.

use crate::Palette;
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::hash::{Hash, Hasher};

/// A colour of text, a cell, a shape or a line.
///
/// `r`, `g` and `b` are what it looks like. Those of a theme's colour are
/// right for the theme it was last [resolved](Color::resolved) against, which
/// for a colour in a document, workbook or presentation is its theme.
#[derive(Clone, Copy)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    alpha: Share,
    theme: Option<ThemeColor>,
}

/// One of the theme's colours, changed as DrawingML changes colours. The
/// changes apply in the order of the fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeColor {
    #[serde(rename = "theme")]
    pub slot: ThemeSlot,
    /// How much of it is left when it is mixed with white, in linear light.
    #[serde(default = "Share::all", skip_serializing_if = "Share::is_all")]
    pub tint: Share,
    /// How much of it is left when it is mixed with black, in linear light.
    #[serde(default = "Share::all", skip_serializing_if = "Share::is_all")]
    pub shade: Share,
    /// What its saturation is multiplied by.
    #[serde(default = "Share::all", skip_serializing_if = "Share::is_all")]
    pub sat_mod: Share,
    /// What its lightness is multiplied by.
    #[serde(default = "Share::all", skip_serializing_if = "Share::is_all")]
    pub lum_mod: Share,
    /// What is then added to its lightness.
    #[serde(default, skip_serializing_if = "Share::is_none")]
    pub lum_off: Share,
}

/// The twelve colours of a theme, as something coloured names them.
///
/// Four of them have two names. `Text1` and `Background1` say what a colour
/// is for: on a light page the theme's dark colours are for text and its
/// light ones for what is behind it, and on a dark page it is the other way
/// round. `Dark1` and `Light1` name the colour itself, whatever the page: the
/// white text on a coloured shape is `Light1`, and stays white on a dark
/// page. See [`ThemeColors::palette`](crate::ThemeColors::palette).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeSlot {
    Text1,
    Background1,
    Text2,
    Background2,
    Accent1,
    Accent2,
    Accent3,
    Accent4,
    Accent5,
    Accent6,
    Link,
    FollowedLink,
    Dark1,
    Light1,
    Dark2,
    Light2,
}

/// A share of something in hundred thousandths, as Office Open XML counts
/// them.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Share(pub i32);

impl Share {
    pub const NONE: Share = Share(0);
    pub const ALL: Share = Share(100_000);

    /// The nearest to a fraction, such as 0.75.
    pub fn of(fraction: f64) -> Self {
        Share((fraction * 100_000.0).round() as i32)
    }

    pub fn fraction(self) -> f64 {
        f64::from(self.0) / 100_000.0
    }

    fn all() -> Self {
        Share::ALL
    }

    fn is_all(&self) -> bool {
        *self == Share::ALL
    }

    fn is_none(&self) -> bool {
        *self == Share::NONE
    }
}

impl ThemeSlot {
    pub const ALL: [ThemeSlot; 16] = [
        ThemeSlot::Text1,
        ThemeSlot::Background1,
        ThemeSlot::Text2,
        ThemeSlot::Background2,
        ThemeSlot::Accent1,
        ThemeSlot::Accent2,
        ThemeSlot::Accent3,
        ThemeSlot::Accent4,
        ThemeSlot::Accent5,
        ThemeSlot::Accent6,
        ThemeSlot::Link,
        ThemeSlot::FollowedLink,
        ThemeSlot::Dark1,
        ThemeSlot::Light1,
        ThemeSlot::Dark2,
        ThemeSlot::Light2,
    ];

    pub const ACCENTS: [ThemeSlot; 6] = [
        ThemeSlot::Accent1,
        ThemeSlot::Accent2,
        ThemeSlot::Accent3,
        ThemeSlot::Accent4,
        ThemeSlot::Accent5,
        ThemeSlot::Accent6,
    ];

    /// Its name in DrawingML's `a:schemeClr`.
    pub fn name(self) -> &'static str {
        match self {
            ThemeSlot::Text1 => "tx1",
            ThemeSlot::Background1 => "bg1",
            ThemeSlot::Text2 => "tx2",
            ThemeSlot::Background2 => "bg2",
            ThemeSlot::Accent1 => "accent1",
            ThemeSlot::Accent2 => "accent2",
            ThemeSlot::Accent3 => "accent3",
            ThemeSlot::Accent4 => "accent4",
            ThemeSlot::Accent5 => "accent5",
            ThemeSlot::Accent6 => "accent6",
            ThemeSlot::Link => "hlink",
            ThemeSlot::FollowedLink => "folHlink",
            ThemeSlot::Dark1 => "dk1",
            ThemeSlot::Light1 => "lt1",
            ThemeSlot::Dark2 => "dk2",
            ThemeSlot::Light2 => "lt2",
        }
    }

    /// The slot of a name in DrawingML's `a:schemeClr`.
    pub fn from_name(name: &str) -> Option<Self> {
        ThemeSlot::ALL.into_iter().find(|slot| slot.name() == name)
    }
}

impl From<ThemeSlot> for ThemeColor {
    fn from(slot: ThemeSlot) -> Self {
        ThemeColor {
            slot,
            tint: Share::ALL,
            shade: Share::ALL,
            sat_mod: Share::ALL,
            lum_mod: Share::ALL,
            lum_off: Share::NONE,
        }
    }
}

impl ThemeColor {
    /// The colour lighter by a share from 0 to 1, as the rows of Office's
    /// palettes above the middle are: 0.4 is 淡色 40%.
    pub fn lighter(slot: ThemeSlot, by: f64) -> Self {
        ThemeColor {
            lum_mod: Share::of(1.0 - by),
            lum_off: Share::of(by),
            ..slot.into()
        }
    }

    /// The colour darker by a share from 0 to 1, as the rows of Office's
    /// palettes below the middle are: 0.25 is 深色 25%.
    pub fn darker(slot: ThemeSlot, by: f64) -> Self {
        ThemeColor {
            lum_mod: Share::of(1.0 - by),
            ..slot.into()
        }
    }

    /// What it looks like with a palette's colours.
    fn look(&self, palette: &Palette) -> [u8; 3] {
        let mut rgb = fractions(palette.get(self.slot));
        if self.tint != Share::ALL {
            let left = self.tint.fraction().clamp(0.0, 1.0);
            rgb = rgb.map(|value| to_srgb(to_linear(value) * left + (1.0 - left)));
        }
        if self.shade != Share::ALL {
            let left = self.shade.fraction().clamp(0.0, 1.0);
            rgb = rgb.map(|value| to_srgb(to_linear(value) * left));
        }
        if self.sat_mod != Share::ALL || self.lum_mod != Share::ALL || self.lum_off != Share::NONE {
            let (hue, saturation, lightness) = to_hsl(rgb);
            let saturation = saturation * self.sat_mod.fraction();
            let lightness = lightness * self.lum_mod.fraction() + self.lum_off.fraction();
            rgb = from_hsl(hue, saturation.clamp(0.0, 1.0), lightness.clamp(0.0, 1.0));
        }
        rgb.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
    }
}

impl Color {
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);

    /// A fixed colour.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color {
            r,
            g,
            b,
            alpha: Share::ALL,
            theme: None,
        }
    }

    /// A colour that follows the theme. Until it goes into a model, it looks
    /// as in the Office theme.
    pub fn theme(color: impl Into<ThemeColor>) -> Self {
        let color = Color {
            theme: Some(color.into()),
            ..Color::BLACK
        };
        color.resolved(&Palette::default())
    }

    /// The colour as opaque as a share says.
    pub const fn with_alpha(self, alpha: Share) -> Self {
        Color { alpha, ..self }
    }

    /// How opaque it is.
    pub fn alpha(&self) -> Share {
        self.alpha
    }

    /// Which of the theme's colours it is, if it is no fixed one.
    pub fn theme_color(&self) -> Option<ThemeColor> {
        self.theme
    }

    /// The colour with its lightness times one number and then another added,
    /// each from 0 to 1, on top of what was done to it before: what
    /// DrawingML's `lumMod` and `lumOff` do. One of the theme's stays the
    /// theme's.
    pub fn lit(self, times: f64, more: f64) -> Self {
        let (hue, saturation, lightness) = to_hsl(fractions(self));
        let lightness = (lightness * times + more).clamp(0.0, 1.0);
        let looks = from_hsl(hue, saturation, lightness);
        let [r, g, b] = looks.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8);
        let theme = self.theme.map(|theme| ThemeColor {
            lum_mod: Share::of(theme.lum_mod.fraction() * times),
            lum_off: Share::of(theme.lum_off.fraction() * times + more),
            ..theme
        });
        Color {
            r,
            g,
            b,
            theme,
            ..self
        }
    }

    /// The fixed colour that looks as this one does now.
    pub fn fixed(self) -> Self {
        Color {
            theme: None,
            ..self
        }
    }

    /// The colour as it looks with a palette's colours.
    pub fn resolved(self, palette: &Palette) -> Self {
        let Some(theme) = &self.theme else {
            return self;
        };
        let [r, g, b] = theme.look(palette);
        Color { r, g, b, ..self }
    }

    /// Whether a version of Kernova that knows only `#RRGGBB` can read it.
    pub fn is_plain(&self) -> bool {
        self.theme.is_none() && self.alpha == Share::ALL
    }

    /// Parses `RRGGBB`, with or without a leading `#`.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let hex = hex.strip_prefix('#').unwrap_or(hex);
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        Some(Color::rgb(channel(0)?, channel(2)?, channel(4)?))
    }

    /// Formats what it looks like as `RRGGBB` in upper case, without `#`, as
    /// Office Open XML writes colours.
    pub fn to_hex(self) -> String {
        format!("{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// What tells two colours apart: not what a theme's looks like.
    fn identity(&self) -> (Share, Option<ThemeColor>, [u8; 3]) {
        let rgb = match self.theme {
            Some(_) => [0; 3],
            None => [self.r, self.g, self.b],
        };
        (self.alpha, self.theme, rgb)
    }
}

impl PartialEq for Color {
    fn eq(&self, other: &Self) -> bool {
        self.identity() == other.identity()
    }
}

impl Eq for Color {}

impl Hash for Color {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.identity().hash(state);
    }
}

impl fmt::Debug for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.to_hex())?;
        if self.alpha != Share::ALL {
            write!(f, " alpha {}", self.alpha.fraction())?;
        }
        match &self.theme {
            Some(theme) => write!(f, " ({theme:?})"),
            None => Ok(()),
        }
    }
}

/// A colour as a file holds it when `#RRGGBB` does not say it all.
#[derive(Serialize, Deserialize)]
struct Described {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rgb: Option<String>,
    #[serde(flatten)]
    theme: Option<ThemeColor>,
    #[serde(default = "Share::all", skip_serializing_if = "Share::is_all")]
    alpha: Share,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Saved {
    Hex(String),
    Described(Described),
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let hex = || format!("#{}", self.to_hex());
        if self.is_plain() {
            return serializer.serialize_str(&hex());
        }
        let described = Described {
            rgb: self.theme.is_none().then(hex),
            theme: self.theme,
            alpha: self.alpha,
        };
        described.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fixed = |hex: &str| {
            Color::from_hex(hex).ok_or_else(|| D::Error::custom(format!("invalid color {hex:?}")))
        };
        match Saved::deserialize(deserializer)? {
            Saved::Hex(hex) => fixed(&hex),
            Saved::Described(described) => {
                let color = match (described.theme, &described.rgb) {
                    (Some(theme), _) => Color::theme(theme),
                    (None, Some(hex)) => fixed(hex)?,
                    (None, None) => return Err(D::Error::custom("a color without a value")),
                };
                Ok(color.with_alpha(described.alpha))
            }
        }
    }
}

fn fractions(color: Color) -> [f64; 3] {
    [color.r, color.g, color.b].map(|value| f64::from(value) / 255.0)
}

/// How light a colour is, from 0 for black to 1 for white.
pub(crate) fn lightness(color: Color) -> f64 {
    to_hsl(fractions(color)).2
}

/// How much light a colour gives, from 0 to 1, as the eye weighs its parts.
pub(crate) fn luminance(color: Color) -> f64 {
    let [r, g, b] = fractions(color).map(to_linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(value: f64) -> f64 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// Hue in turns, saturation and lightness from 0 to 1.
fn to_hsl([r, g, b]: [f64; 3]) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let spread = max - min;
    if spread < 1e-9 {
        return (0.0, 0.0, lightness);
    }
    let saturation = if lightness > 0.5 {
        spread / (2.0 - max - min)
    } else {
        spread / (max + min)
    };
    let hue = if max == r {
        (g - b) / spread
    } else if max == g {
        (b - r) / spread + 2.0
    } else {
        (r - g) / spread + 4.0
    };
    ((hue / 6.0).rem_euclid(1.0), saturation, lightness)
}

fn from_hsl(hue: f64, saturation: f64, lightness: f64) -> [f64; 3] {
    let reach = saturation * lightness.min(1.0 - lightness);
    [0.0, 8.0, 4.0].map(|start: f64| {
        let at = (start + hue * 12.0).rem_euclid(12.0);
        lightness - reach * (at - 3.0).min(9.0 - at).clamp(-1.0, 1.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ThemeColors;

    #[test]
    fn hex_color_round_trip() {
        let color = Color::from_hex("#0563c1").unwrap();
        assert_eq!(color, Color::rgb(0x05, 0x63, 0xC1));
        assert_eq!(color.to_hex(), "0563C1");
        assert_eq!(Color::from_hex("12345"), None);
        assert_eq!(Color::from_hex("zz0000"), None);
        assert_eq!(Color::from_hex("é0000"), None);
    }

    /// The rows PowerPoint's colour picker shows under the first accent of
    /// the Office theme.
    #[test]
    fn the_rows_of_the_palette_look_as_in_office() {
        let accent = ThemeSlot::Accent1;
        let look = |color: ThemeColor| Color::theme(color).to_hex();
        assert_eq!(look(accent.into()), "4472C4");
        assert_eq!(look(ThemeColor::lighter(accent, 0.8)), "DAE3F3");
        assert_eq!(look(ThemeColor::lighter(accent, 0.6)), "B4C7E7");
        assert_eq!(look(ThemeColor::lighter(accent, 0.4)), "8FAADC");
        assert_eq!(look(ThemeColor::darker(accent, 0.25)), "2F5597");
        assert_eq!(look(ThemeColor::darker(accent, 0.5)), "203864");
        // White has no lighter rows: its are 5 to 50 % darker.
        let paper = ThemeColor::darker(ThemeSlot::Background1, 0.05);
        assert_eq!(look(paper), "F2F2F2");
    }

    /// PowerPoint outlines a shape in half its fill's shade, and bands a
    /// table's rows in the 40 % and 20 % tints of its accent.
    #[test]
    fn shades_and_tints_are_in_linear_light() {
        let near = |color: ThemeColor, hex: &str| {
            let (color, office) = (Color::theme(color), Color::from_hex(hex).unwrap());
            for (one, other) in [
                (color.r, office.r),
                (color.g, office.g),
                (color.b, office.b),
            ] {
                assert!(one.abs_diff(other) <= 1, "{color:?}, not {hex}");
            }
        };
        let accent = ThemeColor::from(ThemeSlot::Accent1);
        let shade = Share(50_000);
        near(ThemeColor { shade, ..accent }, "2F528F");
        let tint = Share(40_000);
        near(ThemeColor { tint, ..accent }, "CFD5EA");
        let tint = Share(20_000);
        near(ThemeColor { tint, ..accent }, "E9EBF5");
    }

    #[test]
    fn a_theme_color_follows_the_theme() {
        let mut colors = ThemeColors::default();
        colors.accents[0] = Color::rgb(0x1F, 0x8A, 0x70);
        let accent = Color::theme(ThemeSlot::Accent1);
        let moved = accent.resolved(&colors.palette(false));
        assert_eq!(moved.to_hex(), "1F8A70");
        // It is still the same colour, and a fixed one stays as it is.
        assert_eq!(moved, accent);
        assert_ne!(moved.fixed(), accent.fixed());
        assert_eq!(moved.fixed(), Color::rgb(0x1F, 0x8A, 0x70));
        let red = Color::rgb(255, 0, 0);
        assert_eq!(red.resolved(&colors.palette(false)).to_hex(), "FF0000");

        // On a dark page text is light.
        let text = Color::theme(ThemeSlot::Text1);
        assert_eq!(text.resolved(&colors.palette(false)).to_hex(), "000000");
        assert_eq!(text.resolved(&colors.palette(true)).to_hex(), "FFFFFF");
        // White on a shape is white on any page.
        let white = Color::theme(ThemeSlot::Light1);
        assert_eq!(white.resolved(&colors.palette(false)).to_hex(), "FFFFFF");
        assert_eq!(white.resolved(&colors.palette(true)).to_hex(), "FFFFFF");
    }

    #[test]
    fn a_color_can_be_lit_more_than_once() {
        let accent = Color::theme(ThemeSlot::Accent1);
        let lighter = accent.lit(0.6, 0.4);
        assert_eq!(
            lighter,
            Color::theme(ThemeColor::lighter(ThemeSlot::Accent1, 0.4))
        );
        assert_eq!(lighter.to_hex(), "8FAADC");
        let darker = lighter.lit(0.5, 0.0).theme_color().unwrap();
        assert_eq!(
            (darker.lum_mod, darker.lum_off),
            (Share(30_000), Share(20_000))
        );
        let fixed = Color::rgb(0x44, 0x72, 0xC4).with_alpha(Share(50_000));
        assert_eq!(fixed.lit(0.6, 0.4).to_hex(), "8FAADC");
        assert_eq!(fixed.lit(0.6, 0.4).alpha(), Share(50_000));
    }

    #[test]
    fn files_hold_what_a_color_is() {
        let saved = |color: Color| serde_json::to_string(&color).unwrap();
        let accent = Color::theme(ThemeSlot::Accent2);
        let lighter = Color::theme(ThemeColor::lighter(ThemeSlot::Accent2, 0.4));
        let faded = Color::rgb(1, 2, 3).with_alpha(Share(40_000));
        assert_eq!(saved(Color::rgb(1, 2, 3)), r##""#010203""##);
        assert_eq!(saved(accent), r#"{"theme":"accent2"}"#);
        assert_eq!(
            saved(lighter),
            r#"{"theme":"accent2","lumMod":60000,"lumOff":40000}"#
        );
        assert_eq!(saved(faded), r##"{"rgb":"#010203","alpha":40000}"##);
        for color in [accent, lighter, faded, accent.with_alpha(Share(1))] {
            let back: Color = serde_json::from_str(&saved(color)).unwrap();
            assert_eq!(back, color);
            assert_eq!(back.to_hex(), color.to_hex());
            assert!(!color.is_plain());
        }
        for wrong in [r#""red""#, "{}", r#"{"theme":"accent9"}"#, r#"{"alpha":1}"#] {
            assert!(serde_json::from_str::<Color>(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn slots_have_drawingmls_names() {
        for slot in ThemeSlot::ALL {
            assert_eq!(ThemeSlot::from_name(slot.name()), Some(slot));
        }
        assert_eq!(ThemeSlot::from_name("dk2"), Some(ThemeSlot::Dark2));
        assert_eq!(ThemeSlot::from_name("phClr"), None);
    }
}
