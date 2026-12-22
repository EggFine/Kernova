//! A slide master's theme: its colours, fonts and line widths, and the
//! colour map that says which theme colour "text 1" or "background 1" is.

use crate::color::Spelled;
use crate::package::Relationships;
use crate::units::{parse_number, percentage};
use crate::xml::Element;
use kernova_slides::{
    Background, Color, FontPair, Palette, Share, ThemeColor, ThemeColors, ThemeFonts, ThemeSlot,
};
use std::collections::HashMap;

/// The colour slots of a theme's colour scheme.
const SCHEME_SLOTS: &[&str] = &[
    "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

/// What a theme gives, as far as the importer uses it.
#[derive(Clone, Debug)]
pub(crate) struct Theme {
    name: String,
    colors: HashMap<String, Color>,
    major_latin: Option<String>,
    major_east_asian: Option<String>,
    minor_latin: Option<String>,
    minor_east_asian: Option<String>,
    /// The widths of the theme's three line styles, in EMU.
    line_widths: [i64; 3],
    /// The fills that `a:bgRef` and `a:fillRef` number, and the
    /// relationships their pictures are found with.
    fills: Vec<Element>,
    background_fills: Vec<Element>,
    pub rels: Relationships,
}

impl Default for Theme {
    /// The Office theme's colours and fonts, for a master without a theme.
    fn default() -> Self {
        let colors = [
            ("dk1", "000000"),
            ("lt1", "FFFFFF"),
            ("dk2", "44546A"),
            ("lt2", "E7E6E6"),
            ("accent1", "4472C4"),
            ("accent2", "ED7D31"),
            ("accent3", "A5A5A5"),
            ("accent4", "FFC000"),
            ("accent5", "5B9BD5"),
            ("accent6", "70AD47"),
            ("hlink", "0563C1"),
            ("folHlink", "954F72"),
        ]
        .into_iter()
        .filter_map(|(slot, hex)| Some((slot.to_owned(), Color::from_hex(hex)?)))
        .collect();
        Theme {
            name: kernova_slides::DEFAULT_THEME_NAME.to_owned(),
            colors,
            major_latin: None,
            major_east_asian: None,
            minor_latin: None,
            minor_east_asian: None,
            line_widths: [6350, 12700, 19050],
            fills: Vec::new(),
            background_fills: Vec::new(),
            rels: Relationships::default(),
        }
    }
}

impl Theme {
    /// Reads an `a:theme` part. What it lacks keeps the Office theme's
    /// values.
    pub fn parse(root: &Element) -> Theme {
        let mut theme = Theme::default();
        if let Some(name) = root.attr("name").filter(|name| !name.trim().is_empty()) {
            theme.name = name.to_owned();
        }
        let Some(elements) = root.child("a:themeElements") else {
            return theme;
        };
        let styles = elements.child("a:fmtScheme");
        let list = |name: &str| -> Vec<Element> {
            styles
                .and_then(|styles| styles.child(name))
                .map(|list| list.elements().cloned().collect())
                .unwrap_or_default()
        };
        theme.fills = list("a:fillStyleLst");
        theme.background_fills = list("a:bgFillStyleLst");
        if let Some(scheme) = elements.child("a:clrScheme") {
            let plain = ColorContext {
                theme: &Theme::default(),
                map: &ColorMap::default(),
                placeholder: None,
                deck: None,
            };
            for slot in SCHEME_SLOTS {
                if let Some(color) = scheme
                    .child(&format!("a:{slot}"))
                    .and_then(|entry| plain.resolve_in(entry))
                {
                    theme.colors.insert((*slot).to_owned(), color);
                }
            }
        }
        if let Some(fonts) = elements.child("a:fontScheme") {
            let read = |font: Option<&Element>| -> (Option<String>, Option<String>) {
                let Some(font) = font else {
                    return (None, None);
                };
                let typeface = |name: &str| {
                    font.child(name)
                        .and_then(|e| e.attr("typeface"))
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                        .map(str::to_owned)
                };
                // Office leaves `a:ea` empty and names the Chinese font per
                // script instead.
                let east_asian = typeface("a:ea").or_else(|| {
                    font.children_named("a:font")
                        .find(|f| f.attr("script") == Some("Hans"))
                        .and_then(|f| f.attr("typeface"))
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                        .map(str::to_owned)
                });
                (typeface("a:latin"), east_asian)
            };
            (theme.major_latin, theme.major_east_asian) = read(fonts.child("a:majorFont"));
            (theme.minor_latin, theme.minor_east_asian) = read(fonts.child("a:minorFont"));
        }
        if let Some(lines) = elements
            .child("a:fmtScheme")
            .and_then(|f| f.child("a:lnStyleLst"))
        {
            for (slot, line) in theme
                .line_widths
                .iter_mut()
                .zip(lines.children_named("a:ln"))
            {
                if let Some(width) = line.attr("w").and_then(parse_number) {
                    *slot = width.clamp(0.0, kernova_slides::MAX_LINE_WIDTH as f64) as i64;
                }
            }
        }
        theme
    }

    /// The fill `a:bgRef` means by `index`.
    pub fn background_fill(&self, index: usize) -> Option<&Element> {
        match index {
            0 | 1000 => None,
            1..1000 => self.fills.get(index - 1),
            _ => self.background_fills.get(index - 1001),
        }
    }

    /// The theme as a presentation has it, for a master with this theme,
    /// this colour map and this background.
    pub fn for_deck(
        &self,
        map: &ColorMap,
        background: Option<Background>,
    ) -> kernova_slides::Theme {
        let usual = kernova_slides::Theme::default();
        let color = |slot: &str| self.colors.get(slot).copied().unwrap_or(Color::BLACK);
        let font = |font: &Option<String>, usual: &str| font.as_deref().unwrap_or(usual).to_owned();
        let mut theme = kernova_slides::Theme {
            name: self.name.clone(),
            colors: ThemeColors {
                dark1: color("dk1"),
                light1: color("lt1"),
                dark2: color("dk2"),
                light2: color("lt2"),
                accents: [
                    color("accent1"),
                    color("accent2"),
                    color("accent3"),
                    color("accent4"),
                    color("accent5"),
                    color("accent6"),
                ],
                link: color("hlink"),
                followed_link: color("folHlink"),
            },
            fonts: ThemeFonts {
                heading: FontPair {
                    latin: font(&self.major_latin, &usual.fonts.heading.latin),
                    east_asian: font(&self.major_east_asian, &usual.fonts.heading.east_asian),
                },
                body: FontPair {
                    latin: font(&self.minor_latin, &usual.fonts.body.latin),
                    east_asian: font(&self.minor_east_asian, &usual.fonts.body.east_asian),
                },
            },
            dark: map.is_dark(),
            background: None,
        };
        // That of the background's own colour is the plain one.
        let plain = theme.background_color();
        theme.background = background.filter(|background| match background {
            Background::Solid(color) => color.fixed() != plain,
            _ => true,
        });
        theme
    }

    /// The width of the theme's line style `index`, counted from 1 as
    /// `a:lnRef` counts.
    pub fn line_width(&self, index: usize) -> i64 {
        self.line_widths[index.clamp(1, 3) - 1]
    }

    /// A font name, with theme font references such as `+mn-lt` (the minor
    /// Latin font) or `+mj-ea` (the major East Asian font) resolved. `None`
    /// for an empty name or a reference the theme cannot resolve.
    pub fn font(&self, typeface: &str) -> Option<String> {
        let typeface = typeface.trim();
        match typeface {
            "" => None,
            "+mj-lt" => self.major_latin.clone(),
            "+mj-ea" => self.major_east_asian.clone(),
            "+mn-lt" => self.minor_latin.clone(),
            "+mn-ea" => self.minor_east_asian.clone(),
            other if other.starts_with('+') => None,
            other => Some(other.to_owned()),
        }
    }
}

/// A master's `p:clrMap`: which scheme slot `bg1`, `tx1`, `bg2` and `tx2`
/// (and, rarely, the accents) stand for.
#[derive(Clone, Debug)]
pub(crate) struct ColorMap {
    map: HashMap<String, String>,
}

impl Default for ColorMap {
    fn default() -> Self {
        let map = [
            ("bg1", "lt1"),
            ("tx1", "dk1"),
            ("bg2", "lt2"),
            ("tx2", "dk2"),
        ]
        .into_iter()
        .map(|(from, to)| (from.to_owned(), to.to_owned()))
        .collect();
        ColorMap { map }
    }
}

impl ColorMap {
    pub fn parse(element: &Element) -> ColorMap {
        let mut map = ColorMap::default();
        for (key, value) in &element.attrs {
            if SCHEME_SLOTS.contains(&value.as_str()) {
                map.map.insert(key.clone(), value.clone());
            }
        }
        map
    }

    /// The map of a theme that is dark or not, and nothing else changed.
    pub fn plain(dark: bool) -> ColorMap {
        let mut map = ColorMap::default();
        if dark {
            for (name, slot) in [
                ("bg1", "dk1"),
                ("tx1", "lt1"),
                ("bg2", "dk2"),
                ("tx2", "lt2"),
            ] {
                map.map.insert(name.to_owned(), slot.to_owned());
            }
        }
        map
    }

    /// Whether the background is one of the theme's dark colours.
    pub fn is_dark(&self) -> bool {
        self.slot("bg1").starts_with("dk")
    }

    fn slot<'a>(&'a self, name: &'a str) -> &'a str {
        self.map.get(name).map_or(name, String::as_str)
    }
}

/// What of the presentation's theme, that of its first master, tells
/// whether a colour or font of a slide is its.
#[derive(Clone, Debug)]
pub(crate) struct Deck {
    pub palette: Palette,
    pub fonts: ThemeFonts,
}

impl From<&kernova_slides::Theme> for Deck {
    fn from(theme: &kernova_slides::Theme) -> Self {
        Deck {
            palette: theme.palette(),
            fonts: theme.fonts.clone(),
        }
    }
}

/// Everything needed to resolve a colour on a slide.
#[derive(Clone, Copy)]
pub(crate) struct ColorContext<'a> {
    pub theme: &'a Theme,
    pub map: &'a ColorMap,
    /// The colour `phClr` stands for, inside a style reference.
    pub placeholder: Option<Color>,
    /// The presentation's theme, for colours and fonts to be read as its:
    /// those of a master that has another one are fixed.
    pub deck: Option<&'a Deck>,
}

impl ColorContext<'_> {
    /// The colour "background 1" is.
    pub fn background(&self) -> Color {
        let slot = self.map.slot("bg1");
        self.theme
            .colors
            .get(slot)
            .copied()
            .unwrap_or(Color::rgb(255, 255, 255))
    }

    /// The colour of the first colour element inside `parent`, such as an
    /// `a:solidFill`'s.
    pub fn resolve_in(&self, parent: &Element) -> Option<Color> {
        parent.elements().find_map(|child| self.resolve(child))
    }

    /// A colour element (`a:srgbClr`, `a:schemeClr` and so on) with its
    /// modifiers applied. `None` for what is not a colour, or a scheme
    /// colour the theme lacks.
    pub fn resolve(&self, element: &Element) -> Option<Color> {
        let base =
            match element.name.as_str() {
                "a:srgbClr" => Color::from_hex(element.attr("val")?.trim()),
                "a:schemeClr" => {
                    let name = element.attr("val")?;
                    if name == "phClr" {
                        self.placeholder
                    } else {
                        self.scheme(name)
                    }
                }
                "a:sysClr" => element
                    .attr("lastClr")
                    .and_then(Color::from_hex)
                    .or_else(|| match element.attr("val")? {
                        "window" | "highlightText" | "btnHighlight" => {
                            Some(Color::rgb(255, 255, 255))
                        }
                        _ => Some(Color::BLACK),
                    }),
                "a:prstClr" => preset_color(element.attr("val")?),
                "a:scrgbClr" => {
                    let channel = |name: &str| {
                        let linear = percentage(element.attr(name)?)?.clamp(0.0, 1.0);
                        Some(to_srgb(linear))
                    };
                    Some(rgb_from_unit(channel("r")?, channel("g")?, channel("b")?))
                }
                "a:hslClr" => {
                    let hue = parse_number(element.attr("hue")?)? / 60_000.0;
                    let sat = percentage(element.attr("sat")?)?;
                    let lum = percentage(element.attr("lum")?)?;
                    let (r, g, b) = hsl_to_rgb(hue, sat.clamp(0.0, 1.0), lum.clamp(0.0, 1.0));
                    Some(rgb_from_unit(r, g, b))
                }
                _ => None,
            }?;
        Some(self.modified(base, element))
    }

    /// A colour of the scheme by its name: the presentation's theme colour
    /// of that name if it is that here too, or the fixed one it is.
    fn scheme(&self, name: &str) -> Option<Color> {
        let direct = self.map.slot(name);
        let fixed = self.theme.colors.get(direct).copied()?;
        let of_theme = |name: &str| {
            let slot = ThemeSlot::from_name(name)?;
            let color = Color::theme(slot).resolved(&self.deck?.palette);
            (color.to_hex() == fixed.to_hex()).then_some(color)
        };
        Some(of_theme(name).or_else(|| of_theme(direct)).unwrap_or(fixed))
    }

    /// Applies the colour modifiers Office uses for its palette's lighter
    /// and darker shades, `lumMod`, `lumOff`, `tint`, `shade` and `satMod`,
    /// and how opaque it is. Others are ignored.
    fn modified(&self, color: Color, element: &Element) -> Color {
        let unit = |v: u8| f64::from(v) / 255.0;
        let (mut r, mut g, mut b) = (unit(color.r), unit(color.g), unit(color.b));
        let mut alpha = color.alpha();
        let mut theme = color.theme_color();
        for modifier in element.elements() {
            let Some(value) = modifier.attr("val").and_then(percentage) else {
                theme = None;
                continue;
            };
            theme = match modifier.name.as_str() {
                "a:alpha" | "a:alphaMod" => theme,
                name => theme.and_then(|theme| changed(theme, name, Share::of(value))),
            };
            match modifier.name.as_str() {
                "a:lumMod" | "a:lumOff" | "a:satMod" => {
                    let (h, mut s, mut l) = rgb_to_hsl(r, g, b);
                    match modifier.name.as_str() {
                        "a:lumMod" => l *= value,
                        "a:lumOff" => l += value,
                        _ => s *= value,
                    }
                    (r, g, b) = hsl_to_rgb(h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
                }
                "a:shade" => {
                    let value = value.clamp(0.0, 1.0);
                    let shade = |c: f64| to_srgb(to_linear(c) * value);
                    (r, g, b) = (shade(r), shade(g), shade(b));
                }
                "a:tint" => {
                    let value = value.clamp(0.0, 1.0);
                    let tint = |c: f64| to_srgb(to_linear(c) * value + (1.0 - value));
                    (r, g, b) = (tint(r), tint(g), tint(b));
                }
                "a:alpha" => alpha = Share::of(value.clamp(0.0, 1.0)),
                "a:alphaMod" => alpha = Share::of((alpha.fraction() * value).clamp(0.0, 1.0)),
                _ => {}
            }
        }
        let color = match (theme, self.deck) {
            (Some(theme), Some(deck)) => Color::theme(theme).resolved(&deck.palette),
            _ => rgb_from_unit(r, g, b),
        };
        color.with_alpha(alpha)
    }

    /// The font a name means, as text has it: by its name for one of the
    /// presentation's theme's.
    pub fn font(&self, typeface: &str) -> Option<String> {
        let (name, font) = (typeface.trim(), self.theme.font(typeface)?);
        let is_deck_s = ThemeFonts::is_theme_font(name)
            && self
                .deck
                .is_some_and(|deck| deck.fonts.resolve(name) == font);
        Some(if is_deck_s { name.to_owned() } else { font })
    }

    /// How a font is written here: a theme's font by its name, unless that
    /// stands for another one on this slide.
    pub fn spell_font<'f>(&'f self, font: &'f str) -> &'f str {
        match self.deck {
            Some(deck)
                if ThemeFonts::is_theme_font(font) && self.font(font).as_deref() != Some(font) =>
            {
                deck.fonts.resolve(font)
            }
            _ => font,
        }
    }

    /// The colour an `a:schemeClr` is with the presentation's own theme.
    pub fn of_deck(&self, element: &Element) -> Option<Color> {
        let slot = ThemeSlot::from_name(element.attr("val")?)?;
        let color = Color::theme(slot).resolved(&self.deck?.palette);
        Some(self.modified(color, element))
    }

    /// How a colour is written here: as the theme's, unless its name stands
    /// for another colour on this slide.
    pub fn spell(&self, color: Color) -> Spelled {
        let same = color.theme_color().is_some_and(|theme| {
            let base = self.scheme(theme.slot.name());
            base.and_then(|base| base.theme_color()) == Some(theme.slot.into())
        });
        Spelled::of(if same { color } else { color.fixed() })
    }
}

/// A theme's colour with one more modifier, if it is one that can be kept
/// on top of those it has.
fn changed(color: ThemeColor, modifier: &str, value: Share) -> Option<ThemeColor> {
    let ThemeColor {
        slot,
        tint,
        shade,
        lum_mod,
        lum_off,
        sat_mod,
    } = color;
    let plain = ThemeColor::from(slot);
    // They apply in this order: tint, shade, then saturation and lightness.
    let light_as_it_was =
        (sat_mod, lum_mod, lum_off) == (plain.sat_mod, plain.lum_mod, plain.lum_off);
    match modifier {
        "a:tint" if tint == Share::ALL && shade == Share::ALL && light_as_it_was => {
            Some(ThemeColor {
                tint: value,
                ..color
            })
        }
        "a:shade" if shade == Share::ALL && light_as_it_was => Some(ThemeColor {
            shade: value,
            ..color
        }),
        "a:satMod" if sat_mod == Share::ALL => Some(ThemeColor {
            sat_mod: value,
            ..color
        }),
        "a:lumMod" if lum_mod == Share::ALL && lum_off == Share::NONE => Some(ThemeColor {
            lum_mod: value,
            ..color
        }),
        "a:lumOff" if lum_off == Share::NONE => Some(ThemeColor {
            lum_off: value,
            ..color
        }),
        _ => None,
    }
}

fn rgb_from_unit(r: f64, g: f64, b: f64) -> Color {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::rgb(byte(r), byte(g), byte(b))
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

/// Hue in degrees, saturation and lightness from 0 to 1.
fn rgb_to_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < f64::EPSILON {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    if s <= 0.0 {
        return (l, l, l);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let h = h.rem_euclid(360.0) / 360.0;
    let channel = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0))
}

/// The common preset colours; the others are rare enough to drop.
fn preset_color(name: &str) -> Option<Color> {
    let hex = match name {
        "black" => "000000",
        "white" => "FFFFFF",
        "red" => "FF0000",
        "green" => "008000",
        "lime" => "00FF00",
        "blue" => "0000FF",
        "yellow" => "FFFF00",
        "cyan" | "aqua" => "00FFFF",
        "magenta" | "fuchsia" => "FF00FF",
        "gray" | "grey" => "808080",
        "silver" => "C0C0C0",
        "maroon" => "800000",
        "navy" => "000080",
        "olive" => "808000",
        "purple" => "800080",
        "teal" => "008080",
        "orange" => "FFA500",
        "darkGray" | "dkGray" => "A9A9A9",
        "lightGray" | "ltGray" => "D3D3D3",
        _ => return None,
    };
    Color::from_hex(hex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    fn color(xml: &str) -> Option<Color> {
        let wrapped = format!(
            r#"<a:solidFill xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">{xml}</a:solidFill>"#
        );
        let element = parse(wrapped.as_bytes()).unwrap();
        let theme = Theme::default();
        let map = ColorMap::default();
        ColorContext {
            theme: &theme,
            map: &map,
            placeholder: Some(Color::rgb(1, 2, 3)),
            deck: None,
        }
        .resolve_in(&element)
    }

    #[test]
    fn colors_resolve_with_their_modifiers() {
        assert_eq!(
            color(r#"<a:srgbClr val="FF8000"/>"#),
            Color::from_hex("FF8000")
        );
        assert_eq!(color(r#"<a:schemeClr val="tx1"/>"#), Some(Color::BLACK));
        assert_eq!(
            color(r#"<a:schemeClr val="accent1"/>"#),
            Color::from_hex("4472C4")
        );
        assert_eq!(
            color(r#"<a:schemeClr val="phClr"/>"#),
            Some(Color::rgb(1, 2, 3))
        );
        assert_eq!(color(r#"<a:schemeClr val="nonsense"/>"#), None);
        // "Text 1, lighter 50%" is a mid grey.
        assert_eq!(
            color(
                r#"<a:schemeClr val="tx1"><a:lumMod val="50000"/><a:lumOff val="50000"/></a:schemeClr>"#
            ),
            Some(Color::rgb(128, 128, 128))
        );
        assert_eq!(
            color(r#"<a:sysClr val="windowText" lastClr="111111"/>"#),
            Color::from_hex("111111")
        );
        assert_eq!(
            color(r#"<a:sysClr val="window"/>"#),
            Some(Color::rgb(255, 255, 255))
        );
        assert_eq!(
            color(r#"<a:prstClr val="red"/>"#),
            Some(Color::rgb(255, 0, 0))
        );
        assert_eq!(
            color(r#"<a:scrgbClr r="100000" g="0" b="0"/>"#),
            Some(Color::rgb(255, 0, 0))
        );
        assert_eq!(
            color(r#"<a:hslClr hue="0" sat="100000" lum="50000"/>"#),
            Some(Color::rgb(255, 0, 0))
        );
        let shaded =
            color(r#"<a:srgbClr val="FFFFFF"><a:shade val="50000"/></a:srgbClr>"#).unwrap();
        assert!(shaded.r > 150 && shaded.r < 200, "{shaded:?}");
        assert_eq!(color(r#"<a:srgbClr val="zzzzzz"/>"#), None);
    }

    #[test]
    fn theme_fonts_and_colors() {
        let xml = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements>
            <a:clrScheme name="x"><a:dk1><a:srgbClr val="101010"/></a:dk1><a:accent1><a:srgbClr val="ABCDEF"/></a:accent1></a:clrScheme>
            <a:fontScheme name="x"><a:majorFont><a:latin typeface="Georgia"/><a:ea typeface=""/><a:font script="Hans" typeface="黑体"/></a:majorFont>
            <a:minorFont><a:latin typeface="Arial"/><a:ea typeface="宋体"/></a:minorFont></a:fontScheme>
            <a:fmtScheme name="x"><a:lnStyleLst><a:ln w="1"/><a:ln w="2"/><a:ln w="3"/></a:lnStyleLst></a:fmtScheme>
            </a:themeElements></a:theme>"#;
        let theme = Theme::parse(&parse(xml.as_bytes()).unwrap());
        assert_eq!(theme.font("+mj-lt").as_deref(), Some("Georgia"));
        assert_eq!(theme.font("+mj-ea").as_deref(), Some("黑体"));
        assert_eq!(theme.font("+mn-ea").as_deref(), Some("宋体"));
        assert_eq!(theme.font("+mn-cs"), None);
        assert_eq!(theme.font(" Arial ").as_deref(), Some("Arial"));
        assert_eq!(theme.colors["dk1"], Color::rgb(0x10, 0x10, 0x10));
        assert_eq!(theme.colors["lt1"], Color::rgb(255, 255, 255));
        assert_eq!(theme.line_width(2), 2);
        assert_eq!(theme.line_width(0), 1);
        assert_eq!(theme.line_width(9), 3);
        // A colour map can swap text and background.
        let map = r#"<p:clrMap xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" bg1="dk1" tx1="lt1"/>"#;
        let map = ColorMap::parse(&parse(map.as_bytes()).unwrap());
        let context = ColorContext {
            theme: &theme,
            map: &map,
            placeholder: None,
            deck: None,
        };
        let element = parse(br#"<a:schemeClr xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" val="tx1"/>"#).unwrap();
        assert_eq!(context.resolve(&element), Some(Color::rgb(255, 255, 255)));
    }
}
