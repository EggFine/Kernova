//! 查找 (Ctrl+F) and 替换 (Ctrl+H) through all the slides, as PowerPoint
//! does: the text of every shape and table cell, slide by slide, and then
//! each slide's notes, with 区分大小写 and 全字匹配. The bar sits over the
//! slide; Enter goes to the next match (Shift+Enter the one before), which
//! shows with its words selected, and 替换 and 全部替换 change them, all of
//! 全部替换 in one step to undo.

use super::PresentationWindow;
use super::text_ops;
use super::view::ViewMode;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_slides::{Presentation, ShapeId, ShapeKind, SlideId, TextParagraph};
use neo_ui::{Button, Input, Toast};
use std::ops::Range;

actions!(kernova_presentation, [FindText, ReplaceText, CloseFind]);

/// The key context of the find bar, for closing it with Escape.
const CONTEXT: &str = "SlidesFind";

/// Whether the bar shows the replace field too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FindMode {
    Find,
    Replace,
}

/// What a search looks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Query {
    pub(super) text: String,
    pub(super) case_sensitive: bool,
    pub(super) whole_word: bool,
}

/// Where a match is: a shape's text, a table's cell, or the notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Shape(ShapeId),
    Cell(ShapeId, usize, usize),
    Notes,
}

/// A match: on which slide, where, in which paragraph (for the notes, the
/// whole notes), and its bytes there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Found {
    pub(super) slide: SlideId,
    pub(super) place: Place,
    pub(super) paragraph: usize,
    pub(super) range: Range<usize>,
    /// Its place in the order the search goes: the slide's, the shape's
    /// on it (the notes after them all), the cell's, the paragraph's.
    order: (usize, usize, usize, usize, usize, usize),
}

/// The find bar's fields, kept while it is closed.
pub(super) struct FindBar {
    pub(super) query: Entity<InputState>,
    pub(super) replacement: Entity<InputState>,
    pub(super) case_sensitive: bool,
    pub(super) whole_word: bool,
    /// `None` while the bar is closed.
    pub(super) mode: Option<FindMode>,
    /// The match shown last.
    pub(super) last: Option<Found>,
}

impl FindBar {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        FindBar {
            query: cx.new(|cx| InputState::new(window, cx).placeholder("查找内容")),
            replacement: cx.new(|cx| InputState::new(window, cx).placeholder("替换为")),
            case_sensitive: false,
            whole_word: false,
            mode: None,
            last: None,
        }
    }
}

/// Whether `c` makes part of a word, for 全字匹配: Latin letters, digits
/// and the underscore. Chinese has no spaces between words, so it is never
/// held to word edges, as in PowerPoint.
fn wordish(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Where `query` is in `text`, by bytes, without overlapping.
pub(super) fn matches_in(text: &str, query: &Query) -> Vec<Range<usize>> {
    let wanted: Vec<char> = query.text.chars().collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let same = |a: char, b: char| {
        if query.case_sensitive {
            a == b
        } else {
            a == b || a.to_lowercase().eq(b.to_lowercase())
        }
    };
    let mut found = Vec::new();
    let mut at = 0;
    while at + wanted.len() <= chars.len() {
        let hit = wanted
            .iter()
            .enumerate()
            .all(|(k, want)| same(chars[at + k].1, *want));
        let whole = !query.whole_word || {
            let before = at.checked_sub(1).map(|k| chars[k].1);
            let after = chars.get(at + wanted.len()).map(|(_, c)| *c);
            !before.is_some_and(wordish) && !after.is_some_and(wordish)
        };
        if hit && whole {
            let start = chars[at].0;
            let end = chars
                .get(at + wanted.len())
                .map_or(text.len(), |(byte, _)| *byte);
            found.push(start..end);
            at += wanted.len();
        } else {
            at += 1;
        }
    }
    found
}

/// Every match in the presentation, in the order the search goes.
pub(super) fn find_all(presentation: &Presentation, query: &Query) -> Vec<Found> {
    let mut all = Vec::new();
    for (slide_at, slide) in presentation.slides().iter().enumerate() {
        let paragraphs = |place: Place,
                          order: (usize, usize, usize),
                          paragraphs: &[TextParagraph],
                          all: &mut Vec<Found>| {
            for (at, paragraph) in paragraphs.iter().enumerate() {
                for range in matches_in(&paragraph.text(), query) {
                    all.push(Found {
                        slide: slide.id,
                        place,
                        paragraph: at,
                        order: (slide_at, order.0, order.1, order.2, at, range.start),
                        range,
                    });
                }
            }
        };
        for (shape_at, shape) in slide.shapes.iter().enumerate() {
            match &shape.kind {
                ShapeKind::Table(table) => {
                    // A covered cell's text does not show, so it is not
                    // looked in.
                    for (row, column) in table.shown_cells() {
                        let cell = &table.rows[row].cells[column];
                        paragraphs(
                            Place::Cell(shape.id, row, column),
                            (shape_at, row, column),
                            &cell.text.paragraphs,
                            &mut all,
                        );
                    }
                }
                _ => {
                    if let Some(text) = shape.text() {
                        paragraphs(
                            Place::Shape(shape.id),
                            (shape_at, 0, 0),
                            &text.paragraphs,
                            &mut all,
                        );
                    }
                }
            }
        }
        for range in matches_in(&slide.notes, query) {
            all.push(Found {
                slide: slide.id,
                place: Place::Notes,
                paragraph: 0,
                order: (slide_at, usize::MAX, 0, 0, 0, range.start),
                range,
            });
        }
    }
    all
}

/// `with` in place of `range` of the paragraph `at`, in the formatting of
/// the first character replaced.
fn replace_in(paragraphs: &mut Vec<TextParagraph>, at: usize, range: &Range<usize>, with: &str) {
    let Some(text) = paragraphs.get(at).map(TextParagraph::text) else {
        return;
    };
    let first = text[range.start..].chars().next().map_or(0, char::len_utf8);
    let format = text_ops::format_at(paragraphs, (at, range.start + first));
    let start = text_ops::delete(paragraphs, (at, range.start), (at, range.end));
    if !with.is_empty() {
        text_ops::insert(paragraphs, start, with, &format);
    }
}

impl PresentationWindow {
    pub(super) fn find_text(&mut self, _: &FindText, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(FindMode::Find, window, cx);
    }

    pub(super) fn replace_text(
        &mut self,
        _: &ReplaceText,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_find(FindMode::Replace, window, cx);
    }

    /// Opens the bar with the words selected in the text being edited, if
    /// any, and selects the query so that typing replaces it.
    pub(super) fn open_find(
        &mut self,
        mode: FindMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.selected_text().filter(|text| !text.contains('\n'));
        self.find.mode = Some(mode);
        let focus_on = if mode == FindMode::Replace && !self.find.query.read(cx).value().is_empty()
        {
            self.find.replacement.clone()
        } else {
            self.find.query.clone()
        };
        self.find.query.update(cx, |query, cx| {
            if let Some(text) = selected {
                query.set_value(text, window, cx);
            }
            query.select_all(window, cx);
        });
        focus_on.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn close_find(&mut self, _: &CloseFind, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.mode.take().is_none() {
            cx.propagate();
            return;
        }
        self.find.last = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn find_query(&self, cx: &App) -> Query {
        Query {
            text: self.find.query.read(cx).value().to_string(),
            case_sensitive: self.find.case_sensitive,
            whole_word: self.find.whole_word,
        }
    }

    /// Where the search goes on from: after the match shown last, or the
    /// caret in the text being edited, or the start of the slide shown.
    fn find_from(&self, all: &[Found]) -> Option<usize> {
        if let Some(last) = &self.find.last
            && let Some(at) = all.iter().position(|found| found == last)
        {
            return Some(at);
        }
        None
    }

    /// Shows the next match, or the one before, going round at the end.
    pub(super) fn step_find(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.find_query(cx);
        if query.text.is_empty() {
            return;
        }
        let all = find_all(&self.presentation, &query);
        if all.is_empty() {
            self.find.last = None;
            self.notify(Toast::info(format!("找不到“{}”。", query.text)), window, cx);
            cx.notify();
            return;
        }
        let next = match self.find_from(&all) {
            Some(at) if forward => (at + 1) % all.len(),
            Some(at) => (at + all.len() - 1) % all.len(),
            None => {
                // From the slide shown, or the caret in its text.
                let here = self.find_position();
                if forward {
                    all.iter()
                        .position(|found| found.order >= here)
                        .unwrap_or(0)
                } else {
                    all.iter()
                        .rposition(|found| found.order < here)
                        .unwrap_or(all.len() - 1)
                }
            }
        };
        let found = all[next].clone();
        self.show_found(found, window, cx);
    }

    /// Where the search starts when it has shown nothing yet: the caret in
    /// the text being edited, or the start of the slide shown.
    fn find_position(&self) -> (usize, usize, usize, usize, usize, usize) {
        let slide = self.current;
        if let Some(edit) = &self.text
            && let Some(at) = self
                .presentation
                .slides()
                .get(slide)
                .and_then(|s| s.shapes.iter().position(|shape| shape.id == edit.shape))
        {
            let (row, column) = edit.cell.unwrap_or_default();
            return (slide, at, row, column, edit.caret.0, edit.caret.1);
        }
        (slide, 0, 0, 0, 0, 0)
    }

    /// Shows a match: its slide in 普通, with its words selected.
    pub(super) fn show_found(&mut self, found: Found, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.presentation.slide_index(found.slide) else {
            return;
        };
        if self.view.mode != ViewMode::Normal {
            self.view.mode = ViewMode::Normal;
        }
        self.stop_editing(cx);
        self.show_slide(index, cx);
        match found.place {
            Place::Shape(shape) => {
                let (from, to) = (
                    (found.paragraph, found.range.start),
                    (found.paragraph, found.range.end),
                );
                self.start_editing(shape, from, to, cx);
            }
            Place::Cell(shape, row, column) => {
                let (from, to) = (
                    (found.paragraph, found.range.start),
                    (found.paragraph, found.range.end),
                );
                self.start_editing_cell(shape, (row, column), from, to, cx);
            }
            Place::Notes => {
                self.select_shapes(Vec::new(), cx);
                self.notes.shown = true;
                self.take_pending_notes(window, cx);
                let range = found.range.clone();
                self.notes
                    .input
                    .update(cx, |input, cx| input.set_selected_range(range, cx));
            }
        }
        self.find.last = Some(found);
        cx.notify();
    }

    /// 替换: the match shown, if it is still there, then the next.
    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.find_query(cx);
        if query.text.is_empty() {
            return;
        }
        let with = self.find.replacement.read(cx).value().to_string();
        let all = find_all(&self.presentation, &query);
        let shown = self.find.last.clone().filter(|last| all.contains(last));
        let Some(found) = shown else {
            self.step_find(true, window, cx);
            return;
        };
        self.stop_editing(cx);
        let done = self.try_edit(window, cx, |tx| {
            replace_found(tx, &found, &with)?;
            Ok(())
        });
        if done.is_none() {
            return;
        }
        // On from the replaced words, so that a replacement holding the
        // query is not found again.
        let after = (
            found.order.0,
            found.order.1,
            found.order.2,
            found.order.3,
            found.order.4,
            found.range.start + with.len(),
        );
        let all = find_all(&self.presentation, &query);
        self.find.last = None;
        match all.iter().position(|each| each.order >= after) {
            Some(at) => self.show_found(all[at].clone(), window, cx),
            None if !all.is_empty() => self.show_found(all[0].clone(), window, cx),
            None => cx.notify(),
        }
    }

    /// 全部替换: every match, in one step to undo.
    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.find_query(cx);
        if query.text.is_empty() {
            return;
        }
        let with = self.find.replacement.read(cx).value().to_string();
        let all = find_all(&self.presentation, &query);
        if all.is_empty() {
            self.notify(Toast::info(format!("找不到“{}”。", query.text)), window, cx);
            return;
        }
        self.stop_editing(cx);
        let count = all.len();
        // From the last back, so that each range still holds.
        let done = self.try_edit(window, cx, |tx| {
            for found in all.iter().rev() {
                replace_found(tx, found, &with)?;
            }
            Ok(())
        });
        if done.is_some() {
            self.find.last = None;
            self.notify(Toast::info(format!("已替换 {count} 处。")), window, cx);
        }
        cx.notify();
    }

    fn on_find_query(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.find.last = None;
                cx.notify();
            }
            InputEvent::PressEnter { shift, .. } => self.step_find(!shift, window, cx),
            _ => {}
        }
    }

    fn on_find_replacement(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let InputEvent::PressEnter { secondary, .. } = event {
            if *secondary {
                self.replace_all(window, cx);
            } else {
                self.replace_one(window, cx);
            }
        }
    }

    /// The bar's fields tell the window when they change and on Enter.
    pub(super) fn watch_find(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 2] {
        [
            cx.subscribe_in(&self.find.query, window, Self::on_find_query),
            cx.subscribe_in(&self.find.replacement, window, Self::on_find_replacement),
        ]
    }

    /// The bar over the slide, while it is open.
    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mode = self.find.mode?;
        let query = self.find_query(cx);
        let all = if query.text.is_empty() {
            Vec::new()
        } else {
            find_all(&self.presentation, &query)
        };
        let count = all.len();
        let shown = if query.text.is_empty() {
            String::new()
        } else if count == 0 {
            "无结果".to_owned()
        } else {
            match self
                .find
                .last
                .as_ref()
                .and_then(|last| all.iter().position(|found| found == last))
            {
                Some(at) => format!("{}/{count}", at + 1),
                None => format!("{count} 处"),
            }
        };
        let muted = cx.theme().muted_foreground;
        let toggle = |id: &'static str, icon: IconName, said: &'static str, on: bool| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .accessibility_label(said)
                .tooltip(said)
                .selected(on)
        };
        Some(
            h_flex()
                .id("find-bar")
                .key_context(CONTEXT)
                .flex_wrap()
                .px_2()
                .py_1()
                .gap_1()
                .border_b_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .child(
                    div().flex_none().w(px(260.)).child(
                        Input::new(&self.find.query)
                            .small()
                            .accessibility_label("查找内容")
                            .suffix(
                                div()
                                    .id("find-count")
                                    .text_xs()
                                    .text_color(muted)
                                    .child(shown)
                                    .test_support(),
                            ),
                    ),
                )
                .child(
                    Button::new("previous-match")
                        .ghost()
                        .small()
                        .icon(IconName::ChevronUp)
                        .accessibility_label("上一个")
                        .tooltip("上一个 (Shift+Enter)")
                        .disabled(count == 0)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.step_find(false, window, cx)),
                        ),
                )
                .child(
                    Button::new("next-match")
                        .ghost()
                        .small()
                        .icon(IconName::ChevronDown)
                        .accessibility_label("查找下一个")
                        .tooltip("查找下一个 (Enter)")
                        .disabled(count == 0)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.step_find(true, window, cx)),
                        ),
                )
                .child(
                    toggle(
                        "find-case",
                        IconName::CaseSensitive,
                        "区分大小写",
                        self.find.case_sensitive,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.find.case_sensitive = !this.find.case_sensitive;
                        this.find.last = None;
                        cx.notify();
                    })),
                )
                .child(
                    toggle(
                        "find-whole-word",
                        IconName::WholeWord,
                        "全字匹配",
                        self.find.whole_word,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.find.whole_word = !this.find.whole_word;
                        this.find.last = None;
                        cx.notify();
                    })),
                )
                .when(mode == FindMode::Find, |row| {
                    row.child(
                        Button::new("show-replace")
                            .ghost()
                            .small()
                            .label("替换")
                            .tooltip("替换 (Ctrl+H)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_find(FindMode::Replace, window, cx)
                            })),
                    )
                })
                .when(mode == FindMode::Replace, |row| {
                    row.child(
                        div().flex_none().w(px(220.)).child(
                            Input::new(&self.find.replacement)
                                .small()
                                .accessibility_label("替换为"),
                        ),
                    )
                    .child(
                        Button::new("replace-one")
                            .small()
                            .icon(IconName::Replace)
                            .label("替换")
                            .tooltip("替换选中的这一处，再找下一处 (Enter)")
                            .disabled(count == 0)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.replace_one(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("replace-all")
                            .small()
                            .icon(IconName::ReplaceAll)
                            .label("全部替换")
                            .tooltip("全部替换 (Ctrl+Enter)")
                            .disabled(count == 0)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.replace_all(window, cx)),
                            ),
                    )
                })
                .child(div().flex_1())
                .child(
                    Button::new("close-find")
                        .ghost()
                        .small()
                        .icon(IconName::X)
                        .accessibility_label("关闭查找")
                        .tooltip("关闭 (Esc)")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_find(&CloseFind, window, cx)
                        })),
                )
                .on_action(cx.listener(Self::close_find))
                .test_support()
                .into_any_element(),
        )
    }

    /// The find actions, on the window.
    pub(super) fn find_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(Self::find_text))
            .on_action(cx.listener(Self::replace_text))
    }
}

/// Puts `with` in place of the match `found`.
fn replace_found(
    tx: &mut kernova_slides::Tx<'_>,
    found: &Found,
    with: &str,
) -> Result<(), kernova_slides::EditError> {
    match found.place {
        Place::Shape(shape) => tx.update_shape(shape, |each| {
            if let Some(text) = each.text_mut() {
                replace_in(&mut text.paragraphs, found.paragraph, &found.range, with);
            }
        }),
        Place::Cell(shape, row, column) => tx.update_shape(shape, |each| {
            if let ShapeKind::Table(table) = &mut each.kind
                && let Some(cell) = table
                    .rows
                    .get_mut(row)
                    .and_then(|cells| cells.cells.get_mut(column))
            {
                replace_in(
                    &mut cell.text.paragraphs,
                    found.paragraph,
                    &found.range,
                    with,
                );
            }
        }),
        Place::Notes => {
            let mut notes = tx
                .presentation()
                .slide(found.slide)
                .map(|slide| slide.notes.clone())
                .unwrap_or_default();
            if notes.get(found.range.clone()).is_some() {
                notes.replace_range(found.range.clone(), with);
            }
            tx.set_notes(found.slide, &notes)
        }
    }
}

pub(super) fn bind_keys(cx: &mut App) {
    let window = Some(super::CONTEXT);
    let (find, replace) = if cfg!(target_os = "macos") {
        ("cmd-f", "cmd-alt-f")
    } else {
        ("ctrl-f", "ctrl-h")
    };
    cx.bind_keys([
        KeyBinding::new(find, FindText, window),
        KeyBinding::new(replace, ReplaceText, window),
        KeyBinding::new("escape", CloseFind, Some(CONTEXT)),
    ]);
}

#[cfg(test)]
mod tests {
    use super::{Query, matches_in};

    fn query(text: &str, case_sensitive: bool, whole_word: bool) -> Query {
        Query {
            text: text.to_owned(),
            case_sensitive,
            whole_word,
        }
    }

    #[test]
    fn matches_follow_case_and_whole_words() {
        let text = "Kernova 和 kernova，Kernovas 不算";
        assert_eq!(matches_in(text, &query("kernova", false, false)).len(), 3);
        assert_eq!(matches_in(text, &query("kernova", true, false)).len(), 1);
        let whole = matches_in(text, &query("kernova", false, true));
        assert_eq!(whole.len(), 2);
        assert_eq!(&text[whole[1].clone()], "kernova");
        // Chinese has no word edges to hold to.
        assert_eq!(
            matches_in("文档部分讲文档", &query("文档", false, true)).len(),
            2
        );
        assert!(matches_in(text, &query("", false, false)).is_empty());
        // Byte ranges stay on character boundaries.
        let range = matches_in("产品组  2026", &query("2026", false, false))[0].clone();
        assert_eq!(&"产品组  2026"[range], "2026");
    }
}
