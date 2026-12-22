//! A presentation's theme and a slide's background.
//!
//! A [`Theme`] is what PowerPoint's theme gives: twelve colours (two dark
//! and two light ones, six accents and the two link colours), the fonts
//! for headings and body text, and the master's background. Text, tables
//! and new shapes take its colours and fonts where they set none of their
//! own. A dark theme shows its light colour as text on its dark one, as
//! PowerPoint's colour map does when it swaps them.
//!
//! A slide's background, and the master's, is a [`Fill`] as a shape's is.

use crate::EditError;
use kernova_document::Color;
use kernova_drawing::style::Fill;
use kernova_shapes::check_fill;
use kernova_theme::{DEFAULT_THEME_NAME, Palette, ThemeColors, ThemeFonts};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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
    pub background: Option<Fill>,
}

impl Default for Theme {
    /// PowerPoint's own theme: its colours, Calibri for Latin text and
    /// 等线 for Chinese, white slides.
    fn default() -> Self {
        Theme {
            name: DEFAULT_THEME_NAME.into(),
            colors: ThemeColors::default(),
            fonts: ThemeFonts::default(),
            dark: false,
            background: None,
        }
    }
}

impl Theme {
    pub(crate) fn is_default(&self) -> bool {
        *self == Theme::default()
    }

    /// What the colours that follow the theme look like.
    pub fn palette(&self) -> Palette {
        self.colors.palette(self.dark)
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
    pub fn slide_background(&self) -> Fill {
        self.background
            .clone()
            .unwrap_or(Fill::Solid(self.background_color()))
    }

    /// The colour of text over a fill that has none of its own: the
    /// theme's dark or light one, whichever can be read there. `None` where
    /// the fill does not settle it, as no fill or a picture does not.
    pub fn text_color_on(&self, fill: &Fill) -> Option<Color> {
        let palette = self.palette();
        let behind = fill.ground(self.background_color(), &palette)?;
        Some(palette.readable_on(behind))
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
        self.background.iter().try_for_each(check_fill)?;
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

#[cfg(test)]
mod tests {
    use super::*;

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
