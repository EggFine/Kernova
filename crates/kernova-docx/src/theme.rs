//! What of a document's formatting follows its theme: the names that
//! `w:rFonts`, `w:color` and `w:shd` have for the theme's fonts and colours,
//! read and written.
//!
//! Word writes what they stand for beside them, for programs that do not
//! know themes. Where a file has no theme, that is what counts.

use crate::xml::Element;
use kernova_document::{
    Color, Document, RunProps, Share, Theme, ThemeColor, ThemeFonts, ThemeSlot,
};
pub(crate) use kernova_ooxml::theme::FileTheme;

/// The theme of a file that is read, and what its names stand for.
#[derive(Clone, Debug, Default)]
pub(crate) struct Themed {
    /// `None` if the file has no theme.
    pub file: Option<FileTheme>,
    /// The colours that are not those of their names, by the settings.
    renamed: Vec<(ThemeSlot, ThemeSlot)>,
}

/// The attributes of an element that make a colour one of the theme's.
pub(crate) type ColorNames = [&'static str; 3];
pub(crate) const TEXT_COLOR: ColorNames = ["w:themeColor", "w:themeTint", "w:themeShade"];
pub(crate) const FILL_COLOR: ColorNames = ["w:themeFill", "w:themeFillTint", "w:themeFillShade"];

const COLORS: [(&str, ThemeSlot); 16] = [
    ("text1", ThemeSlot::Text1),
    ("background1", ThemeSlot::Background1),
    ("text2", ThemeSlot::Text2),
    ("background2", ThemeSlot::Background2),
    ("accent1", ThemeSlot::Accent1),
    ("accent2", ThemeSlot::Accent2),
    ("accent3", ThemeSlot::Accent3),
    ("accent4", ThemeSlot::Accent4),
    ("accent5", ThemeSlot::Accent5),
    ("accent6", ThemeSlot::Accent6),
    ("hyperlink", ThemeSlot::Link),
    ("followedHyperlink", ThemeSlot::FollowedLink),
    ("dark1", ThemeSlot::Dark1),
    ("light1", ThemeSlot::Light1),
    ("dark2", ThemeSlot::Dark2),
    ("light2", ThemeSlot::Light2),
];

/// The names of the theme's fonts, for a script each.
const FONTS: [(&str, &str); 6] = [
    ("majorHAnsi", ThemeFonts::HEADING_LATIN),
    ("majorAscii", ThemeFonts::HEADING_LATIN),
    ("majorEastAsia", ThemeFonts::HEADING_EAST_ASIAN),
    ("minorHAnsi", ThemeFonts::BODY_LATIN),
    ("minorAscii", ThemeFonts::BODY_LATIN),
    ("minorEastAsia", ThemeFonts::BODY_EAST_ASIAN),
];

impl Themed {
    /// The theme of a file with this theme part and these settings.
    pub fn new(theme: Option<&Element>, settings: Option<&Element>) -> Self {
        let mapping = settings.and_then(|settings| settings.child("w:clrSchemeMapping"));
        let slot = |name: &str| {
            let known = COLORS.iter().find(|(known, _)| *known == name.trim());
            known.map(|(_, slot)| *slot)
        };
        let usual = [
            ("w:t1", ThemeSlot::Text1, ThemeSlot::Dark1),
            ("w:bg1", ThemeSlot::Background1, ThemeSlot::Light1),
            ("w:t2", ThemeSlot::Text2, ThemeSlot::Dark2),
            ("w:bg2", ThemeSlot::Background2, ThemeSlot::Light2),
        ];
        let mut renamed = Vec::new();
        for (attribute, slot_of, normal) in usual {
            let mapped = mapping.and_then(|mapping| slot(mapping.attr(attribute)?));
            renamed.extend(mapped.filter(|to| *to != normal).map(|to| (slot_of, to)));
        }
        Themed {
            file: theme.filter(|root| root.is("a:theme")).map(FileTheme::read),
            renamed,
        }
    }

    /// The theme's font that a name such as `minorHAnsi` stands for, and
    /// whether the file's theme does name one there.
    pub fn font(&self, name: &str) -> Option<(&'static str, bool)> {
        let font = FONTS.iter().find(|(known, _)| *known == name.trim())?.1;
        Some((font, self.file.as_ref()?.fonts.contains(&font)))
    }

    /// The theme's colour that an element names, if it does.
    pub fn color(&self, element: &Element, [name, tint, shade]: ColorNames) -> Option<Color> {
        self.file.as_ref()?;
        let name = element.attr(name)?.trim();
        let slot = COLORS.iter().find(|(known, _)| *known == name)?.1;
        let renamed = self.renamed.iter().find(|(from, _)| *from == slot);
        let slot = renamed.map_or(slot, |(_, to)| *to);
        let left = |name: &str| element.attr(name).and_then(share).unwrap_or(1.0);
        let (tint, shade) = (left(tint), left(shade));
        // Of the lightness a tint leaves so much and adds the rest, and then
        // a shade leaves so much of both.
        Some(Color::theme(ThemeColor {
            lum_mod: Share::of(tint * shade),
            lum_off: Share::of((1.0 - tint) * shade),
            ..slot.into()
        }))
    }
}

/// The share that a tint or shade of two hexadecimal digits is. Word has a
/// whole share of a hundred in mind, for which there are not enough digits.
fn share(digits: &str) -> Option<f64> {
    let value = u8::from_str_radix(digits.trim(), 16).ok()?;
    // Word writes a half both as 7F and as 80.
    if value == 0x7F {
        return Some(0.5);
    }
    let percent = (0..=100u32).find(|percent| digits_of(f64::from(*percent) / 100.0) == value);
    Some(percent.map_or(f64::from(value) / 255.0, |percent| {
        f64::from(percent) / 100.0
    }))
}

fn digits_of(share: f64) -> u8 {
    (share.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The attribute that names one of the theme's fonts, such as `+mn-lt`,
/// instead of a typeface.
pub(crate) fn font_name(font: &str) -> Option<&'static str> {
    let known = FONTS.iter().find(|(_, name)| *name == font);
    known.map(|(name, _)| *name)
}

/// The attributes that make a colour one of the theme's. There are none for
/// a fixed one, or one that Word has no such words for.
pub(crate) fn color_names(color: Color, names: ColorNames) -> Vec<(&'static str, String)> {
    let Some(theme) = color.theme_color() else {
        return Vec::new();
    };
    let is_plain = [theme.tint, theme.shade, theme.sat_mod, color.alpha()]
        .into_iter()
        .all(|share| share == Share::ALL);
    let (left, more) = (theme.lum_mod.fraction(), theme.lum_off.fraction());
    // A tint and a shade, as they are read.
    let shade = left + more;
    if !is_plain || left < 0.0 || more < 0.0 || !(0.0..=1.00001).contains(&shade) {
        return Vec::new();
    }
    let tint = if shade > 0.0 { left / shade } else { 1.0 };
    let name = COLORS.iter().find(|(_, slot)| *slot == theme.slot);
    let [color, tinted, shaded] = names;
    let mut attributes: Vec<_> = name
        .map(|(name, _)| (color, (*name).to_owned()))
        .into_iter()
        .collect();
    for (name, share) in [(tinted, tint), (shaded, shade)] {
        let digits = digits_of(share);
        if digits != 0xFF {
            attributes.push((name, format!("{digits:02X}")));
        }
    }
    attributes
}

pub(crate) const CONTENT_TYPE: &str = "application/vnd.openxmlformats-officedocument.theme+xml";

/// The theme part of a document.
pub(crate) fn part(doc: &Document) -> String {
    let theme = doc.theme();
    kernova_ooxml::theme::write(&theme.name, &theme.colors, &theme.fonts)
}

/// Whether something in a document follows its theme, or that is not the one
/// every document starts with: then a file has to have it.
pub(crate) fn is_needed(doc: &Document) -> bool {
    let follows = |color: &Option<Color>| color.is_some_and(|color| color.theme_color().is_some());
    *doc.theme() != Theme::default()
        || doc.run_props().any(|props| {
            follows(&props.color) || follows(&props.highlight) || fonts(props).next().is_some()
        })
}

/// The theme's fonts that some formatting names.
pub(crate) fn fonts(props: &RunProps) -> impl Iterator<Item = &str> {
    let named = [&props.font_family, &props.font_family_east_asia];
    let named = named.into_iter().flatten().map(String::as_str);
    named.filter(|name| ThemeFonts::is_theme_font(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    fn themed(settings: &str) -> Themed {
        let theme = kernova_ooxml::theme::write("x", &Default::default(), &ThemeFonts::default());
        let settings = format!(
            r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{settings}</w:settings>"#
        );
        let (theme, settings) = (parse(theme.as_bytes()), parse(settings.as_bytes()));
        Themed::new(Some(&theme.unwrap()), Some(&settings.unwrap()))
    }

    fn color(attributes: &str) -> Element {
        let color = format!(
            r#"<w:color xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" {attributes}/>"#
        );
        parse(color.as_bytes()).unwrap()
    }

    #[test]
    fn colours_look_as_word_writes_beside_them_and_go_back_as_they_came() {
        let themed = themed("");
        // As Word has them, whose sums are off by one at times.
        for (name, shade, looks) in [
            ("accent1", "", "4472C4"),
            ("accent1", "w:themeTint=\"33\"", "D9E2F3"),
            ("accent1", "w:themeTint=\"99\"", "8EAADB"),
            ("accent1", "w:themeShade=\"BF\"", "2F5496"),
            ("accent2", "w:themeShade=\"80\"", "833C0B"),
            ("text1", "w:themeTint=\"A6\"", "595959"),
            ("background1", "w:themeShade=\"D9\"", "D9D9D9"),
            ("hyperlink", "", "0563C1"),
        ] {
            let element = color(&format!("w:val=\"000000\" w:themeColor=\"{name}\" {shade}"));
            let read = themed.color(&element, TEXT_COLOR).unwrap();
            let near = Color::from_hex(looks).unwrap();
            let apart = [(read.r, near.r), (read.g, near.g), (read.b, near.b)];
            assert!(
                apart.iter().all(|(a, b)| a.abs_diff(*b) <= 2),
                "{name} {shade}: {} {looks}",
                read.to_hex()
            );
            let names = color_names(read, TEXT_COLOR);
            let written: Vec<_> = names
                .iter()
                .map(|(name, value)| format!("{name}=\"{value}\""))
                .collect();
            let expected = format!("w:themeColor=\"{name}\" {shade}");
            assert_eq!(written.join(" "), expected.trim());
        }
        // What the menus of colours have is what Word's have.
        let read = themed.color(
            &color("w:themeColor=\"accent6\" w:themeShade=\"BF\""),
            TEXT_COLOR,
        );
        let menu = Color::theme(ThemeColor::darker(ThemeSlot::Accent6, 0.25));
        assert_eq!(read, Some(menu));
        let half = color("w:themeColor=\"accent1\" w:themeShade=\"7F\"");
        let menu = Color::theme(ThemeColor::darker(ThemeSlot::Accent1, 0.5));
        assert_eq!(themed.color(&half, TEXT_COLOR), Some(menu));
    }

    #[test]
    fn what_word_has_no_words_for_is_written_as_it_looks() {
        for theme in [
            ThemeColor {
                sat_mod: Share::of(1.2),
                ..ThemeSlot::Accent1.into()
            },
            ThemeColor {
                lum_mod: Share::of(1.1),
                ..ThemeSlot::Accent1.into()
            },
        ] {
            assert!(color_names(Color::theme(theme), TEXT_COLOR).is_empty());
        }
        let clear = Color::theme(ThemeSlot::Accent1).with_alpha(Share::of(0.5));
        assert!(color_names(clear, TEXT_COLOR).is_empty());
        assert!(color_names(Color::BLACK, TEXT_COLOR).is_empty());
    }

    #[test]
    fn settings_can_turn_the_page_dark() {
        let themed = themed(r#"<w:clrSchemeMapping w:bg1="dark1" w:t1="light1" w:t2="dark2"/>"#);
        let read = |name: &str| {
            let element = color(&format!("w:themeColor=\"{name}\""));
            themed
                .color(&element, TEXT_COLOR)
                .unwrap()
                .theme_color()
                .unwrap()
                .slot
        };
        assert_eq!(read("text1"), ThemeSlot::Light1);
        assert_eq!(read("background1"), ThemeSlot::Dark1);
        assert_eq!(read("text2"), ThemeSlot::Text2);
        assert_eq!(read("dark1"), ThemeSlot::Dark1);
    }

    #[test]
    fn without_a_theme_the_names_stand_for_nothing() {
        let themed = Themed::default();
        assert_eq!(themed.font("minorHAnsi"), None);
        assert_eq!(
            themed.color(&color("w:themeColor=\"accent1\""), TEXT_COLOR),
            None
        );
    }
}
