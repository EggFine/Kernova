//! Colours as they are drawn.
//!
//! Shapes and charts are coloured with [`Color`], which may follow a theme;
//! it becomes an [`Rgba`] only as it is drawn, with the theme then in use.

use kernova_theme::{Color, Palette};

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

    /// What a colour looks like in a theme.
    pub fn of(color: Color, palette: &Palette) -> Self {
        color.resolved(palette).into()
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
}

impl From<Color> for Rgba {
    /// What the colour looks like now.
    fn from(color: Color) -> Self {
        let share = color.alpha().fraction().clamp(0.0, 1.0);
        Rgba {
            a: (share * 255.0).round() as u8,
            ..Rgba::rgb(color.r, color.g, color.b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_theme::{Share, ThemeSlot};

    #[test]
    fn a_colour_is_drawn_as_the_theme_in_use_has_it() {
        let palette = kernova_theme::ThemeColors::default().palette(true);
        let text = Color::theme(ThemeSlot::Text1).with_alpha(Share::of(0.4));
        let white = Rgba::WHITE.faded(0.4);
        assert_eq!(Rgba::of(text, &palette), white);
        assert_eq!(Rgba::of(Color::rgb(1, 2, 3), &palette), Rgba::rgb(1, 2, 3));
    }
}
