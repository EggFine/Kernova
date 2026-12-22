//! The colours of a document in the window: the menus they are picked from,
//! and text shown in its own colour on the window's surface.
//!
//! The menus show the theme's colours as Office's do. The colour picked is
//! kept as the theme's own, so that it changes with the theme.

use gpui_kit::{Div, Hsla, Rgba, SharedString, Styled as _, div};
use kernova_document::{Color, Palette, ThemeSlot};
use neo_look::Hex;
use neo_ui::ColourMenu;

pub(crate) fn to_hex(color: Color) -> Hex {
    Hex::new(color.r, color.g, color.b)
}

fn from_hex(hex: Hex) -> (u8, u8, u8) {
    let [r, g, b] = hex.parts();
    let part = |value: f32| (value * 255.).round() as u8;
    (part(r), part(g), part(b))
}

/// The colour a menu gave back: the theme's that it shows there, or else
/// that colour as it is.
pub(crate) fn picked(palette: &Palette, hex: Hex) -> Color {
    let (r, g, b) = from_hex(hex);
    palette.picked(r, g, b)
}

/// What a colour is called in tooltips and by a screen reader: a theme's as
/// Office names them (着色 1，淡色 80%), a standard one by its name, and
/// any other by its code.
pub(crate) fn name(color: Color) -> SharedString {
    let Some(theme) = color.theme_color() else {
        let standard = STANDARD_NAMES
            .iter()
            .zip(neo_look::standard_colours())
            .find(|(_, hex)| *hex == to_hex(color));
        return match standard {
            Some((name, _)) => (*name).into(),
            None if color == Color::BLACK => "黑色".into(),
            None if color == Color::rgb(0xFF, 0xFF, 0xFF) => "白色".into(),
            None => format!("#{}", color.to_hex()).into(),
        };
    };
    let slot = match theme.slot {
        ThemeSlot::Background1 | ThemeSlot::Light1 => "背景 1",
        ThemeSlot::Text1 | ThemeSlot::Dark1 => "文字 1",
        ThemeSlot::Background2 | ThemeSlot::Light2 => "背景 2",
        ThemeSlot::Text2 | ThemeSlot::Dark2 => "文字 2",
        ThemeSlot::Accent1 => "着色 1",
        ThemeSlot::Accent2 => "着色 2",
        ThemeSlot::Accent3 => "着色 3",
        ThemeSlot::Accent4 => "着色 4",
        ThemeSlot::Accent5 => "着色 5",
        ThemeSlot::Accent6 => "着色 6",
        ThemeSlot::Link => "超链接",
        ThemeSlot::FollowedLink => "已访问的超链接",
    };
    let percent = |share: f64| (share * 100.).round();
    let (kept, added) = (theme.lum_mod.fraction(), theme.lum_off.fraction());
    if added > 0. {
        format!("{slot}，淡色 {}%", percent(added)).into()
    } else if kept < 1. {
        format!("{slot}，深色 {}%", percent(1. - kept)).into()
    } else {
        slot.into()
    }
}

/// Office's names for [`neo_look::standard_colours`].
const STANDARD_NAMES: [&str; 10] = [
    "深红", "红色", "橙色", "黄色", "浅绿", "绿色", "浅蓝", "蓝色", "深蓝", "紫色",
];

/// A colour menu as Word's are: 主题颜色, 标准色, 最近使用的颜色 and
/// 其他颜色, with the colour there is ringed.
pub(crate) fn menu(
    id: &'static str,
    label: &'static str,
    palette: Palette,
    now: Option<Color>,
    recent: &[Hex],
) -> ColourMenu {
    let row = |row: &[Color; 10]| row.iter().copied().map(to_hex).collect();
    ColourMenu::new(id)
        .theme(palette.rows().iter().map(row).collect())
        .standard(neo_look::standard_colours())
        .recent(recent.iter().copied())
        .more("其他颜色…")
        .selected(now.map(to_hex))
        .named(move |hex| name(picked(&palette, hex)))
        .accessibility_label(label)
}

/// The colour a control stands for, as a swatch beside its words.
pub(crate) fn swatch(color: Color, edge: Hsla) -> Div {
    div()
        .size(neo_look::SWATCH)
        .flex_none()
        .rounded(gpui_kit::px(2.))
        .border_1()
        .border_color(edge)
        .bg(kernova_editor::layout::to_hsla(color))
}

/// The least contrast text is read at, WCAG's AA.
const LEAST: f32 = 4.5;

/// How bright a colour is to the eye, from 0 to 1, as WCAG counts it.
fn luminance(color: Hsla) -> f32 {
    let Rgba { r, g, b, .. } = color.into();
    let linear = |part: f32| match part <= 0.04045 {
        true => part / 12.92,
        false => ((part + 0.055) / 1.055).powf(2.4),
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// WCAG's contrast between two colours, from 1 to 21.
fn contrast(one: Hsla, other: Hsla) -> f32 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// `color`, a style's or a font's, as it can be read on `ground`: itself if
/// it can, else lighter on a dark ground and darker on a light one, in its
/// own hue and only as far as it takes.
///
/// Such a colour is made for white paper. Previews in the ribbon and in
/// menus show it on the window's surface, which may be nearly black, and a
/// dark blue would be all but invisible there. The document keeps its own.
pub(crate) fn legible(color: Hsla, ground: Hsla) -> Hsla {
    if contrast(color, ground) >= LEAST {
        return color;
    }
    // Whichever of black and white stands out more is where to go.
    let end = match luminance(ground) < 0.18 {
        true => 1.,
        false => 0.,
    };
    let at = |share: f32| Hsla {
        l: color.l + (end - color.l) * share,
        a: 1.,
        ..color
    };
    // The nearest that will do: contrast only grows on the way.
    let (mut low, mut high) = (0., 1.);
    for _ in 0..12 {
        let middle = (low + high) / 2.;
        match contrast(at(middle), ground) >= LEAST {
            true => high = middle,
            false => low = middle,
        }
    }
    at(high)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::rgb;

    #[test]
    fn colours_are_shown_so_that_they_can_be_read() {
        let (night, paper) = (Hsla::from(rgb(0x081213)), Hsla::from(rgb(0xF6FCFC)));
        // Word's title and headings, a link, and the standard colours.
        let colors = [
            0x17365D, 0x365F91, 0x4F81BD, 0x0563C1, 0xC00000, 0xFFFF00, 0x92D050, 0x00B0F0,
            0x002060, 0x7030A0, 0xD9D9D9, 0x000000, 0xFFFFFF,
        ];
        for color in colors {
            let color = Hsla::from(rgb(color));
            for ground in [night, paper] {
                let shown = legible(color, ground);
                let reached = contrast(shown, ground);
                assert!(reached >= LEAST, "{color:?} on {ground:?}: {reached}");
                match contrast(color, ground) >= LEAST {
                    true => assert_eq!(shown, color),
                    // No further than it takes, and in the same hue.
                    false => assert!(reached < LEAST + 0.1 && shown.h == color.h),
                }
            }
        }
    }

    #[test]
    fn a_dark_blue_stays_blue_on_the_night() {
        let title = legible(rgb(0x17365D).into(), rgb(0x081213).into());
        let Rgba { r, g, b, .. } = title.into();
        assert!(b > g && g > r, "{title:?}");
    }
}
