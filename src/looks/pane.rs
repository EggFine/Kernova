//! 设置形状格式, the pane down a window's right side for what the menus
//! leave out, made of parts any window can use: the pane itself with its
//! tabs ([`FormatPane`]), sections that fold ([`Section`]), rows of a
//! label and a control ([`row`]), sliders with a number beside them
//! ([`SliderRow`]), number fields ([`NumberField`]) and colour buttons
//! ([`ColourButton`]); and the pages a shape's look takes, as PowerPoint
//! groups them: 填充 ([`FillPane`]), 线条 ([`LinePane`]) and 效果
//! ([`EffectsPane`]).
//!
//! The pages are told what there is now and hand each change on, as the
//! menus are and do ([`Change`](super::Change)). A slider's moves while it
//! is held are one step to undo, marked by its [`Setting`]; a number typed
//! is a step of its own. A number field takes only what it can be, and
//! says what that is under it.

mod effects;
mod fill;
mod line;

pub(crate) use effects::EffectsPane;
pub(crate) use fill::FillPane;
pub(crate) use line::LinePane;

use super::{LooksTheme, Setting, colour_menu, part, remember_colour, show_tab, tab_shown};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_slides::Color;
use neo_ui::{Button, CollapsibleSection, ComboBox, Popover, Segmented, SelectSize, Slider};
use std::collections::HashMap;
use std::rc::Rc;

/// How wide the pane is.
pub(crate) const PANE_WIDTH: Pixels = px(300.);

/// How wide what a row sets is, before its control.
const LABEL: Pixels = px(72.);

/// How wide a number field is.
const NUMBER: Pixels = px(84.);

/// EMU in a point.
pub(super) const PT: f32 = 12_700.0;

/// A handler of a number: the value, and the slider it comes from if it
/// does.
pub(crate) type OnNumber = Rc<dyn Fn(f32, Option<Setting>, &mut Window, &mut App)>;

/// What a pane or a colour button does when it is closed or a colour is
/// picked.
type OnClose = Rc<dyn Fn(&mut Window, &mut App)>;
type OnColour = Rc<dyn Fn(Option<Color>, &mut Window, &mut App)>;

/// Which sections are open, by id, once they have been opened or shut.
#[derive(Default)]
struct Open(HashMap<SharedString, bool>);

impl Global for Open {}

/// A number written short: at most `places` decimals, without trailing
/// zeros.
pub(super) fn short(value: f32, places: usize) -> String {
    let text = format!("{value:.places$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    };
    if text == "-0" { "0".to_owned() } else { text }
}

/// A number as a field shows it: `12 磅`, `45°`, `30%`.
fn with_unit(value: f32, places: usize, unit: &str) -> String {
    let number = short(value, places);
    match unit {
        "" => number,
        "°" | "%" => format!("{number}{unit}"),
        _ => format!("{number} {unit}"),
    }
}

/// What is typed in a number field, with or without its unit.
pub(super) fn parse_number(text: &str, unit: &str) -> Option<f32> {
    let text = text.trim();
    let text = text.strip_suffix(unit).unwrap_or(text);
    let text = text
        .trim()
        .trim_end_matches("pt")
        .trim_end_matches('°')
        .trim_end_matches('%')
        .trim()
        .replace(['，', '。'], ".");
    let value: f32 = text.parse().ok()?;
    value.is_finite().then_some(value)
}

/// The pane: its title, a close button, its tabs, and the sections of the
/// tab shown. Which tab it shows is kept by its id: [`FormatPane::tab`].
#[derive(IntoElement)]
pub(crate) struct FormatPane {
    id: SharedString,
    title: SharedString,
    tabs: &'static [&'static str],
    above: Vec<AnyElement>,
    body: Vec<AnyElement>,
    on_close: Option<OnClose>,
}

impl FormatPane {
    pub(crate) fn new(id: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        FormatPane {
            id: id.into(),
            title: title.into(),
            tabs: &[],
            above: Vec::new(),
            body: Vec::new(),
            on_close: None,
        }
    }

    /// The tab the pane `id` shows, of `count`.
    pub(crate) fn tab(id: &str, count: usize, cx: &App) -> usize {
        tab_shown(&SharedString::from(id.to_owned()), cx)
            .unwrap_or(0)
            .min(count.saturating_sub(1))
    }

    /// Shows the tab `at` of the pane `id`.
    pub(crate) fn show(id: &str, at: usize, cx: &mut App) {
        show_tab(SharedString::from(id.to_owned()), at, cx);
    }

    /// The tabs across the top: 填充与线条, 效果, 大小与属性 and the
    /// thing's own.
    pub(crate) fn tabs(mut self, tabs: &'static [&'static str]) -> Self {
        self.tabs = tabs;
        self
    }

    /// Something over the tabs, such as which part of a chart it is for.
    #[allow(dead_code)] // The charts' pane takes it.
    pub(crate) fn above(mut self, element: impl IntoElement) -> Self {
        self.above.push(element.into_any_element());
        self
    }

    pub(crate) fn child(mut self, element: impl IntoElement) -> Self {
        self.body.push(element.into_any_element());
        self
    }

    pub(crate) fn on_close(mut self, on_close: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(on_close));
        self
    }
}

impl RenderOnce for FormatPane {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = cx.theme();
        let (border, background) = (look.border, look.background);
        let close = self.on_close.clone().map(|on_close| {
            Button::new(part(&self.id, "close"))
                .ghost()
                .xsmall()
                .icon(IconName::X)
                .tooltip("关闭")
                .accessibility_label("关闭窗格")
                .on_click(move |_, window, cx| on_close(window, cx))
        });
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .pl_3()
            .pr_2()
            .pt_2()
            .pb_1()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .children(close);
        let tabs = (!self.tabs.is_empty()).then(|| {
            let tab = Self::tab(&self.id, self.tabs.len(), cx);
            let id = self.id.clone();
            let tabs = self
                .tabs
                .iter()
                .fold(
                    Segmented::new(part(&self.id, "tab")).small().trough(),
                    |all, name| all.child(*name),
                )
                .selected_index(tab)
                .on_click(move |at: &usize, window, cx| {
                    show_tab(id.clone(), *at, cx);
                    window.refresh();
                });
            div().px_3().pb_1().child(tabs)
        });
        div()
            .id(self.id.clone())
            .w(PANE_WIDTH)
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(border)
            .bg(background)
            .child(header)
            .children(self.above)
            .children(tabs)
            .child(
                div()
                    .id(part(&self.id, "body"))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pb_4()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(self.body),
            )
    }
}

/// A section of the pane, with its name as the header that folds it. It
/// stays open or shut as it was last left.
#[derive(IntoElement)]
pub(crate) struct Section {
    id: SharedString,
    name: &'static str,
    open: bool,
    body: Vec<AnyElement>,
}

impl Section {
    /// A section, open until it is first shut.
    pub(crate) fn new(id: impl Into<SharedString>, name: &'static str) -> Self {
        Section {
            id: id.into(),
            name,
            open: true,
            body: Vec::new(),
        }
    }

    /// Whether it is open before it has been opened or shut.
    pub(crate) fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub(crate) fn child(mut self, element: impl IntoElement) -> Self {
        self.body.push(element.into_any_element());
        self
    }

    #[allow(dead_code)] // The charts' pane takes it.
    pub(crate) fn children(mut self, elements: impl IntoIterator<Item = AnyElement>) -> Self {
        self.body.extend(elements);
        self
    }
}

impl RenderOnce for Section {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = cx
            .try_global::<Open>()
            .and_then(|open| open.0.get(&self.id).copied())
            .unwrap_or(self.open);
        let id = self.id.clone();
        let header = Button::new(part(&self.id, "header"))
            .ghost()
            .compact()
            .w_full()
            .justify_start()
            .icon(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .label(self.name)
            .accessibility_expanded(open)
            .on_click(move |_, window, cx| {
                cx.default_global::<Open>().0.insert(id.clone(), !open);
                window.refresh();
            });
        CollapsibleSection::new(part(&self.id, "fold"), open)
            .accessibility_label(self.name)
            .header(div().w_full().px_1().child(header))
            .content(
                div()
                    .px_3()
                    .pt_1()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(self.body),
            )
    }
}

/// A row: what it sets, then the control.
pub(crate) fn row(label: &'static str, control: impl IntoElement, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .min_h(px(28.))
        .child(
            div()
                .w(LABEL)
                .flex_none()
                .text_sm()
                .text_color(muted)
                .child(label),
        )
        // A control as wide as it is, or as the row where it asks to be.
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .child(control),
        )
}

/// A number field: its value with its unit, typed over or stepped along
/// with the up and down keys. What it cannot be it does not take, and
/// says what it can be under it.
#[derive(IntoElement)]
pub(crate) struct NumberField {
    id: SharedString,
    label: &'static str,
    value: f32,
    least: f32,
    most: f32,
    step: f32,
    places: usize,
    unit: &'static str,
    width: Pixels,
    disabled: bool,
    on_change: Option<OnNumber>,
}

impl NumberField {
    pub(crate) fn new(id: impl Into<SharedString>, label: &'static str, value: f32) -> Self {
        NumberField {
            id: id.into(),
            label,
            value,
            least: 0.0,
            most: 100.0,
            step: 1.0,
            places: 0,
            unit: "",
            width: NUMBER,
            disabled: false,
            on_change: None,
        }
    }

    pub(crate) fn range(mut self, least: f32, most: f32) -> Self {
        (self.least, self.most) = (least, most);
        self
    }

    /// How many decimals it shows, where more than its step's.
    pub(crate) fn places(mut self, places: usize) -> Self {
        self.places = places;
        self
    }

    /// How wide it is, where it stands alone in its row.
    pub(crate) fn width(mut self, width: Pixels) -> Self {
        self.width = width;
        self
    }

    /// How far the up and down keys move it, and so how many decimals it
    /// shows.
    pub(crate) fn step(mut self, step: f32) -> Self {
        self.step = step;
        self.places = if step >= 1.0 {
            0
        } else if step >= 0.1 {
            1
        } else {
            2
        };
        self
    }

    pub(crate) fn unit(mut self, unit: &'static str) -> Self {
        self.unit = unit;
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn on_change(mut self, on_change: OnNumber) -> Self {
        self.on_change = Some(on_change);
        self
    }

    /// The values the up and down keys go through: the value there is,
    /// and up to sixty steps each way, as far as the range goes.
    fn steps(&self) -> Vec<f32> {
        let step = self.step.max(f32::EPSILON);
        let here = self.value.clamp(self.least, self.most);
        let grid = |value: f32| (value / step).round() * step;
        let mut steps = vec![self.least];
        for at in -60..=60 {
            let value = if at == 0 {
                here
            } else {
                grid(here) + at as f32 * step
            };
            if value > self.least + step / 100.0 && value < self.most - step / 100.0 {
                steps.push(value);
            }
        }
        steps.push(self.most);
        steps.sort_by(f32::total_cmp);
        steps.dedup_by(|a, b| (*a - *b).abs() < step / 100.0);
        steps
    }
}

impl RenderOnce for NumberField {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let text = with_unit(self.value, self.places, self.unit);
        if self.disabled {
            let muted = cx.theme().muted_foreground;
            return div()
                .id(self.id.clone())
                .w(self.width)
                .flex_none()
                .text_sm()
                .text_color(muted)
                .child(text)
                .into_any_element();
        }
        let suggestions: Rc<[SharedString]> = self
            .steps()
            .into_iter()
            .map(|value| SharedString::from(with_unit(value, self.places, self.unit)))
            .collect();
        let (least, most, unit, places) = (self.least, self.most, self.unit, self.places);
        let on_change = self.on_change.clone();
        ComboBox::new(self.id.clone(), text)
            .suggestions(suggestions)
            .numeric(true)
            .size(SelectSize::Small)
            .accessibility_label(self.label)
            .on_commit(move |typed, window, cx| {
                let wrong = || {
                    SharedString::from(format!(
                        "请填 {} 到 {} 之间的数",
                        with_unit(least, places, unit),
                        with_unit(most, places, unit)
                    ))
                };
                let value = parse_number(typed, unit).ok_or_else(wrong)?;
                if value < least - f32::EPSILON || value > most + f32::EPSILON {
                    return Err(wrong());
                }
                if let Some(on_change) = &on_change {
                    on_change(value.clamp(least, most), None, window, cx);
                }
                Ok(())
            })
            .w(self.width)
            .flex_none()
            .into_any_element()
    }
}

/// A slider with its number beside it, typed over as a field.
#[derive(IntoElement)]
pub(crate) struct SliderRow {
    id: SharedString,
    setting: &'static str,
    label: &'static str,
    value: f32,
    least: f32,
    most: f32,
    step: f32,
    unit: &'static str,
    disabled: bool,
    on_change: Option<OnNumber>,
}

impl SliderRow {
    /// A slider for `setting`, which names its moves as one step to undo.
    pub(crate) fn new(
        id: impl Into<SharedString>,
        setting: &'static str,
        label: &'static str,
        value: f32,
    ) -> Self {
        SliderRow {
            id: id.into(),
            setting,
            label,
            value,
            least: 0.0,
            most: 100.0,
            step: 1.0,
            unit: "%",
            disabled: false,
            on_change: None,
        }
    }

    pub(crate) fn range(mut self, least: f32, most: f32) -> Self {
        (self.least, self.most) = (least, most);
        self
    }

    pub(crate) fn step(mut self, step: f32) -> Self {
        self.step = step;
        self
    }

    pub(crate) fn unit(mut self, unit: &'static str) -> Self {
        self.unit = unit;
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn on_change(mut self, on_change: OnNumber) -> Self {
        self.on_change = Some(on_change);
        self
    }
}

impl RenderOnce for SliderRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (setting, on_change) = (self.setting, self.on_change.clone());
        let slider = Slider::new(
            part(&self.id, "slider"),
            self.value.clamp(self.least, self.most),
        )
        .range(self.least, self.most)
        .step(self.step)
        .disabled(self.disabled)
        .accessibility_label(self.label)
        .w_full()
        .on_change({
            let on_change = on_change.clone();
            move |value, window, cx| {
                if let Some(on_change) = &on_change {
                    let setting = Setting::now(setting, cx);
                    on_change(*value, Some(setting), window, cx);
                }
            }
        });
        let mut field = NumberField::new(part(&self.id, "field"), self.label, self.value)
            .range(self.least, self.most)
            .step(self.step)
            .unit(self.unit)
            .disabled(self.disabled);
        if let Some(on_change) = on_change {
            field = field.on_change(on_change);
        }
        row(
            self.label,
            div()
                .flex_1()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        // Taking hold of the slider starts a new step to undo.
                        .capture_any_mouse_down(|_, _, cx| Setting::grabbed(cx))
                        .child(slider),
                )
                .child(field),
            cx,
        )
    }
}

/// A button with the colour there is, opening a colour menu.
#[derive(IntoElement)]
pub(crate) struct ColourButton {
    id: SharedString,
    label: &'static str,
    now: Option<Color>,
    theme: LooksTheme,
    none: Option<&'static str>,
    disabled: bool,
    on_pick: Option<OnColour>,
}

impl ColourButton {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        label: &'static str,
        now: Option<Color>,
        theme: LooksTheme,
    ) -> Self {
        ColourButton {
            id: id.into(),
            label,
            now,
            theme,
            none: None,
            disabled: false,
            on_pick: None,
        }
    }

    /// A first choice of no colour, named so.
    #[allow(dead_code)] // The charts' pane takes it.
    pub(crate) fn none(mut self, none: &'static str) -> Self {
        self.none = Some(none);
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Hears the colour picked: the theme's where it is one of them, or
    /// `None` for no colour.
    pub(crate) fn on_pick(
        mut self,
        on_pick: impl Fn(Option<Color>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_pick = Some(Rc::new(on_pick));
        self
    }
}

impl RenderOnce for ColourButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = window.use_keyed_state(part(&self.id, "open"), cx, |_, _| false);
        let shown = *open.read(cx);
        let look = cx.theme();
        let edge = look.border;
        let swatch = match self.now {
            Some(color) => crate::colours::swatch(color.resolved(&self.theme.palette), edge),
            None => div()
                .size(neo_look::SWATCH)
                .flex_none()
                .rounded(px(2.))
                .border_1()
                .border_color(edge),
        };
        let menu = colour_menu(
            part(&self.id, "menu"),
            self.label,
            &self.theme,
            self.now,
            cx,
        );
        let menu = match self.none {
            Some(none) => menu.none(none),
            None => menu,
        };
        let (theme, on_pick) = (self.theme, self.on_pick.clone());
        let menu = menu.on_pick({
            let open = open.clone();
            move |colour, _, window, cx| {
                open.update(cx, |open, cx| {
                    *open = false;
                    cx.notify();
                });
                if let Some(colour) = colour {
                    remember_colour(colour, cx);
                }
                if let Some(on_pick) = &on_pick {
                    on_pick(colour.map(|colour| theme.picked(colour)), window, cx);
                }
            }
        });
        Popover::new(part(&self.id, "popover"))
            .open(shown)
            // The pane is at the window's right: the menu opens leftwards.
            .anchor(Anchor::TopRight)
            .on_open_change(move |now: &bool, _, cx| {
                open.update(cx, |open, cx| {
                    *open = *now;
                    cx.notify();
                })
            })
            .trigger(
                Button::new(self.id.clone())
                    .outline()
                    .compact()
                    .disabled(self.disabled)
                    .tooltip(self.label)
                    .accessibility_label(self.label)
                    .selected(shown)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(swatch)
                            .child(gpui_kit::component::Icon::new(IconName::ChevronDown).size_3()),
                    ),
            )
            .p_2()
            .child(menu)
    }
}

#[cfg(test)]
mod tests {
    use super::{NumberField, parse_number, short, with_unit};

    #[test]
    fn the_keys_step_from_the_value_there_is() {
        let field = NumberField::new("width", "宽度", 0.75)
            .range(0.0, 1584.0)
            .step(0.25)
            .unit("磅");
        let steps = field.steps();
        let at = steps.iter().position(|value| *value == 0.75).unwrap();
        assert_eq!(steps[at + 1], 1.0);
        assert_eq!(steps[at - 1], 0.5);
        assert_eq!(steps[0], 0.0);
        assert_eq!(*steps.last().unwrap(), 1584.0);
        // A value off the steps is kept as it is.
        let steps = NumberField::new("angle", "角度", 12.4)
            .range(0.0, 359.9)
            .steps();
        assert!(steps.contains(&12.4) && steps.contains(&13.0));
    }

    #[test]
    fn numbers_are_written_short_with_their_units() {
        assert_eq!(short(0.75, 2), "0.75");
        assert_eq!(short(12.0, 2), "12");
        assert_eq!(short(-0.0001, 2), "0");
        assert_eq!(with_unit(0.75, 2, "磅"), "0.75 磅");
        assert_eq!(with_unit(45.0, 0, "°"), "45°");
        assert_eq!(with_unit(30.0, 0, "%"), "30%");
    }

    #[test]
    fn a_number_is_read_with_or_without_its_unit() {
        assert_eq!(parse_number("3", "磅"), Some(3.0));
        assert_eq!(parse_number(" 2.5 磅 ", "磅"), Some(2.5));
        assert_eq!(parse_number("2.5pt", "磅"), Some(2.5));
        assert_eq!(parse_number("45°", "°"), Some(45.0));
        assert_eq!(parse_number("30%", "%"), Some(30.0));
        assert_eq!(parse_number("三", "磅"), None);
        assert_eq!(parse_number("inf", "磅"), None);
    }
}
