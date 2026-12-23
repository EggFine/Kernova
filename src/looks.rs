//! How shapes look, for every window that has them: the menus of 填充,
//! 线条 and 效果 as PowerPoint's 形状格式 has them, for slides' shapes and
//! backgrounds, table cells, and charts and their parts.
//!
//! A menu is given only what there is now (a [`Fill`](kernova_slides::Fill),
//! an [`Outline`](kernova_slides::Outline) or
//! [`Effects`](kernova_slides::Effects)), the theme ([`LooksTheme`]), whether
//! pictures can be used, and whom to hand each change: a [`Change`], an
//! edit to make to the value, which the window makes to each thing it is
//! for and records as a step to undo. The menus know nothing of the
//! window; what they keep of their own (the tab shown, which end of a
//! gradient a colour is for) lives with them while they are open, and the
//! colours used lately are shared by every menu, as Office's are.
//!
//! Every colour picked from the theme's is kept as the theme's, so a look
//! changes with the theme. The galleries' pictures are drawn as the slide
//! draws shapes, so each shows exactly what picking it gives.

mod effects;
mod fill;
mod line;
mod pane;
mod previews;

#[allow(unused_imports)] // The 设置形状格式 pane and the charts' take them next.
pub(crate) use effects::{EFFECT_KINDS, EffectsGallery, EffectsMenu};
#[allow(unused_imports)]
pub(crate) use fill::{FillMenu, kind_of, light_variation, page_presets};
pub(crate) use line::{DASHES, LineMenu, some_line};
#[allow(unused_imports)]
pub(crate) use pane::{
    ColourButton, EffectsPane, FillPane, FormatPane, LinePane, NumberField, PANE_WIDTH, Section,
    SliderRow, row,
};

use gpui_kit::{App, ElementId, Global, Window};
use kernova_slides::{Color, Palette};
use neo_look::Hex;
use neo_ui::ColourMenu;
use std::rc::Rc;

/// The theme a menu picks colours from and draws its pictures in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LooksTheme {
    pub(crate) palette: Palette,
    /// Whether the page is dark, with light text on it.
    pub(crate) dark: bool,
    /// What the page is coloured: what the galleries' pictures are drawn
    /// on.
    pub(crate) page: Color,
}

impl LooksTheme {
    /// A colour a menu gave back: the theme's that it shows there, so that
    /// it changes with the theme, or else that colour as it is.
    pub(crate) fn picked(&self, hex: Hex) -> Color {
        crate::colours::picked(&self.palette, hex)
    }

    /// The text colour that reads best on the page.
    pub(crate) fn text(&self) -> Color {
        self.palette.readable_on(self.page)
    }
}

/// An edit a menu hands its window.
pub(crate) struct Change<T: ?Sized> {
    /// What to do to the value of each thing the menu is for.
    pub(crate) edit: Rc<dyn Fn(&mut T)>,
    /// Whether it finishes what the menu was opened for, as a colour picked
    /// or a preset does: the window may close the menu.
    pub(crate) done: bool,
    /// The control a slider's moves come from, for each move of one drag
    /// to be the same step to undo; `None` for anything else.
    pub(crate) setting: Option<Setting>,
}

/// A slider of the pane and the drag it is in: the moves of one drag are
/// one step to undo, and the next drag is a step of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Setting {
    pub(crate) name: &'static str,
    pub(crate) drag: u64,
}

/// How many times a slider has been taken hold of.
#[derive(Default)]
struct Drags(u64);

impl Global for Drags {}

impl Setting {
    /// The slider `name`, in the drag now.
    pub(crate) fn now(name: &'static str, cx: &App) -> Self {
        Setting {
            name,
            drag: cx.try_global::<Drags>().map_or(0, |drags| drags.0),
        }
    }

    /// A slider taken hold of: what it does from now on is a new step.
    pub(crate) fn grabbed(cx: &mut App) {
        cx.default_global::<Drags>().0 += 1;
    }
}

impl<T: ?Sized> Change<T> {
    pub(crate) fn new(edit: impl Fn(&mut T) + 'static, done: bool) -> Self {
        Change {
            edit: Rc::new(edit),
            done,
            setting: None,
        }
    }
}

/// Whom a menu hands its changes.
pub(crate) type OnChange<T> = Rc<dyn Fn(Change<T>, &mut Window, &mut App)>;

/// What a menu does when it hands on something else: opens the pane for
/// more settings, or a picture file read for a fill.
pub(crate) type OnMore = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type OnPicture = Rc<dyn Fn(Result<Vec<u8>, String>, &mut Window, &mut App)>;

/// The tab each menu showed last, by the menu's id, so that it opens
/// on it again.
#[derive(Default)]
struct Tabs(std::collections::HashMap<gpui_kit::SharedString, usize>);

impl Global for Tabs {}

pub(crate) fn tab_shown(id: &gpui_kit::SharedString, cx: &App) -> Option<usize> {
    cx.try_global::<Tabs>()
        .and_then(|tabs| tabs.0.get(id).copied())
}

pub(crate) fn show_tab(id: gpui_kit::SharedString, tab: usize, cx: &mut App) {
    cx.default_global::<Tabs>().0.insert(id, tab);
}

/// The colours used lately in any of the menus.
#[derive(Default)]
struct Recent(Vec<Hex>);

impl Global for Recent {}

pub(crate) fn recent_colours(cx: &App) -> Vec<Hex> {
    cx.try_global::<Recent>()
        .map(|recent| recent.0.clone())
        .unwrap_or_default()
}

pub(crate) fn remember_colour(colour: Hex, cx: &mut App) {
    ColourMenu::remember(&mut cx.default_global::<Recent>().0, colour);
}

/// A colour menu as the documents' are: 主题颜色 named as Office names
/// them, 标准色, 最近使用的颜色 and 其他颜色, with the colour there is, as
/// the theme shows it, ringed.
pub(crate) fn colour_menu(
    id: impl Into<ElementId>,
    label: &'static str,
    theme: &LooksTheme,
    now: Option<Color>,
    cx: &App,
) -> ColourMenu {
    let palette = theme.palette;
    let to_hex = crate::colours::to_hex;
    let row = |row: &[Color; 10]| row.iter().copied().map(to_hex).collect();
    ColourMenu::new(id)
        .theme(palette.rows().iter().map(row).collect())
        .standard(neo_look::standard_colours())
        .recent(recent_colours(cx))
        .more("其他颜色…")
        .selected(now.map(|color| to_hex(color.resolved(&palette))))
        .named(move |hex| crate::colours::name(crate::colours::picked(&palette, hex)))
        .accessibility_label(label)
}

/// An id made of a menu's id and the name of one of its parts.
pub(crate) fn part(id: &str, name: &str) -> gpui_kit::SharedString {
    format!("{id}-{name}").into()
}

/// An id made of a menu's id, a part's name and a number.
pub(crate) fn numbered(id: &str, name: &str, at: usize) -> ElementId {
    ElementId::NamedInteger(part(id, name), at as u64)
}
