//! The 段落 dialog: alignment, indents, spacing and line spacing, and how a
//! paragraph keeps to its page, as Word's dialog of that name has them.
//!
//! Indents are counted in characters of the paragraph's style, spacing in
//! points, as Chinese Word counts them. Only what is changed in the dialog
//! is applied, so paragraphs selected together keep what differs between
//! them.

use super::{EditParagraph, Workspace};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Alignment, LineSpacing, ParagraphProps};
use kernova_editor::Editor;
use neo_ui::{
    Button, Checkbox, Dialog, DialogFooter, Input, Segmented, Select, SelectOption, SelectSize,
    field, fields,
};
use std::rc::Rc;

/// The alignments in the order the form lists them.
const ALIGNMENTS: [Alignment; 4] = [
    Alignment::Left,
    Alignment::Center,
    Alignment::Right,
    Alignment::Justify,
];

/// How the first line is set off from the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Special {
    None,
    FirstLine,
    Hanging,
}

const SPECIALS: [Special; 3] = [Special::None, Special::FirstLine, Special::Hanging];

/// The kinds of line spacing, as Word's list names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spacing {
    Single,
    OneAndHalf,
    Double,
    AtLeast,
    Exactly,
    Multiple,
}

impl Spacing {
    const ALL: [Spacing; 6] = [
        Spacing::Single,
        Spacing::OneAndHalf,
        Spacing::Double,
        Spacing::AtLeast,
        Spacing::Exactly,
        Spacing::Multiple,
    ];

    fn title(self) -> &'static str {
        match self {
            Spacing::Single => "单倍行距",
            Spacing::OneAndHalf => "1.5 倍行距",
            Spacing::Double => "2 倍行距",
            Spacing::AtLeast => "最小值",
            Spacing::Exactly => "固定值",
            Spacing::Multiple => "多倍行距",
        }
    }

    /// The kind of `spacing`, and the value the form shows for it.
    fn of(spacing: LineSpacing) -> (Spacing, f32) {
        match spacing {
            LineSpacing::Multiple(m) if m == 1.0 => (Spacing::Single, m),
            LineSpacing::Multiple(m) if m == 1.5 => (Spacing::OneAndHalf, m),
            LineSpacing::Multiple(m) if m == 2.0 => (Spacing::Double, m),
            LineSpacing::Multiple(m) => (Spacing::Multiple, m),
            LineSpacing::AtLeast(points) => (Spacing::AtLeast, points),
            LineSpacing::Exact(points) => (Spacing::Exactly, points),
        }
    }

    /// The unit of the value typed for it, if it takes one.
    fn unit(self) -> Option<&'static str> {
        match self {
            Spacing::AtLeast | Spacing::Exactly => Some("磅"),
            Spacing::Multiple => Some("倍"),
            _ => None,
        }
    }

    /// What it starts at when it is chosen, as in Word.
    fn first_value(self) -> f32 {
        match self {
            Spacing::AtLeast | Spacing::Exactly => 12.0,
            Spacing::Multiple => 3.0,
            Spacing::Single => 1.0,
            Spacing::OneAndHalf => 1.5,
            Spacing::Double => 2.0,
        }
    }

    fn spacing(self, value: f32) -> LineSpacing {
        match self {
            Spacing::Single => LineSpacing::Multiple(1.0),
            Spacing::OneAndHalf => LineSpacing::Multiple(1.5),
            Spacing::Double => LineSpacing::Multiple(2.0),
            Spacing::AtLeast => LineSpacing::AtLeast(value),
            Spacing::Exactly => LineSpacing::Exact(value),
            Spacing::Multiple => LineSpacing::Multiple(value),
        }
    }
}

/// A number as the form shows it: at most two decimals, no trailing zeros.
pub(super) fn number_text(value: f32) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// A number field: its input and the value it was opened with. A field
/// left as it was keeps that exact value, not the rounded one shown.
struct Number {
    input: Entity<InputState>,
    shown: String,
    exact: f32,
}

impl Number {
    fn new(exact: f32, window: &mut Window, cx: &mut App) -> Self {
        let shown = number_text(exact);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(shown.clone()));
        Number {
            input,
            shown,
            exact,
        }
    }

    fn changed(&self, cx: &App) -> bool {
        self.input.read(cx).value().trim() != self.shown
    }

    /// The value typed, or the exact one if it was left as it was; an error
    /// naming `what` if it is not a number in `range`.
    fn value(
        &self,
        what: &str,
        range: std::ops::RangeInclusive<f32>,
        unit: &str,
        cx: &App,
    ) -> Result<f32, SharedString> {
        if !self.changed(cx) {
            return Ok(self.exact);
        }
        self.input
            .read(cx)
            .value()
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|value| range.contains(value))
            .ok_or_else(|| {
                format!(
                    "{what}应是 {} 到 {} 之间的数字，单位为{unit}。",
                    number_text(*range.start()),
                    number_text(*range.end())
                )
                .into()
            })
    }

    fn set(&self, value: f32, window: &mut Window, cx: &mut App) {
        let text = number_text(value);
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }
}

/// What the dialog changes, field by field: `None` leaves it as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Change {
    alignment: Option<Alignment>,
    /// The left indent and the first line's, together: they are entered
    /// together.
    indents: Option<(f32, f32)>,
    indent_right: Option<f32>,
    space_before: Option<f32>,
    space_after: Option<f32>,
    line_spacing: Option<LineSpacing>,
    page_break_before: Option<bool>,
    keep_with_next: Option<bool>,
    keep_lines: Option<bool>,
    widow_control: Option<bool>,
}

impl Change {
    fn is_empty(&self) -> bool {
        *self == Change::default()
    }

    pub(super) fn apply(&self, props: &mut ParagraphProps) {
        if let Some(alignment) = self.alignment {
            props.alignment = Some(alignment);
        }
        if let Some((left, first_line)) = self.indents {
            props.indent_left = Some(left);
            props.first_line_indent = Some(first_line);
        }
        if let Some(right) = self.indent_right {
            props.indent_right = Some(right);
        }
        if let Some(before) = self.space_before {
            props.space_before = Some(before);
        }
        if let Some(after) = self.space_after {
            props.space_after = Some(after);
        }
        if let Some(spacing) = self.line_spacing {
            props.line_spacing = Some(spacing);
        }
        if let Some(page_break) = self.page_break_before {
            props.page_break_before = Some(page_break);
        }
        if let Some(keep) = self.keep_with_next {
            props.keep_with_next = Some(keep);
        }
        if let Some(keep) = self.keep_lines {
            props.keep_lines = Some(keep);
        }
        if let Some(control) = self.widow_control {
            props.widow_control = Some(control);
        }
    }
}

/// The dialog's state while it is open, and the 段落 page of a style's
/// dialog.
pub(super) struct ParagraphForm {
    /// One character, in points. The indent fields are in characters.
    character_width: f32,
    alignment: (Alignment, Alignment),
    /// Where the first line starts, in characters: Word's 左侧.
    left: Number,
    right: Number,
    special: (Special, Special),
    /// How far the first line is set in or out, in characters.
    special_by: Number,
    before: Number,
    after: Number,
    spacing: (Spacing, Spacing),
    spacing_by: Number,
    spacing_kinds: Rc<[SelectOption<Spacing>]>,
    page_break_before: (bool, bool),
    keep_with_next: (bool, bool),
    keep_lines: (bool, bool),
    widow_control: (bool, bool),
    error: Option<SharedString>,
    /// Whether the names are beside the fields, which takes less room.
    is_compact: bool,
}

impl ParagraphForm {
    pub(super) fn compact(mut self) -> Self {
        self.is_compact = true;
        self
    }

    pub(super) fn new(
        props: &ParagraphProps,
        character_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let chars = |points: f32| points / character_width;
        let left = props.indent_left.unwrap_or(0.0);
        let first_line = props.first_line_indent.unwrap_or(0.0);
        let (special, by) = if first_line > 0.0 {
            (Special::FirstLine, first_line)
        } else if first_line < 0.0 {
            (Special::Hanging, -first_line)
        } else {
            (Special::None, 0.0)
        };
        // A hanging first line starts left of the others, where Word's
        // 左侧 is.
        let start = if special == Special::Hanging {
            left - by
        } else {
            left
        };
        let (spacing, spacing_by) =
            Spacing::of(props.line_spacing.unwrap_or(LineSpacing::Multiple(1.0)));
        let spacing_kinds = Spacing::ALL
            .iter()
            .map(|kind| SelectOption::new(*kind, kind.title()))
            .collect();
        let alignment = props.alignment.unwrap_or_default();
        let page_break_before = props.page_break_before.unwrap_or(false);
        let keep_with_next = props.keep_with_next.unwrap_or(false);
        let keep_lines = props.keep_lines.unwrap_or(false);
        let widow_control = props.widow_control.unwrap_or(false);
        ParagraphForm {
            character_width,
            alignment: (alignment, alignment),
            left: Number::new(chars(start), window, cx),
            right: Number::new(chars(props.indent_right.unwrap_or(0.0)), window, cx),
            special: (special, special),
            special_by: Number::new(chars(by), window, cx),
            before: Number::new(props.space_before.unwrap_or(0.0), window, cx),
            after: Number::new(props.space_after.unwrap_or(0.0), window, cx),
            spacing: (spacing, spacing),
            spacing_by: Number::new(spacing_by, window, cx),
            spacing_kinds,
            page_break_before: (page_break_before, page_break_before),
            keep_with_next: (keep_with_next, keep_with_next),
            keep_lines: (keep_lines, keep_lines),
            widow_control: (widow_control, widow_control),
            error: None,
            is_compact: false,
        }
    }

    fn choose_spacing(&mut self, kind: Spacing, window: &mut Window, cx: &mut Context<Self>) {
        if kind == self.spacing.1 {
            return;
        }
        // Back to what it was opened with: its value too. Otherwise Word's
        // starting value, unless the unit stays the same.
        let value = if kind == self.spacing.0 {
            self.spacing_by.exact
        } else if kind.unit().is_some() && kind.unit() == self.spacing.1.unit() {
            self.spacing_by
                .input
                .read(cx)
                .value()
                .trim()
                .parse()
                .unwrap_or(kind.first_value())
        } else {
            kind.first_value()
        };
        self.spacing.1 = kind;
        self.spacing_by.set(value, window, cx);
        self.error = None;
        cx.notify();
    }

    fn set_special(&mut self, special: Special, window: &mut Window, cx: &mut Context<Self>) {
        if special == self.special.1 {
            return;
        }
        if special != Special::None && self.special.1 == Special::None {
            // Two characters, the usual first-line indent of Chinese text.
            let by = if special == self.special.0 {
                self.special_by.exact
            } else {
                2.0
            };
            self.special_by.set(by, window, cx);
        }
        self.special.1 = special;
        self.error = None;
        cx.notify();
    }

    /// What the form changes, or `None` after showing why it cannot be used.
    pub(super) fn validated(&mut self, cx: &mut Context<Self>) -> Option<Change> {
        let result = self.change(cx);
        self.error = result.as_ref().err().cloned();
        cx.notify();
        result.ok()
    }

    pub(super) fn change(&self, cx: &App) -> Result<Change, SharedString> {
        let width = self.character_width;
        let mut change = Change::default();
        if self.alignment.1 != self.alignment.0 {
            change.alignment = Some(self.alignment.1);
        }
        let special = self.special.1;
        let special_changed =
            special != self.special.0 || (special != Special::None && self.special_by.changed(cx));
        if self.left.changed(cx) || special_changed {
            let start = self.left.value("左侧缩进", -100.0..=100.0, "字符", cx)? * width;
            let by = match special {
                Special::None => 0.0,
                _ if self.special_by.changed(cx) => {
                    self.special_by.value("特殊缩进", 0.0..=100.0, "字符", cx)? * width
                }
                _ => self.special_by.exact * width,
            };
            change.indents = Some(match special {
                Special::None => (start, 0.0),
                Special::FirstLine => (start, by),
                Special::Hanging => (start + by, -by),
            });
        }
        if self.right.changed(cx) {
            change.indent_right =
                Some(self.right.value("右侧缩进", -100.0..=100.0, "字符", cx)? * width);
        }
        if self.before.changed(cx) {
            change.space_before = Some(self.before.value("段前间距", 0.0..=1584.0, "磅", cx)?);
        }
        if self.after.changed(cx) {
            change.space_after = Some(self.after.value("段后间距", 0.0..=1584.0, "磅", cx)?);
        }
        let kind = self.spacing.1;
        if kind != self.spacing.0 || (kind.unit().is_some() && self.spacing_by.changed(cx)) {
            let value = match kind {
                Spacing::AtLeast | Spacing::Exactly => {
                    self.spacing_by.value("行距", 1.0..=1584.0, "磅", cx)?
                }
                Spacing::Multiple => self.spacing_by.value("行距", 0.25..=10.0, "倍", cx)?,
                _ => kind.first_value(),
            };
            change.line_spacing = Some(kind.spacing(value));
        }
        if self.page_break_before.1 != self.page_break_before.0 {
            change.page_break_before = Some(self.page_break_before.1);
        }
        if self.keep_with_next.1 != self.keep_with_next.0 {
            change.keep_with_next = Some(self.keep_with_next.1);
        }
        if self.keep_lines.1 != self.keep_lines.0 {
            change.keep_lines = Some(self.keep_lines.1);
        }
        if self.widow_control.1 != self.widow_control.0 {
            change.widow_control = Some(self.widow_control.1);
        }
        Ok(change)
    }

    /// A box to tick for one of the rules on where pages break.
    fn paging(
        &mut self,
        id: &'static str,
        label: &'static str,
        cx: &Context<Self>,
        rule: fn(&mut Self) -> &mut bool,
    ) -> Checkbox {
        Checkbox::new(id)
            .label(label)
            .checked(*rule(self))
            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                *rule(this) = *checked;
                cx.notify();
            }))
    }
}

/// A number field with its name before it and its unit after it.
fn number(label: &'static str, field: &Number, unit: &'static str) -> impl IntoElement {
    h_flex()
        .gap_2()
        .child(div().flex_none().w(px(36.)).child(label))
        .child(
            div()
                .w(px(120.))
                .child(Input::new(&field.input).small().suffix(unit)),
        )
}

impl Render for ParagraphForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let special = self.special.1;
        let spacing_unit = self.spacing.1.unit();
        let rows: Vec<(&'static str, AnyElement)> = vec![
            (
                "对齐方式",
                Segmented::new("paragraph-alignment")
                    .joined()
                    .small()
                    .child("左对齐")
                    .child("居中")
                    .child("右对齐")
                    .child("两端对齐")
                    .selected_index(
                        ALIGNMENTS
                            .iter()
                            .position(|a| *a == self.alignment.1)
                            .unwrap_or(0),
                    )
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        this.alignment.1 = ALIGNMENTS[*ix];
                        cx.notify();
                    }))
                    .into_any_element(),
            ),
            (
                "缩进",
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_6()
                            .child(number("左侧", &self.left, "字符"))
                            .child(number("右侧", &self.right, "字符")),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                Segmented::new("paragraph-special")
                                    .joined()
                                    .small()
                                    .child("无")
                                    .child("首行缩进")
                                    .child("悬挂缩进")
                                    .selected_index(
                                        SPECIALS.iter().position(|s| *s == special).unwrap_or(0),
                                    )
                                    .on_click(cx.listener(|this, ix: &usize, window, cx| {
                                        this.set_special(SPECIALS[*ix], window, cx)
                                    })),
                            )
                            .when(special != Special::None, |row| {
                                row.child(div().w(px(120.)).child(
                                    Input::new(&self.special_by.input).small().suffix("字符"),
                                ))
                            }),
                    )
                    .into_any_element(),
            ),
            (
                "间距",
                h_flex()
                    .gap_6()
                    .child(number("段前", &self.before, "磅"))
                    .child(number("段后", &self.after, "磅"))
                    .into_any_element(),
            ),
            (
                "行距",
                h_flex()
                    .gap_3()
                    .child(
                        div().w(px(156.)).child(
                            Select::new("line-spacing-kind", self.spacing_kinds.clone())
                                .size(SelectSize::Small)
                                .selected(Some(self.spacing.1))
                                .accessibility_label("行距")
                                .on_change(cx.listener(|this, kind: &Spacing, window, cx| {
                                    this.choose_spacing(*kind, window, cx)
                                })),
                        ),
                    )
                    .when_some(spacing_unit, |row, unit| {
                        row.child(
                            div()
                                .w(px(120.))
                                .child(Input::new(&self.spacing_by.input).small().suffix(unit)),
                        )
                    })
                    .into_any_element(),
            ),
            (
                "分页",
                // Side by side as in Word: what keeps lines together,
                // and what keeps paragraphs together or apart.
                h_flex()
                    .gap_6()
                    .child(
                        v_flex()
                            .gap_2()
                            .child(self.paging("widow-control", "孤行控制", cx, |form| {
                                &mut form.widow_control.1
                            }))
                            .child(self.paging("keep-lines", "段中不分页", cx, |form| {
                                &mut form.keep_lines.1
                            })),
                    )
                    .child(
                        v_flex()
                            .gap_2()
                            .child(self.paging("keep-with-next", "与下段同页", cx, |form| {
                                &mut form.keep_with_next.1
                            }))
                            .child(self.paging("page-break-before", "段前分页", cx, |form| {
                                &mut form.page_break_before.1
                            })),
                    )
                    .into_any_element(),
            ),
        ];
        let is_compact = self.is_compact;
        let error = self.error.clone();
        let error = error.map(|error| div().text_sm().text_color(cx.theme().danger).child(error));
        if is_compact {
            let rows = rows.into_iter().map(|(label, control)| {
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_none()
                            .w(rems(4.))
                            .h(rems(2.))
                            .text_sm()
                            .child(label),
                    )
                    .child(div().flex_1().min_w_0().child(control))
            });
            return v_flex().gap_3().children(rows).children(error);
        }
        let rows = rows.into_iter();
        fields()
            .children(rows.map(|(label, control)| field().label(label).child(control)))
            .children(error.map(|error| field().child(error)))
    }
}

/// Applies the form to the selected paragraphs if it is valid. Returns
/// whether the dialog may close.
fn apply(
    form: &Entity<ParagraphForm>,
    editor: &WeakEntity<Editor>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(change) = form.update(cx, |form, cx| form.validated(cx)) else {
        return false;
    };
    if !change.is_empty() {
        let _ = editor.update(cx, |editor, cx| {
            editor.change_paragraphs(|props| change.apply(props), window, cx)
        });
    }
    true
}

impl Workspace {
    pub(super) fn edit_paragraph(
        &mut self,
        _: &EditParagraph,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.read(cx);
        let props = editor.paragraph_format();
        let character_width = editor.character_width();
        let form = cx.new(|cx| ParagraphForm::new(&props, character_width, window, cx));
        let editor = self.editor.downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let ok = {
                let form = form.clone();
                let editor = editor.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    if apply(&form, &editor, window, cx) {
                        window.close_dialog(cx);
                    }
                }
            };
            dialog
                .title("段落")
                .w(px(560.))
                .child(form.clone())
                .on_ok({
                    let form = form.clone();
                    let editor = editor.clone();
                    move |_, window, cx| apply(&form, &editor, window, cx)
                })
                .footer(
                    DialogFooter::new().cancel("cancel-paragraph").child(
                        Button::new("apply-paragraph")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }
}

#[cfg(test)]
mod tests {
    // The standard `test` attribute: the glob import brings GPUI's in too.
    use super::*;

    #[::core::prelude::v1::test]
    fn numbers_show_without_trailing_zeros() {
        assert_eq!(number_text(2.0), "2");
        assert_eq!(number_text(1.15), "1.15");
        assert_eq!(number_text(0.333), "0.33");
        assert_eq!(number_text(-0.001), "0");
    }

    #[::core::prelude::v1::test]
    fn line_spacing_kinds_round_trip() {
        for spacing in [
            LineSpacing::Multiple(1.0),
            LineSpacing::Multiple(1.5),
            LineSpacing::Multiple(2.0),
            LineSpacing::Multiple(1.15),
            LineSpacing::AtLeast(16.0),
            LineSpacing::Exact(20.0),
        ] {
            let (kind, value) = Spacing::of(spacing);
            assert_eq!(kind.spacing(value), spacing);
        }
        assert_eq!(
            Spacing::of(LineSpacing::Multiple(1.15)).0,
            Spacing::Multiple
        );
    }

    #[::core::prelude::v1::test]
    fn a_hanging_indent_keeps_the_first_line_where_it_was() {
        // 左侧 0 and 悬挂 2 characters of 10.5 points: the other lines start
        // 21 points in, the first line 21 points before them.
        let change = Change {
            indents: Some((0.0 + 21.0, -21.0)),
            ..Change::default()
        };
        let mut props = ParagraphProps::default();
        change.apply(&mut props);
        assert_eq!(props.indent_left, Some(21.0));
        assert_eq!(props.first_line_indent, Some(-21.0));
        assert!(Change::default().is_empty());
    }
}
