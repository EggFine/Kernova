//! The menus a document's colours are picked from.
//!
//! They show the theme's colours as Office's do. One picked there is kept as
//! the theme's own, so that it changes with the theme; any other is kept as
//! it is, though it look like one of the theme's.

use gpui_kit::{Div, ElementId, Hsla, SharedString, Styled as _, div};
use kernova_document::{Color, Palette, ThemeSlot};
use neo_look::Hex;
use neo_ui::{ColourMenu, ColourPick, ColourSource};

pub(crate) fn to_hex(color: Color) -> Hex {
    Hex::new(color.r, color.g, color.b)
}

fn from_hex(hex: Hex) -> (u8, u8, u8) {
    let [r, g, b] = hex.parts();
    let part = |value: f32| (value * 255.).round() as u8;
    (part(r), part(g), part(b))
}

/// The colour picked in a menu; `None` for 自动 and for 无填充.
pub(crate) fn picked(palette: &Palette, pick: &ColourPick) -> Option<Color> {
    if let ColourSource::Theme { column, row } = pick.from {
        let rows = palette.rows();
        return rows.get(row).and_then(|row| row.get(column)).copied();
    }
    let (r, g, b) = from_hex(pick.colour?);
    Some(Color::rgb(r, g, b))
}

/// Which of a menu's swatches a colour is: only a colour of the theme's is
/// one of those under 主题颜色.
fn source(palette: &Palette, color: Color, recent: &[Hex]) -> ColourSource {
    if color.theme_color().is_some() {
        let rows = palette.rows();
        let place = |is_it: &dyn Fn(&Color) -> bool| {
            rows.iter().enumerate().find_map(|(row, colors)| {
                let column = colors.iter().position(is_it)?;
                Some(ColourSource::Theme { column, row })
            })
        };
        // The theme has two names for some of its colours.
        return place(&|other| other.theme_color() == color.theme_color())
            .or_else(|| place(&|other| to_hex(*other) == to_hex(color)))
            .unwrap_or(ColourSource::More);
    }
    let hex = to_hex(color);
    let standard = neo_look::standard_colours().iter().position(|s| *s == hex);
    let lately = || recent.iter().position(|r| *r == hex);
    standard
        .map(ColourSource::Standard)
        .or_else(|| lately().map(ColourSource::Recent))
        .unwrap_or(ColourSource::More)
}

/// Puts a colour first under 最近使用的颜色. One of the theme's is not put
/// there, where it could not follow the theme any more.
pub(crate) fn remember(recent: &mut Vec<Hex>, color: Color) {
    if color.theme_color().is_none() {
        ColourMenu::remember(recent, to_hex(color));
    }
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
    id: impl Into<ElementId>,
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
        .selected_from(now.map(|color| source(&palette, color, recent)))
        .named(move |hex| {
            let (r, g, b) = from_hex(hex);
            name(palette.picked(r, g, b))
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{Theme, ThemeColor};

    /// What a menu tells of a pick of one of its swatches.
    fn pick(palette: &Palette, from: ColourSource) -> ColourPick {
        let hex = match from {
            ColourSource::Theme { column, row } => to_hex(palette.rows()[row][column]),
            ColourSource::Standard(at) => neo_look::standard_colours()[at],
            _ => Hex::new(1, 2, 3),
        };
        ColourPick::new(Some(hex), from)
    }

    #[test]
    fn only_a_colour_picked_among_the_themes_is_the_themes() {
        let palette = Theme::default().palette();
        let picked = |from| picked(&palette, &pick(&palette, from)).expect("a colour");
        let theme = |column, row| ColourSource::Theme { column, row };
        assert_eq!(picked(theme(4, 0)), Color::theme(ThemeSlot::Accent1));
        let darker = ThemeColor::darker(ThemeSlot::Accent1, 0.5);
        assert_eq!(picked(theme(4, 5)), Color::theme(darker));
        assert_eq!(picked(ColourSource::More), Color::rgb(1, 2, 3));

        // The standard orange looks like the fourth accent, and is not it.
        let (orange, accent) = (picked(ColourSource::Standard(2)), picked(theme(7, 0)));
        assert_eq!(to_hex(orange), to_hex(accent));
        assert_eq!(orange.theme_color(), None);
        assert_eq!(accent, Color::theme(ThemeSlot::Accent4));
        // Each is ringed where it was picked.
        for from in [ColourSource::Standard(2), theme(7, 0), theme(4, 5)] {
            assert_eq!(source(&palette, picked(from), &[]), from);
        }
        let none = ColourPick::new(None, ColourSource::Automatic);
        assert_eq!(super::picked(&palette, &none), None);
    }

    #[test]
    fn what_was_used_lately_is_kept_without_the_themes() {
        let palette = Theme::default().palette();
        let mut recent = Vec::new();
        let own = Color::rgb(1, 2, 3);
        remember(&mut recent, own);
        remember(&mut recent, Color::theme(ThemeSlot::Accent1));
        assert_eq!(recent, [to_hex(own)]);
        assert_eq!(source(&palette, own, &recent), ColourSource::Recent(0));
        assert_eq!(source(&palette, own, &[]), ColourSource::More);
        // Text 1 by its other name.
        let dark = Color::theme(ThemeSlot::Dark1).resolved(&palette);
        let text = ColourSource::Theme { column: 1, row: 0 };
        assert_eq!(source(&palette, dark, &[]), text);
    }
}
