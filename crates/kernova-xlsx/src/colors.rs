//! Colours as SpreadsheetML writes them: `rgb`, a place in the `theme` with
//! a `tint`, or a place in an old list (`indexed`). One of the theme's is
//! kept as that, so that it goes on following the theme.

use crate::vocab::indexed_color;
use kernova_ooxml::xml::Element;
use kernova_sheet::{Color, Palette, Share, Theme, ThemeColor, ThemeColors, ThemeSlot};

/// The theme's colours by their numbers in SpreadsheetML, which has the
/// light ones before the dark.
const SLOTS: [ThemeSlot; 12] = [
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
    ThemeSlot::Link,
    ThemeSlot::FollowedLink,
];

/// Excel counts tints in this many steps.
const STEPS: f64 = 32_767.0;

/// What a file's colours are looked up in.
pub(crate) struct Colors {
    palette: Palette,
    /// The file's own list for `indexed`, if it has one.
    indexed: Vec<Color>,
}

impl Colors {
    pub fn new(theme: &Theme, styles: Option<&Element>) -> Colors {
        let own = styles
            .and_then(|styles| styles.child("x:colors"))
            .and_then(|colors| colors.child("x:indexedColors"));
        let entries = own.into_iter().flat_map(|own| own.entries("x:rgbColor"));
        Colors {
            palette: theme.palette(),
            indexed: entries
                .take(64)
                .map(|color| color.attr("rgb").and_then(rgb).unwrap_or(Color::BLACK))
                .collect(),
        }
    }

    /// The colour an element gives, or `None` for the automatic one.
    pub fn read(&self, element: &Element) -> Option<Color> {
        if matches!(element.attr("auto"), Some("1" | "true")) {
            return None;
        }
        let tint = element.attr("tint").and_then(|tint| tint.parse().ok());
        let tint = tint.filter(|tint: &f64| tint.is_finite()).unwrap_or(0.0);
        let tint = whole(tint.clamp(-1.0, 1.0));
        if let Some(color) = element.attr("rgb") {
            return Some(tinted(rgb(color)?, tint));
        }
        if let Some(place) = element.attr("theme").and_then(|t| t.parse::<usize>().ok()) {
            let slot = *SLOTS.get(place)?;
            let color = match tint {
                0.0 => slot.into(),
                _ if tint > 0.0 => ThemeColor::lighter(slot, tint),
                _ => ThemeColor::darker(slot, -tint),
            };
            return Some(Color::theme(color).resolved(&self.palette));
        }
        match element
            .attr("indexed")
            .and_then(|t| t.parse::<u32>().ok())?
        {
            // The window's text.
            64 => None,
            place => {
                let own = self.indexed.get(place as usize).copied();
                Some(tinted(own.or_else(|| indexed_color(place))?, tint))
            }
        }
    }

    /// The colour of a font; `None` where it is what text has anyway.
    pub fn of_text(&self, element: &Element) -> Option<Color> {
        let color = self.read(element)?;
        let plain = color.fixed() == Color::BLACK
            && color
                .theme_color()
                .is_none_or(|theme| theme == ThemeSlot::Text1.into());
        (!plain).then_some(color)
    }
}

/// `AARRGGBB`, or without the first two. What is see-through in Excel's
/// files is only ever a slip.
fn rgb(hex: &str) -> Option<Color> {
    Color::from_hex(match hex.len() {
        8 => hex.get(2..)?,
        _ => hex,
    })
}

fn tinted(color: Color, tint: f64) -> Color {
    match tint {
        0.0 => color,
        _ if tint > 0.0 => color.lit(1.0 - tint, tint),
        _ => color.lit(1.0 + tint, 0.0),
    }
}

/// Excel writes 0.4 as 0.39997558519241921, the step below it.
fn whole(tint: f64) -> f64 {
    let near = (tint * 100.0).round() / 100.0;
    match (tint - near).abs() < 1.5 / STEPS {
        true => near,
        false => tint,
    }
}

/// The attributes that give a colour: a place in the theme if it is one of
/// the theme's, the file has one and SpreadsheetML can say it.
pub(crate) fn attributes(color: Color, has_theme: bool) -> Vec<(&'static str, String)> {
    let theme = color.theme_color().filter(|_| has_theme);
    match theme.and_then(place) {
        Some((place, tint)) => {
            let mut attributes = vec![("theme", place.to_string())];
            if tint != 0.0 {
                let steps = (tint * STEPS).trunc() / STEPS;
                attributes.push(("tint", steps.to_string()));
            }
            attributes
        }
        None => vec![("rgb", format!("FF{}", color.to_hex()))],
    }
}

/// A theme colour's number and tint, unless more was done to it than
/// making it lighter or darker.
fn place(color: ThemeColor) -> Option<(usize, f64)> {
    let slot = match color.slot {
        ThemeSlot::Light1 => ThemeSlot::Background1,
        ThemeSlot::Dark1 => ThemeSlot::Text1,
        ThemeSlot::Light2 => ThemeSlot::Background2,
        ThemeSlot::Dark2 => ThemeSlot::Text2,
        slot => slot,
    };
    let place = SLOTS.iter().position(|known| *known == slot)?;
    if [color.tint, color.shade, color.sat_mod] != [Share::ALL; 3] {
        return None;
    }
    let (times, more) = (color.lum_mod.0, color.lum_off.0);
    let all = Share::ALL.0;
    let tint = match more {
        0 if (0..=all).contains(&times) => times - all,
        // To a hundred thousandth on each side.
        1.. if (times + more - all).abs() <= 2 => more,
        _ => return None,
    };
    Some((place, Share(tint).fraction()))
}

/// The colours of a theme part.
pub(crate) fn theme_colors(theme: &Element) -> ThemeColors {
    let mut colors = ThemeColors::default();
    let scheme = theme.child("a:themeElements");
    let Some(scheme) = scheme.and_then(|elements| elements.child("a:clrScheme")) else {
        return colors;
    };
    let read = |name: &str, color: &mut Color| {
        let entry = scheme.child(name);
        let hex = entry.and_then(|entry| {
            let fixed = entry.child("a:srgbClr").and_then(|c| c.attr("val"));
            fixed.or_else(|| entry.child("a:sysClr").and_then(|c| c.attr("lastClr")))
        });
        if let Some(read) = hex.and_then(Color::from_hex) {
            *color = read;
        }
    };
    read("a:dk1", &mut colors.dark1);
    read("a:lt1", &mut colors.light1);
    read("a:dk2", &mut colors.dark2);
    read("a:lt2", &mut colors.light2);
    for (i, accent) in colors.accents.iter_mut().enumerate() {
        read(&format!("a:accent{}", i + 1), accent);
    }
    read("a:hlink", &mut colors.link);
    read("a:folHlink", &mut colors.followed_link);
    colors
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(attributes: &str) -> Option<Color> {
        let xml = format!(
            r#"<color xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" {attributes}/>"#
        );
        let xml = kernova_ooxml::xml::parse(xml.as_bytes()).unwrap();
        Colors::new(&Theme::default(), None).read(&xml)
    }

    fn written(color: Color) -> String {
        let attributes = attributes(color, true).into_iter();
        let written = attributes.map(|(name, value)| format!(r#"{name}="{value}""#));
        written.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn every_colour_of_the_menu_goes_there_and_back() {
        let theme = Theme::default();
        for color in theme.palette().rows().concat() {
            let there = written(color);
            assert!(there.starts_with("theme="), "{color:?}: {there}");
            assert_eq!(read(&there), Some(color), "{there}");
        }
    }

    /// As Excel writes them, and shows them but for the last bit or two: it
    /// reckons hues and lightness in 240 steps.
    #[test]
    fn tints_are_excels() {
        for (attributes, look) in [
            (r#"theme="4""#, "4472C4"),
            (r#"theme="4" tint="0.7999816888943144""#, "D9E1F2"),
            (r#"theme="4" tint="0.5999938962981048""#, "B4C6E7"),
            (r#"theme="4" tint="0.3999755851924192""#, "8EA9DB"),
            (r#"theme="4" tint="-0.249977111117893""#, "305496"),
            (r#"theme="4" tint="-0.499984740745262""#, "203764"),
            (r#"theme="0" tint="-0.1499984740745262""#, "D9D9D9"),
            (r#"theme="1" tint="0.499984740745262""#, "808080"),
        ] {
            let color = read(attributes).unwrap();
            assert_eq!(written(color), attributes);
            let near = |a: u8, b: u8| a.abs_diff(b) <= 2;
            let excel = Color::from_hex(look).unwrap();
            assert!(
                near(color.r, excel.r) && near(color.g, excel.g) && near(color.b, excel.b),
                "{attributes}: {} and not {look}",
                color.to_hex()
            );
        }
    }

    #[test]
    fn what_a_tint_cannot_say_is_written_as_it_looks() {
        let mut color: ThemeColor = ThemeSlot::Accent2.into();
        color.sat_mod = Share::of(0.5);
        assert!(written(Color::theme(color)).starts_with("rgb="));
        assert_eq!(
            attributes(Color::theme(ThemeSlot::Accent2), false)[0].0,
            "rgb"
        );
        assert_eq!(read(r#"auto="1""#), None);
        assert_eq!(read(r#"theme="99""#), None);
        assert_eq!(read(r#"rgb="FF102030""#), Some(Color::rgb(16, 32, 48)));
    }
}
