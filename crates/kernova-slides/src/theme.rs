//! A presentation's theme and a slide's background.
//!
//! A [`Theme`] is what PowerPoint's theme gives: twelve colours (two dark
//! and two light ones, six accents and the two link colours), the fonts
//! for headings and body text, and the master's background. Text, tables
//! and new shapes take its colours and fonts where they set none of their
//! own. A dark theme shows its light colour as text on its dark one, as
//! PowerPoint's colour map does when it swaps them.
//!
//! A [`Background`] is a colour, a [`Gradient`] or a picture, for a slide
//! or for the theme's master.

use crate::EditError;
use kernova_document::{Color, ImageId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The most stops a gradient may have, as PowerPoint allows.
pub const MAX_GRADIENT_STOPS: usize = 10;

/// What fills a slide's background.
///
/// In a file, a colour is written as its hex code, which a background from
/// before gradients and pictures were possible is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Background {
    Solid(Color),
    Gradient(Gradient),
    Picture(BackgroundPicture),
}

/// A linear gradient: colours at places from 0 to 1 along a direction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gradient {
    /// Two to [`MAX_GRADIENT_STOPS`], in order of their places.
    pub stops: Vec<GradientStop>,
    /// The direction, in degrees clockwise from left to right, as
    /// DrawingML's `a:lin` gives it: 90 goes from the top down.
    #[serde(default)]
    pub angle: f32,
}

/// A colour at a place along a gradient, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradientStop {
    pub position: f32,
    pub color: Color,
}

/// A picture over the whole slide: stretched to it, or tiled at its own
/// size.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundPicture {
    pub image: ImageId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tile: bool,
}

impl Gradient {
    /// A gradient from one colour to another, `angle` degrees clockwise
    /// from left to right.
    pub fn two(from: Color, to: Color, angle: f32) -> Self {
        Gradient {
            stops: vec![
                GradientStop {
                    position: 0.0,
                    color: from,
                },
                GradientStop {
                    position: 1.0,
                    color: to,
                },
            ],
            angle,
        }
    }

    /// The colour at a place from 0 to 1, between the stops either side.
    pub fn color_at(&self, at: f32) -> Color {
        let Some(first) = self.stops.first() else {
            return Color::BLACK;
        };
        if at <= first.position {
            return first.color;
        }
        for pair in self.stops.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if at <= b.position {
                let span = (b.position - a.position).max(f32::EPSILON);
                return mix(a.color, b.color, (at - a.position) / span);
            }
        }
        self.stops.last().map_or(first.color, |stop| stop.color)
    }

    fn check(&self) -> Result<(), EditError> {
        let count = (2..=MAX_GRADIENT_STOPS).contains(&self.stops.len());
        let places = self
            .stops
            .iter()
            .all(|stop| stop.position.is_finite() && (0.0..=1.0).contains(&stop.position));
        let ordered = self
            .stops
            .windows(2)
            .all(|pair| pair[0].position <= pair[1].position);
        if count && places && ordered && self.angle.is_finite() {
            Ok(())
        } else {
            Err(EditError::Invalid(
                "a gradient needs 2 to 10 stops in order, at places from 0 to 1",
            ))
        }
    }

    /// The gradient made fit to keep: stops in order and in range, at least
    /// two, the angle within a turn.
    fn repair(&mut self) {
        self.stops.retain(|stop| stop.position.is_finite());
        for stop in &mut self.stops {
            stop.position = stop.position.clamp(0.0, 1.0);
        }
        self.stops.sort_by(|a, b| a.position.total_cmp(&b.position));
        self.stops.truncate(MAX_GRADIENT_STOPS);
        match self.stops.len() {
            0 => *self = Gradient::two(Color::rgb(0xFF, 0xFF, 0xFF), Color::BLACK, 90.0),
            1 => {
                let only = self.stops[0].color;
                *self = Gradient::two(only, only, self.angle);
            }
            _ => {}
        }
        if !self.angle.is_finite() {
            self.angle = 0.0;
        }
        self.angle = self.angle.rem_euclid(360.0);
    }
}

/// Partway from one colour to another.
fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let part = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color::rgb(part(a.r, b.r), part(a.g, b.g), part(a.b, b.b))
}

impl Background {
    /// The picture the background shows, if it is one.
    pub fn image(&self) -> Option<ImageId> {
        match self {
            Background::Picture(picture) => Some(picture.image),
            _ => None,
        }
    }

    /// A colour that stands for the background, as a slide's thumbnail or
    /// the choice of a text colour on it would take: the colour, or a
    /// gradient's middle. `None` for a picture.
    pub fn main_color(&self) -> Option<Color> {
        match self {
            Background::Solid(color) => Some(*color),
            Background::Gradient(gradient) => Some(gradient.color_at(0.5)),
            Background::Picture(_) => None,
        }
    }

    pub(crate) fn check(&self) -> Result<(), EditError> {
        match self {
            Background::Gradient(gradient) => gradient.check(),
            _ => Ok(()),
        }
    }

    pub(crate) fn repair(&mut self) {
        if let Background::Gradient(gradient) = self {
            gradient.repair();
        }
    }

    /// The background with its colours mapped through `map`.
    fn recolored(&self, map: &HashMap<Color, Color>) -> Background {
        let swap = |color: Color| map.get(&color).copied().unwrap_or(color);
        match self {
            Background::Solid(color) => Background::Solid(swap(*color)),
            Background::Gradient(gradient) => Background::Gradient(Gradient {
                stops: gradient
                    .stops
                    .iter()
                    .map(|stop| GradientStop {
                        color: swap(stop.color),
                        ..*stop
                    })
                    .collect(),
                angle: gradient.angle,
            }),
            Background::Picture(picture) => Background::Picture(*picture),
        }
    }
}

/// The colours of a theme.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeColors {
    /// Text on a light background, and a light theme's text.
    pub dark1: Color,
    /// The background of a light theme.
    pub light1: Color,
    pub dark2: Color,
    pub light2: Color,
    pub accents: [Color; 6],
    pub link: Color,
    pub followed_link: Color,
}

impl ThemeColors {
    /// Each colour, by the name DrawingML gives its slot.
    pub fn slots(&self) -> [(&'static str, Color); 12] {
        let [a1, a2, a3, a4, a5, a6] = self.accents;
        [
            ("dk1", self.dark1),
            ("lt1", self.light1),
            ("dk2", self.dark2),
            ("lt2", self.light2),
            ("accent1", a1),
            ("accent2", a2),
            ("accent3", a3),
            ("accent4", a4),
            ("accent5", a5),
            ("accent6", a6),
            ("hlink", self.link),
            ("folHlink", self.followed_link),
        ]
    }
}

/// A font for Latin text and one for Chinese, as a theme names them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FontPair {
    pub latin: String,
    pub east_asian: String,
}

impl FontPair {
    pub fn new(latin: &str, east_asian: &str) -> Self {
        FontPair {
            latin: latin.to_owned(),
            east_asian: east_asian.to_owned(),
        }
    }
}

/// A theme's fonts: for titles, and for the rest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeFonts {
    pub heading: FontPair,
    pub body: FontPair,
}

/// A presentation's theme.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Theme {
    pub name: String,
    pub colors: ThemeColors,
    pub fonts: ThemeFonts,
    /// Whether slides are dark, with the light colour as their text, as a
    /// theme whose colour map swaps them has.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dark: bool,
    /// The master's background, which slides without their own show; `None`
    /// is the background colour alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
}

/// The name of the theme presentations start with.
pub const DEFAULT_THEME_NAME: &str = "Office";

impl Default for Theme {
    /// PowerPoint's own theme: its colours, Calibri for Latin text and
    /// 等线 for Chinese, white slides.
    fn default() -> Self {
        let hex = |hex: &str| Color::from_hex(hex).unwrap_or(Color::BLACK);
        Theme {
            name: DEFAULT_THEME_NAME.into(),
            colors: ThemeColors {
                dark1: hex("000000"),
                light1: hex("FFFFFF"),
                dark2: hex("44546A"),
                light2: hex("E7E6E6"),
                accents: [
                    hex("4472C4"),
                    hex("ED7D31"),
                    hex("A5A5A5"),
                    hex("FFC000"),
                    hex("5B9BD5"),
                    hex("70AD47"),
                ],
                link: hex("0563C1"),
                followed_link: hex("954F72"),
            },
            fonts: ThemeFonts {
                heading: FontPair::new("Calibri Light", "等线 Light"),
                body: FontPair::new("Calibri", "等线"),
            },
            dark: false,
            background: None,
        }
    }
}

impl Theme {
    pub(crate) fn is_default(&self) -> bool {
        *self == Theme::default()
    }

    /// The colour text takes where it sets none.
    pub fn text_color(&self) -> Color {
        if self.dark {
            self.colors.light1
        } else {
            self.colors.dark1
        }
    }

    /// The colour of slides whose background is the theme's alone.
    pub fn background_color(&self) -> Color {
        if self.dark {
            self.colors.dark1
        } else {
            self.colors.light1
        }
    }

    /// What slides without a background of their own show.
    pub fn slide_background(&self) -> Background {
        self.background
            .clone()
            .unwrap_or(Background::Solid(self.background_color()))
    }

    pub fn accent1(&self) -> Color {
        self.colors.accents[0]
    }

    /// What each colour of this theme becomes when the presentation
    /// changes to `next`. Colours are kept as they look, not as the theme
    /// slot they came from, so what a colour was for decides: see
    /// [`Recolor`].
    pub fn recolor(&self, next: &Theme) -> Recolor {
        let mut colors = HashMap::new();
        let mut add = |from: Color, to: Color| {
            if from != to {
                colors.entry(from).or_insert(to);
            }
        };
        for ((_, from), (_, to)) in self.colors.slots().into_iter().zip(next.colors.slots()) {
            add(from, to);
        }
        // The shades and tints of the accents PowerPoint's styles draw
        // with: a shape's line and a table's bands.
        for (from, to) in self.colors.accents.into_iter().zip(next.colors.accents) {
            add(shade(from, LINE_SHADE), shade(to, LINE_SHADE));
            add(tint(from, BAND_TINT), tint(to, BAND_TINT));
            add(tint(from, LIGHT_BAND_TINT), tint(to, LIGHT_BAND_TINT));
        }
        let led = |from: Color, to: Color| {
            let mut map = HashMap::new();
            if from != to {
                map.insert(from, to);
            }
            for (from, to) in &colors {
                map.entry(*from).or_insert(*to);
            }
            map
        };
        Recolor {
            text: led(self.text_color(), next.text_color()),
            background: led(self.background_color(), next.background_color()),
            colors,
        }
    }

    pub(crate) fn check(&self) -> Result<(), EditError> {
        let fonts = [&self.fonts.heading, &self.fonts.body];
        if fonts
            .iter()
            .any(|pair| pair.latin.trim().is_empty() || pair.latin.len() > 256)
            || fonts.iter().any(|pair| pair.east_asian.len() > 256)
        {
            return Err(EditError::Invalid(
                "a theme names a Latin font for headings and for body text",
            ));
        }
        if let Some(background) = &self.background {
            background.check()?;
        }
        Ok(())
    }

    pub(crate) fn repair(&mut self) {
        let default = Theme::default();
        for (pair, fallback) in [
            (&mut self.fonts.heading, &default.fonts.heading),
            (&mut self.fonts.body, &default.fonts.body),
        ] {
            if pair.latin.trim().is_empty() || pair.latin.len() > 256 {
                pair.latin = fallback.latin.clone();
            }
            if pair.east_asian.len() > 256 {
                pair.east_asian = fallback.east_asian.clone();
            }
        }
        if let Some(background) = &mut self.background {
            background.repair();
        }
    }
}

/// A colour made darker as DrawingML's `a:shade` makes it: `amount` of
/// it, from 0 to 1, in linear light, the rest black. PowerPoint's shapes
/// are outlined in their fill's half shade.
pub fn shade(color: Color, amount: f32) -> Color {
    let amount = amount.clamp(0.0, 1.0);
    map_linear(color, |c| c * amount)
}

/// A colour made lighter as DrawingML's `a:tint` makes it: `amount` of
/// it, from 0 to 1, in linear light, the rest white. PowerPoint's tables
/// band their rows in their accent's 40 % and 20 % tints.
pub fn tint(color: Color, amount: f32) -> Color {
    let amount = amount.clamp(0.0, 1.0);
    map_linear(color, |c| 1.0 - (1.0 - c) * amount)
}

/// The shade a shape's line takes of its accent, and the tints of a
/// table's banded rows.
pub const LINE_SHADE: f32 = 0.5;
pub const BAND_TINT: f32 = 0.4;
pub const LIGHT_BAND_TINT: f32 = 0.2;

fn map_linear(color: Color, f: impl Fn(f32) -> f32) -> Color {
    let to_linear = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let to_srgb = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let s = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round().clamp(0.0, 255.0) as u8
    };
    let part = |v: u8| to_srgb(f(to_linear(v)));
    Color::rgb(part(color.r), part(color.g), part(color.b))
}

/// Maps the colours of a slide's background through `map`.
/// What colours become when a presentation changes theme, by what they
/// colour. A colour of the old theme takes the same slot's colour of the
/// new one; but white can be a light theme's background or the text on an
/// accent, and black its text, so text over the slide follows the themes'
/// text colours and backgrounds their background colours, whether the
/// themes are light or dark.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recolor {
    /// Fills, lines, and text on a filled shape or in a table.
    pub colors: HashMap<Color, Color>,
    /// Text over the slide's background.
    pub text: HashMap<Color, Color>,
    /// Slides' backgrounds.
    pub background: HashMap<Color, Color>,
}

pub(crate) fn recolor_background(
    background: &Option<Background>,
    map: &HashMap<Color, Color>,
) -> Option<Background> {
    background
        .as_ref()
        .map(|background| background.recolored(map))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_solid_background_reads_and_writes_as_a_colour() {
        let solid = Background::Solid(Color::rgb(0x20, 0x40, 0x60));
        let json = serde_json::to_string(&solid).unwrap();
        assert_eq!(json, "\"#204060\"");
        let back: Background = serde_json::from_str(&json).unwrap();
        assert_eq!(back, solid);
        let gradient = Background::Gradient(Gradient::two(Color::BLACK, Color::rgb(1, 2, 3), 90.0));
        let json = serde_json::to_string(&gradient).unwrap();
        assert_eq!(serde_json::from_str::<Background>(&json).unwrap(), gradient);
        let picture = Background::Picture(BackgroundPicture {
            image: ImageId(3),
            tile: true,
        });
        let json = serde_json::to_string(&picture).unwrap();
        assert_eq!(serde_json::from_str::<Background>(&json).unwrap(), picture);
    }

    #[test]
    fn shades_and_tints_match_powerpoints_line_and_table_colours() {
        let accent = Color::rgb(0x44, 0x72, 0xC4);
        let near = |a: Color, b: Color| {
            (i32::from(a.r) - i32::from(b.r)).abs() <= 1
                && (i32::from(a.g) - i32::from(b.g)).abs() <= 1
                && (i32::from(a.b) - i32::from(b.b)).abs() <= 1
        };
        let line = shade(accent, LINE_SHADE);
        assert!(near(line, Color::rgb(0x2F, 0x52, 0x8F)), "{line:?}");
        let band = tint(accent, BAND_TINT);
        assert!(near(band, Color::rgb(0xCF, 0xD5, 0xEA)), "{band:?}");
        let light = tint(accent, LIGHT_BAND_TINT);
        assert!(near(light, Color::rgb(0xE9, 0xEB, 0xF5)), "{light:?}");
    }

    #[test]
    fn gradients_mix_between_their_stops() {
        let gradient = Gradient::two(Color::BLACK, Color::rgb(200, 100, 0), 0.0);
        assert_eq!(gradient.color_at(0.5), Color::rgb(100, 50, 0));
        assert_eq!(gradient.color_at(-1.0), Color::BLACK);
        assert_eq!(gradient.color_at(2.0), Color::rgb(200, 100, 0));
        let mut broken = Gradient {
            stops: vec![GradientStop {
                position: 3.0,
                color: Color::BLACK,
            }],
            angle: f32::NAN,
        };
        broken.repair();
        assert!(broken.check().is_ok());
    }

    #[test]
    fn a_theme_change_maps_its_colours_to_the_next_ones() {
        let office = Theme::default();
        let mut next = Theme::default();
        next.colors.accents[0] = Color::rgb(0x1F, 0x8A, 0x70);
        next.colors.dark1 = Color::rgb(0x10, 0x10, 0x20);
        next.colors.light1 = Color::rgb(0xF0, 0xF0, 0xFF);
        next.dark = true;
        let recolor = office.recolor(&next);
        assert_eq!(recolor.colors[&office.accent1()], next.accent1());
        assert_eq!(
            recolor.colors[&shade(office.accent1(), LINE_SHADE)],
            shade(next.accent1(), LINE_SHADE)
        );
        // Black text over the slide becomes the dark theme's light text,
        // and the white background its dark one; white text on an accent
        // stays light.
        assert_eq!(recolor.text[&Color::BLACK], next.colors.light1);
        assert_eq!(
            recolor.background[&Color::rgb(0xFF, 0xFF, 0xFF)],
            next.colors.dark1
        );
        assert_eq!(
            recolor.colors[&Color::rgb(0xFF, 0xFF, 0xFF)],
            next.colors.light1
        );
        assert_eq!(recolor.text[&office.accent1()], next.accent1());
    }
}
