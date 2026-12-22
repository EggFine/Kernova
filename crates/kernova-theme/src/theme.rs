//! A theme's colours and fonts.

use crate::color::{lightness, luminance};
use crate::{Color, ThemeColor, ThemeSlot};
use serde::{Deserialize, Serialize};

/// The name of the theme files start with.
pub const DEFAULT_THEME_NAME: &str = "Office";

/// What a document or workbook is coloured and written with.
/// Presentations have more to theirs, made of the same parts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Theme {
    pub name: String,
    pub colors: ThemeColors,
    pub fonts: ThemeFonts,
}

/// The colours of a theme: fixed ones, by the names its `a:clrScheme` gives
/// them.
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

/// A font for Latin text and one for Chinese, as a theme names them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FontPair {
    pub latin: String,
    pub east_asian: String,
}

/// A theme's fonts: for titles, and for the rest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeFonts {
    pub heading: FontPair,
    pub body: FontPair,
}

/// What each [`ThemeSlot`] looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// In the order of [`ThemeColors::slots`].
    colors: [Color; 12],
    on_dark: bool,
}

impl Palette {
    pub fn get(&self, slot: ThemeSlot) -> Color {
        // On a dark page text and what is behind it change places.
        let (first, second) = if self.on_dark { (1, 0) } else { (0, 1) };
        self.colors[match slot {
            ThemeSlot::Dark1 => 0,
            ThemeSlot::Light1 => 1,
            ThemeSlot::Dark2 => 2,
            ThemeSlot::Light2 => 3,
            ThemeSlot::Text1 => first,
            ThemeSlot::Background1 => second,
            ThemeSlot::Text2 => first + 2,
            ThemeSlot::Background2 => second + 2,
            ThemeSlot::Accent1 => 4,
            ThemeSlot::Accent2 => 5,
            ThemeSlot::Accent3 => 6,
            ThemeSlot::Accent4 => 7,
            ThemeSlot::Accent5 => 8,
            ThemeSlot::Accent6 => 9,
            ThemeSlot::Link => 10,
            ThemeSlot::FollowedLink => 11,
        }]
    }

    /// The theme's colours as Office's colour menus offer them under
    /// 主题颜色: a row of the colours themselves, then five rows of each
    /// lighter or darker, by how light it is.
    pub fn rows(&self) -> [[Color; 10]; 6] {
        let slots = [
            ThemeSlot::Background1,
            ThemeSlot::Text1,
            ThemeSlot::Background2,
            ThemeSlot::Text2,
            ThemeSlot::Accent1,
            ThemeSlot::Accent2,
            ThemeSlot::Accent3,
            ThemeSlot::Accent4,
            ThemeSlot::Accent5,
            ThemeSlot::Accent6,
        ];
        std::array::from_fn(|row| {
            slots.map(|slot| {
                let color = match row.checked_sub(1) {
                    None => slot.into(),
                    Some(row) => self.shade(slot, row),
                };
                Color::theme(color).resolved(self)
            })
        })
    }

    /// The colour in one of the rows, from 0, below a slot's.
    fn shade(&self, slot: ThemeSlot, row: usize) -> ThemeColor {
        let lightness = lightness(self.get(slot));
        // Above 0 is lighter, below it darker.
        let steps = if lightness > 0.999 {
            [-0.05, -0.15, -0.25, -0.35, -0.5]
        } else if lightness > 0.8 {
            [-0.1, -0.25, -0.5, -0.75, -0.9]
        } else if lightness < 0.001 {
            [0.5, 0.35, 0.25, 0.15, 0.05]
        } else if lightness < 0.2 {
            [0.9, 0.75, 0.5, 0.25, 0.1]
        } else {
            [0.8, 0.6, 0.4, -0.25, -0.5]
        };
        if steps[row] > 0.0 {
            ThemeColor::lighter(slot, steps[row])
        } else {
            ThemeColor::darker(slot, -steps[row])
        }
    }

    /// The theme's dark or light text colour, whichever is easier to read on
    /// `behind`: for text without a colour of its own in a shape or cell
    /// that is filled. It is not what the page's text has: a pale shape on a
    /// dark page takes dark text.
    pub fn readable_on(&self, behind: Color) -> Color {
        self.text_on(behind, 1.0)
    }

    /// The colour of a shape's text that has none of its own, by what the
    /// shape is filled with. As in Office's own styles, that is the light
    /// one on all but pale colours: it reads more easily on a middling blue
    /// or green than the ratio of the luminances says.
    pub fn shape_text_on(&self, behind: Color) -> Color {
        // The two meet at a lightness (CIELAB's) of about 70.
        self.text_on(behind, 4.0)
    }

    /// The dark or the light text colour, whichever stands out more, the
    /// light one counting `favour` times.
    fn text_on(&self, behind: Color, favour: f64) -> Color {
        let ground = luminance(behind);
        let contrast = |slot| {
            let text = luminance(self.get(slot));
            (text.max(ground) + 0.05) / (text.min(ground) + 0.05)
        };
        let dark = contrast(ThemeSlot::Dark1) > favour * contrast(ThemeSlot::Light1);
        let slot = if dark {
            ThemeSlot::Dark1
        } else {
            ThemeSlot::Light1
        };
        Color::theme(slot).resolved(self)
    }

    /// The theme's colour that a menu showing [`Palette::rows`] means when
    /// it gives back what the colour looks like, or that look as a fixed
    /// colour if none of them has it.
    pub fn picked(&self, r: u8, g: u8, b: u8) -> Color {
        let looks = |color: &Color| (color.r, color.g, color.b) == (r, g, b);
        let mut colors = self.rows().into_iter().flatten();
        colors.find(looks).unwrap_or(Color::rgb(r, g, b))
    }
}

impl Default for Palette {
    /// The Office theme's, on a light page.
    fn default() -> Self {
        ThemeColors::default().palette(false)
    }
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            name: DEFAULT_THEME_NAME.into(),
            colors: ThemeColors::default(),
            fonts: ThemeFonts::default(),
        }
    }
}

impl Theme {
    pub fn is_default(&self) -> bool {
        *self == Theme::default()
    }

    /// What its colours look like on a light page.
    pub fn palette(&self) -> Palette {
        self.colors.palette(false)
    }
}

impl Default for ThemeColors {
    /// The Office theme's, from 2013 on.
    fn default() -> Self {
        ThemeColors {
            dark1: Color::rgb(0x00, 0x00, 0x00),
            light1: Color::rgb(0xFF, 0xFF, 0xFF),
            dark2: Color::rgb(0x44, 0x54, 0x6A),
            light2: Color::rgb(0xE7, 0xE6, 0xE6),
            accents: [
                Color::rgb(0x44, 0x72, 0xC4),
                Color::rgb(0xED, 0x7D, 0x31),
                Color::rgb(0xA5, 0xA5, 0xA5),
                Color::rgb(0xFF, 0xC0, 0x00),
                Color::rgb(0x5B, 0x9B, 0xD5),
                Color::rgb(0x70, 0xAD, 0x47),
            ],
            link: Color::rgb(0x05, 0x63, 0xC1),
            followed_link: Color::rgb(0x95, 0x4F, 0x72),
        }
    }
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

    /// What each slot looks like on a light page, or on a dark one, where the
    /// light colours are for text and the dark ones are behind it.
    pub fn palette(&self, on_dark: bool) -> Palette {
        Palette {
            colors: self.slots().map(|(_, color)| color.fixed()),
            on_dark,
        }
    }
}

impl FontPair {
    pub fn new(latin: &str, east_asian: &str) -> Self {
        FontPair {
            latin: latin.to_owned(),
            east_asian: east_asian.to_owned(),
        }
    }
}

impl Default for ThemeFonts {
    /// Calibri for Latin text and 等线 for Chinese, as the Office theme from
    /// 2013 on has them.
    fn default() -> Self {
        ThemeFonts {
            heading: FontPair::new("Calibri Light", "等线 Light"),
            body: FontPair::new("Calibri", "等线"),
        }
    }
}

impl ThemeFonts {
    /// The fonts' names where text follows the theme, as DrawingML writes
    /// them: `+mj-lt` for titles and `+mn-lt` for the rest, and `-ea` for
    /// Chinese.
    pub const HEADING_LATIN: &str = "+mj-lt";
    pub const HEADING_EAST_ASIAN: &str = "+mj-ea";
    pub const BODY_LATIN: &str = "+mn-lt";
    pub const BODY_EAST_ASIAN: &str = "+mn-ea";

    /// The font a name stands for: the theme's for the names above, and
    /// otherwise the one it names.
    pub fn resolve<'a>(&'a self, name: &'a str) -> &'a str {
        match name {
            Self::HEADING_LATIN => &self.heading.latin,
            Self::HEADING_EAST_ASIAN => &self.heading.east_asian,
            Self::BODY_LATIN => &self.body.latin,
            Self::BODY_EAST_ASIAN => &self.body.east_asian,
            name => name,
        }
    }

    /// Whether a name stands for one of the theme's fonts.
    pub fn is_theme_font(name: &str) -> bool {
        [
            Self::HEADING_LATIN,
            Self::HEADING_EAST_ASIAN,
            Self::BODY_LATIN,
            Self::BODY_EAST_ASIAN,
        ]
        .contains(&name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_that_follows_the_theme_is_in_its_fonts() {
        let fonts = ThemeFonts {
            heading: FontPair::new("Georgia", "宋体"),
            ..ThemeFonts::default()
        };
        assert_eq!(fonts.resolve(ThemeFonts::HEADING_LATIN), "Georgia");
        assert_eq!(fonts.resolve(ThemeFonts::HEADING_EAST_ASIAN), "宋体");
        assert_eq!(fonts.resolve(ThemeFonts::BODY_LATIN), "Calibri");
        assert_eq!(fonts.resolve(ThemeFonts::BODY_EAST_ASIAN), "等线");
        assert_eq!(fonts.resolve("Arial"), "Arial");
        assert!(ThemeFonts::is_theme_font("+mj-lt"));
        assert!(!ThemeFonts::is_theme_font("Arial"));
    }

    #[test]
    fn a_dark_page_changes_text_and_background_over() {
        let colors = ThemeColors::default();
        let (light, dark) = (colors.palette(false), colors.palette(true));
        assert_eq!(
            light.get(ThemeSlot::Text1),
            dark.get(ThemeSlot::Background1)
        );
        assert_eq!(
            light.get(ThemeSlot::Background2),
            dark.get(ThemeSlot::Text2)
        );
        for slot in [ThemeSlot::Accent3, ThemeSlot::Light1, ThemeSlot::Dark2] {
            assert_eq!(light.get(slot), dark.get(slot));
        }
    }

    /// The Office theme's rows as PowerPoint shows them.
    #[test]
    fn a_menu_offers_offices_rows_and_gives_back_theme_colours() {
        let palette = Palette::default();
        let rows = palette.rows();
        let column = |at: usize| rows.map(|row| row[at].to_hex());
        assert_eq!(
            column(0),
            ["FFFFFF", "F2F2F2", "D9D9D9", "BFBFBF", "A6A6A6", "808080"]
        );
        assert_eq!(
            column(1),
            ["000000", "808080", "595959", "404040", "262626", "0D0D0D"]
        );
        assert_eq!(
            column(4),
            ["4472C4", "DAE3F3", "B4C7E7", "8FAADC", "2F5597", "203864"]
        );
        assert_eq!(rows[1][2].to_hex(), "D0CECE");

        let blue = palette.picked(0x8F, 0xAA, 0xDC);
        assert_eq!(
            blue.theme_color(),
            Some(ThemeColor::lighter(ThemeSlot::Accent1, 0.4))
        );
        let red = palette.picked(0xC0, 0, 0);
        assert_eq!(red, Color::rgb(0xC0, 0, 0));

        // On a dark page the first column is what is behind text, and black.
        let dark = ThemeColors::default().palette(true).rows();
        assert_eq!(dark[0][0], Color::theme(ThemeSlot::Background1));
        assert_eq!(dark[0][0].to_hex(), "000000");
        assert_eq!(dark[1][0].to_hex(), "808080");
    }

    #[test]
    fn text_on_a_filled_shape_can_be_read_on_any_page() {
        let colors = ThemeColors {
            dark1: Color::rgb(0x0B, 0x10, 0x26),
            light1: Color::rgb(0xEE, 0xF2, 0xFF),
            ..ThemeColors::default()
        };
        for on_dark in [false, true] {
            let palette = colors.palette(on_dark);
            let on = |hex| palette.readable_on(Color::from_hex(hex).unwrap());
            assert_eq!(on("FFF2CC"), Color::theme(ThemeSlot::Dark1));
            assert_eq!(on("FFF2CC").to_hex(), "0B1026");
            assert_eq!(on("203864"), Color::theme(ThemeSlot::Light1));
            assert_eq!(on("203864").to_hex(), "EEF2FF");
        }
        // White on the Office theme's blue, as PowerPoint writes there.
        let office = Palette::default();
        let blue = office.get(ThemeSlot::Accent1);
        assert_eq!(office.readable_on(blue).to_hex(), "FFFFFF");
    }

    #[test]
    fn text_on_shapes_is_light_but_on_pale_ones() {
        let office = Theme::default().palette();
        let light = |slot: ThemeSlot| {
            let color = office.shape_text_on(Color::theme(slot).resolved(&office));
            color == Color::theme(ThemeSlot::Light1)
        };
        // All of Office's accents but the gold one.
        let accents = ThemeSlot::ACCENTS.map(light);
        assert_eq!(accents, [true, true, true, false, true, true]);
        assert!(light(ThemeSlot::Dark2) && !light(ThemeSlot::Light2));
    }

    #[test]
    fn a_theme_is_saved_by_the_names_of_its_parts() {
        let theme = Theme::default();
        let json = serde_json::to_value(&theme).unwrap();
        assert_eq!(json["colors"]["accents"][0], "#4472C4");
        assert_eq!(json["fonts"]["body"]["eastAsian"], "等线");
        assert_eq!(serde_json::from_value::<Theme>(json).unwrap(), theme);
        assert!(serde_json::from_str::<Theme>("{}").unwrap().is_default());
    }
}
