//! The menus a document's colours are picked from.
//!
//! They show the theme's colours as Office's do. The colour picked is
//! kept as the theme's own, so that it changes with the theme.

use gpui_kit::{Div, Hsla, SharedString, Styled as _, div};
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
