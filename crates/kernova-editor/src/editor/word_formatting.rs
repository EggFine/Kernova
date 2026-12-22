//! Word's formatting commands beyond the basics, each as the local Chinese
//! Word does it: superscript and subscript, clearing formatting, growing and
//! shrinking the font, changing case, the format painter and pasting text
//! only. The rules came from driving Word itself.

use super::input::props_at;
use super::navigation::word_at;
use super::{EditKind, Editor, EditorEvent, Selection};
use crate::actions::*;
use crate::layout::DEFAULT_FONT_SIZE_PT;
use gpui_kit::{Context, Window};
use kernova_document::{
    BlockId, Paragraph, ParagraphProps, Position, Range, RunProps, StyleId, Styles, VerticalAlign,
};

/// The font sizes Word's 增大字号 and 减小字号 step through, in points.
/// Above the last they step by ten.
const FONT_STEPS: [f32; 25] = [
    1.0, 2.0, 3.0, 4.0, 5.0, 5.5, 6.5, 7.5, 8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 14.0, 16.0, 18.0,
    20.0, 22.0, 24.0, 26.0, 28.0, 36.0, 48.0, 72.0,
];

/// The least and the most font size Word allows, in points.
pub const MIN_FONT_SIZE: f32 = 1.0;
pub const MAX_FONT_SIZE: f32 = 1638.0;

/// The size 增大字号 (`grow`) or 减小字号 turns `size` into: the next of
/// Word's steps, or the next ten above 72 points.
pub fn next_font_size(size: f32, grow: bool) -> f32 {
    let last = FONT_STEPS[FONT_STEPS.len() - 1];
    if grow {
        if size >= last {
            ((size / 10.0).floor() * 10.0 + 10.0).min(MAX_FONT_SIZE)
        } else {
            FONT_STEPS
                .iter()
                .copied()
                .find(|step| *step > size)
                .unwrap_or(last)
        }
    } else if size > last {
        ((size / 10.0).ceil() * 10.0 - 10.0).max(last)
    } else {
        FONT_STEPS
            .iter()
            .rev()
            .copied()
            .find(|step| *step < size)
            .unwrap_or(MIN_FONT_SIZE)
    }
}

/// Word's 更改大小写 choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseChange {
    /// 句首字母大写: the first letter of each sentence.
    Sentence,
    /// 小写.
    Lower,
    /// 大写.
    Upper,
    /// 每个单词首字母大写: the first letter of each word.
    EachWord,
    /// 切换大小写: every letter the other way.
    Toggle,
    /// 半角: full-width letters, digits and signs to half-width.
    HalfWidth,
    /// 全角: the other way.
    FullWidth,
}

impl CaseChange {
    /// The choices in the order Word's menu lists them.
    pub const ALL: [CaseChange; 7] = [
        CaseChange::Sentence,
        CaseChange::Lower,
        CaseChange::Upper,
        CaseChange::EachWord,
        CaseChange::Toggle,
        CaseChange::HalfWidth,
        CaseChange::FullWidth,
    ];

    /// How Word's menu names it.
    pub fn label(self) -> &'static str {
        match self {
            CaseChange::Sentence => "句首字母大写。",
            CaseChange::Lower => "小写",
            CaseChange::Upper => "大写",
            CaseChange::EachWord => "每个单词首字母大写",
            CaseChange::Toggle => "切换大小写",
            CaseChange::HalfWidth => "半角",
            CaseChange::FullWidth => "全角",
        }
    }
}

fn ends_sentence(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '。' | '！' | '？')
}

/// `text` changed as `change` says, one output per input character, so
/// that the change can go back into the runs it came from.
pub fn change_case(text: &str, change: CaseChange) -> Vec<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut previous: Option<char> = None;
    // Whether the next letter starts a sentence.
    let mut sentence_start = true;
    for c in text.chars() {
        let changed = match change {
            CaseChange::Lower => c.to_lowercase().collect(),
            CaseChange::Upper => c.to_uppercase().collect(),
            CaseChange::Toggle if c.is_lowercase() => c.to_uppercase().collect(),
            CaseChange::Toggle if c.is_uppercase() => c.to_lowercase().collect(),
            CaseChange::EachWord
                if c.is_alphabetic() && !previous.is_some_and(char::is_alphabetic) =>
            {
                c.to_uppercase().collect()
            }
            CaseChange::Sentence if c.is_alphabetic() && sentence_start => {
                c.to_uppercase().collect()
            }
            CaseChange::HalfWidth => half_width(c).to_string(),
            CaseChange::FullWidth => full_width(c).to_string(),
            _ => c.to_string(),
        };
        if c.is_alphanumeric() {
            sentence_start = false;
        } else if ends_sentence(c) {
            sentence_start = true;
        }
        previous = Some(c);
        out.push(changed);
    }
    out
}

fn half_width(c: char) -> char {
    match c {
        '\u{3000}' => ' ',
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        _ => c,
    }
}

fn full_width(c: char) -> char {
    match c {
        ' ' => '\u{3000}',
        '!'..='~' => char::from_u32(c as u32 + 0xFEE0).unwrap_or(c),
        _ => c,
    }
}

/// What Shift+F3 does next to `text`, as Word cycles it: all lower case
/// goes to capitals at the start of each sentence (or of each word, when
/// the text holds no sentence's end), all upper case to lower case, and
/// anything else to upper case.
pub fn next_case(text: &str) -> CaseChange {
    let letters = || text.chars().filter(|c| c.is_alphabetic());
    if letters().all(|c| !c.is_uppercase()) {
        if text.chars().any(ends_sentence) {
            CaseChange::Sentence
        } else {
            CaseChange::EachWord
        }
    } else if letters().all(|c| !c.is_lowercase()) {
        CaseChange::Lower
    } else {
        CaseChange::Upper
    }
}

/// Character formatting with only what clearing it keeps, as Word's does:
/// the highlight, the link and what is no text: a picture, a field and the
/// comments.
fn kept_when_cleared(props: &RunProps) -> RunProps {
    RunProps {
        style: props.link.as_ref().and(props.style.clone()),
        highlight: props.highlight,
        link: props.link.clone(),
        image: props.image,
        field: props.field,
        comments: props.comments.clone(),
        ..RunProps::default()
    }
}

/// Formatting copied for the format painter: the characters', and the
/// paragraph's when the copied selection took in its end.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiedFormat {
    run: RunProps,
    paragraph: Option<(StyleId, ParagraphProps)>,
}

/// The format painter in use: whether it stays on until Esc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Painter {
    sticky: bool,
}

/// The effective font size of text with `props` in a paragraph of `style`.
fn font_size(styles: &Styles, style: &StyleId, props: &RunProps) -> f32 {
    let mut resolved = styles.resolve_paragraph(style).run;
    if let Some(character) = &props.style {
        resolved.merge(&styles.resolve_character(character));
    }
    resolved.merge(props);
    resolved.font_size.unwrap_or(DEFAULT_FONT_SIZE_PT)
}

impl Editor {
    /// Each selected paragraph and the part of it the selection covers.
    fn selected_spans(&self) -> Vec<(BlockId, std::ops::Range<usize>)> {
        let (start, end) = self.ordered_selection();
        self.selected_blocks()
            .into_iter()
            .filter_map(|id| {
                let paragraph = self.doc.paragraph(id)?;
                let from = if id == start.block { start.offset } else { 0 };
                let to = if id == end.block {
                    end.offset
                } else {
                    paragraph.len()
                };
                Some((id, from..to))
            })
            .collect()
    }

    /// The formatting of text typed at the cursor, to change before typing.
    fn pending_props(&self) -> RunProps {
        self.pending
            .clone()
            .unwrap_or_else(|| props_at(&self.doc, self.selection.head))
    }

    fn set_pending(&mut self, props: RunProps, cx: &mut Context<Self>) {
        self.pending = Some(props);
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    // ----- Superscript and subscript ----------------------------------

    fn toggle_vertical_align(
        &mut self,
        align: VerticalAlign,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        if self.selection.is_collapsed() {
            let mut props = self.pending_props();
            let paragraph = self
                .doc
                .paragraph(self.selection.head.block)
                .cloned()
                .unwrap_or_default();
            let on = self
                .doc
                .effective_run_props(&paragraph, &props)
                .vertical_align
                == Some(align);
            props.vertical_align = (!on).then_some(align);
            self.set_pending(props, cx);
            return;
        }
        let all_on = self
            .selected_run_props()
            .iter()
            .all(|props| props.vertical_align == Some(align));
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            tx.format_text(selection.range(), |props| {
                props.vertical_align = (!all_on).then_some(align);
            })?;
            Ok(selection)
        });
    }

    /// 上标 (Ctrl+Shift+=), the other way if all the selection is already.
    /// It takes the place of subscript.
    pub fn toggle_superscript(
        &mut self,
        _: &ToggleSuperscript,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_vertical_align(VerticalAlign::Superscript, window, cx);
    }

    /// 下标, as [`Editor::toggle_superscript`] is 上标.
    pub fn toggle_subscript(
        &mut self,
        _: &ToggleSubscript,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_vertical_align(VerticalAlign::Subscript, window, cx);
    }

    // ----- Clearing formatting ------------------------------------------

    /// 清除所有格式, as Word's: the selected paragraphs go back to 正文 with
    /// no formatting of their own and out of any list, and the selected text
    /// loses its character formatting. The highlight and links stay.
    pub fn clear_all_formatting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        let blocks = self.selected_blocks();
        let collapsed = self.selection.is_collapsed();
        let pending = kept_when_cleared(&self.pending_props());
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for id in blocks {
                tx.update_paragraph(id, |paragraph| {
                    paragraph.style = StyleId::NORMAL;
                    paragraph.props = ParagraphProps::default();
                    paragraph.list = None;
                })?;
            }
            if !collapsed {
                tx.format_text(selection.range(), |props| *props = kept_when_cleared(props))?;
            }
            Ok(selection)
        });
        if collapsed {
            self.set_pending(pending, cx);
        }
    }

    /// 清除字符格式 (Ctrl+Space): the selected text keeps only its highlight
    /// and links, its style's formatting showing again.
    pub fn reset_character_formatting(
        &mut self,
        _: &ResetCharacterFormatting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        if self.selection.is_collapsed() {
            let props = kept_when_cleared(&self.pending_props());
            self.set_pending(props, cx);
            return;
        }
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            tx.format_text(selection.range(), |props| *props = kept_when_cleared(props))?;
            Ok(selection)
        });
    }

    /// 清除段落格式 (Ctrl+Q): the selected paragraphs keep their style but
    /// lose their own alignment, indents and spacing, and leave any list.
    pub fn reset_paragraph_formatting(
        &mut self,
        _: &ResetParagraphFormatting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blocks = self.selected_blocks();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for id in blocks {
                tx.update_paragraph(id, |paragraph| {
                    paragraph.props = ParagraphProps::default();
                    paragraph.list = None;
                })?;
            }
            Ok(selection)
        });
    }

    // ----- Font size ------------------------------------------------------

    /// Changes the size of each piece of the selected text from its own.
    fn step_font_size(
        &mut self,
        step: impl Fn(f32) -> f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        let styles = self.doc.styles().clone();
        if self.selection.is_collapsed() {
            let mut props = self.pending_props();
            let style = self
                .doc
                .paragraph(self.selection.head.block)
                .map_or(StyleId::NORMAL, |paragraph| paragraph.style.clone());
            props.font_size = Some(step(font_size(&styles, &style, &props)));
            self.set_pending(props, cx);
            return;
        }
        let spans: Vec<(BlockId, StyleId, std::ops::Range<usize>)> = self
            .selected_spans()
            .into_iter()
            .filter_map(|(id, span)| {
                let style = self.doc.paragraph(id)?.style.clone();
                Some((id, style, span))
            })
            .collect();
        self.edit(EditKind::Formatting, window, cx, |tx, selection| {
            for (id, style, span) in spans {
                let range = Range::new(Position::new(id, span.start), Position::new(id, span.end));
                tx.format_text(range, |props| {
                    props.font_size = Some(step(font_size(&styles, &style, props)));
                })?;
            }
            Ok(selection)
        });
    }

    /// 增大字号 (Ctrl+Shift+>): to the next of Word's sizes.
    pub fn grow_font(&mut self, _: &GrowFont, window: &mut Window, cx: &mut Context<Self>) {
        self.step_font_size(|size| next_font_size(size, true), window, cx);
    }

    /// 减小字号 (Ctrl+Shift+<).
    pub fn shrink_font(&mut self, _: &ShrinkFont, window: &mut Window, cx: &mut Context<Self>) {
        self.step_font_size(|size| next_font_size(size, false), window, cx);
    }

    /// One point larger (Ctrl+]).
    pub fn grow_font_one_point(
        &mut self,
        _: &GrowFontOnePoint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_font_size(|size| (size + 1.0).min(MAX_FONT_SIZE), window, cx);
    }

    /// One point smaller (Ctrl+[).
    pub fn shrink_font_one_point(
        &mut self,
        _: &ShrinkFontOnePoint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_font_size(|size| (size - 1.0).max(MIN_FONT_SIZE), window, cx);
    }

    // ----- Case -------------------------------------------------------------

    /// The selection, or at a cursor the word around it, which a change of
    /// case changes.
    fn case_target(&self) -> Option<Selection> {
        if !self.selection.is_collapsed() {
            return Some(self.selection);
        }
        let head = self.selection.head;
        let text = self.paragraph_text(head.block);
        let (start, end) = word_at(&text, head.offset);
        (start < end).then(|| Selection {
            anchor: Position::new(head.block, start),
            head: Position::new(head.block, end),
            upstream: false,
        })
    }

    fn selected_text_of(&self, target: Selection) -> String {
        let (start, end) = match self.doc.compare(target.anchor, target.head) {
            Some(std::cmp::Ordering::Greater) => (target.head, target.anchor),
            _ => (target.anchor, target.head),
        };
        let mut text = String::new();
        for block in self.blocks_between(start.block, end.block) {
            if let Some(paragraph) = block.as_paragraph() {
                let full = paragraph.text();
                let from = if block.id == start.block {
                    start.offset
                } else {
                    0
                };
                let to = if block.id == end.block {
                    end.offset
                } else {
                    full.len()
                };
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&full[from..to]);
            }
        }
        text
    }

    /// Changes the case of the selection, or of the word at the cursor, and
    /// leaves the changed text selected.
    pub fn change_case(&mut self, change: CaseChange, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        let Some(target) = self.case_target() else {
            return;
        };
        let reversed =
            self.doc.compare(target.anchor, target.head) == Some(std::cmp::Ordering::Greater);
        let (start, end) = if reversed {
            (target.head, target.anchor)
        } else {
            (target.anchor, target.head)
        };
        let text = self.selected_text_of(target);
        let mut changed = change_case(&text, change).into_iter();
        let mut spans = Vec::new();
        if let (Some(first), Some(last)) =
            (self.doc.index_of(start.block), self.doc.index_of(end.block))
        {
            for block in &self.doc.blocks()[first..=last] {
                if let Some(paragraph) = block.as_paragraph() {
                    let len = paragraph.len();
                    let from = if block.id == start.block {
                        start.offset
                    } else {
                        0
                    };
                    let to = if block.id == end.block {
                        end.offset
                    } else {
                        len
                    };
                    let part = &paragraph.text()[from..to];
                    let outputs: Vec<String> = part
                        .chars()
                        .map(|_| changed.next().unwrap_or_default())
                        .collect();
                    // The newline between paragraphs.
                    if block.id != end.block {
                        changed.next();
                    }
                    spans.push((block.id, from, to, outputs));
                }
            }
        }
        let mut new_end = end;
        self.edit(EditKind::Other, window, cx, |tx, _| {
            for (id, from, to, outputs) in &spans {
                let mut len = 0usize;
                tx.update_paragraph(*id, |paragraph| {
                    len = rewrite_span(paragraph, *from, *to, outputs);
                })?;
                if *id == end.block {
                    new_end = Position::new(*id, from + len);
                }
            }
            let (anchor, head) = if reversed {
                (new_end, start)
            } else {
                (start, new_end)
            };
            Ok(Selection {
                anchor,
                head,
                upstream: false,
            })
        });
    }

    /// 更改大小写 (Shift+F3): the next case in Word's cycle.
    pub fn cycle_case(&mut self, _: &ChangeCase, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.case_target() else {
            return;
        };
        let change = next_case(&self.selected_text_of(target));
        self.change_case(change, window, cx);
    }

    // ----- Format painter -------------------------------------------------

    /// The formatting the format painter or Ctrl+Alt+C copies: the
    /// characters' at the cursor or the selection's start, and the
    /// paragraph's when the selection takes in a paragraph's end.
    fn format_here(&self) -> CopiedFormat {
        let (start, end) = self.ordered_selection();
        let mut run = if self.selection.is_collapsed() {
            self.pending_props()
        } else {
            let paragraph = self.doc.paragraph(start.block);
            let text = paragraph.map(Paragraph::text).unwrap_or_default();
            let next = text[start.offset..]
                .chars()
                .next()
                .map_or(start.offset, |c| start.offset + c.len_utf8());
            paragraph.map(|p| p.props_at(next)).unwrap_or_default()
        };
        run.link = None;
        run.image = None;
        run.field = None;
        run.comments = Default::default();
        if run.style.as_ref() == Some(&StyleId::HYPERLINK) {
            run.style = None;
        }
        let takes_in_end = !self.selection.is_collapsed()
            && (start.block != end.block
                || self
                    .doc
                    .paragraph(start.block)
                    .is_some_and(|p| start.offset == 0 && end.offset == p.len()));
        let paragraph = takes_in_end
            .then(|| self.doc.paragraph(start.block))
            .flatten()
            .map(|p| (p.style.clone(), p.props.clone()));
        CopiedFormat { run, paragraph }
    }

    /// 复制格式 (Ctrl+Alt+C).
    pub fn copy_format(&mut self, _: &CopyFormat, _: &mut Window, cx: &mut Context<Self>) {
        self.copied_format = Some(self.format_here());
        cx.notify();
    }

    /// 粘贴格式 (Ctrl+Alt+V), by Word's rules: onto a selection, only the
    /// characters' formatting; at a cursor, onto the word there, and the
    /// paragraph's formatting onto its paragraph if it was copied.
    pub fn paste_format(&mut self, _: &PasteFormat, window: &mut Window, cx: &mut Context<Self>) {
        let Some(copied) = self.copied_format.clone() else {
            return;
        };
        self.commit_composition();
        let apply = move |props: &mut RunProps| {
            let mut next = copied.run.clone();
            next.link = props.link.clone();
            next.image = props.image;
            next.field = props.field;
            next.comments = props.comments.clone();
            if props.link.is_some() && next.style.is_none() {
                next.style = props.style.clone();
            }
            *props = next;
        };
        if !self.selection.is_collapsed() {
            self.edit(EditKind::Other, window, cx, |tx, selection| {
                tx.format_text(selection.range(), &apply)?;
                Ok(selection)
            });
            return;
        }
        let head = self.selection.head;
        let word = self.case_target();
        let paragraph = self
            .copied_format
            .as_ref()
            .and_then(|copied| copied.paragraph.clone());
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            if let Some(word) = word {
                tx.format_text(word.range(), &apply)?;
            }
            if let Some((style, props)) = paragraph {
                tx.update_paragraph(head.block, |p| {
                    p.style = style;
                    p.props = props;
                })?;
            }
            Ok(selection)
        });
    }

    /// 格式刷: copies the formatting here, to paint onto the next text
    /// selected with the mouse; `sticky`, as a double-click starts it, it
    /// paints until Esc.
    pub fn start_format_painter(&mut self, sticky: bool, cx: &mut Context<Self>) {
        self.copied_format = Some(self.format_here());
        self.painter = Some(Painter { sticky });
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    /// Whether the format painter is in use, and if so whether it stays on.
    pub fn format_painter(&self) -> Option<bool> {
        self.painter.map(|painter| painter.sticky)
    }

    /// Puts the format painter down.
    pub fn stop_format_painter(&mut self, cx: &mut Context<Self>) {
        if self.painter.take().is_some() {
            cx.emit(EditorEvent::SelectionChanged);
            cx.notify();
        }
    }

    pub(super) fn cancel_format_painter(
        &mut self,
        _: &CancelFormatPainter,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.painter.is_some() {
            self.stop_format_painter(cx);
        } else {
            cx.propagate();
        }
    }

    /// After the mouse selected text: paints it with the format painter.
    pub(super) fn paint_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(painter) = self.painter else {
            return;
        };
        self.paste_format(&PasteFormat, window, cx);
        if !painter.sticky {
            self.stop_format_painter(cx);
        }
    }

    // ----- Paste text only ----------------------------------------------

    /// 只保留文本 (Ctrl+Shift+V): the clipboard's text, formatted as the
    /// text at the cursor is.
    pub fn paste_text_only(
        &mut self,
        _: &PasteTextOnly,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        self.insert(&text, window, cx);
    }

    // ----- Formatting marks ---------------------------------------------

    /// Whether paragraph marks, spaces, tabs and breaks show.
    pub fn shows_formatting_marks(&self) -> bool {
        self.show_marks
    }

    /// 显示/隐藏编辑标记 (Ctrl+*): a view setting, not part of the document.
    pub fn toggle_formatting_marks(
        &mut self,
        _: &ToggleFormattingMarks,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_marks = !self.show_marks;
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }
}

/// Puts `outputs`, one per character of `from..to`, into the paragraph's
/// runs in place of those characters, each keeping its run's formatting.
/// Returns the new length of the span in bytes.
fn rewrite_span(paragraph: &mut Paragraph, from: usize, to: usize, outputs: &[String]) -> usize {
    let mut outputs = outputs.iter();
    let mut offset = 0;
    let mut len = 0;
    for run in &mut paragraph.runs {
        let start = offset;
        let end = offset + run.text.len();
        offset = end;
        if end <= from || start >= to {
            continue;
        }
        let mut text = String::with_capacity(run.text.len());
        for (index, c) in run.text.char_indices() {
            let at = start + index;
            if at >= from && at < to {
                let out = outputs.next().cloned().unwrap_or_else(|| c.to_string());
                len += out.len();
                text.push_str(&out);
            } else {
                text.push(c);
            }
        }
        run.text = text;
    }
    len
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn font_sizes_step_as_words_do() {
        let mut size = 1.0;
        let mut seen = Vec::new();
        for _ in 0..27 {
            size = next_font_size(size, true);
            seen.push(size);
        }
        assert_eq!(
            seen,
            [
                2.0, 3.0, 4.0, 5.0, 5.5, 6.5, 7.5, 8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 14.0, 16.0,
                18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 36.0, 48.0, 72.0, 80.0, 90.0, 100.0
            ]
        );
        assert_eq!(next_font_size(13.0, true), 14.0);
        assert_eq!(next_font_size(13.0, false), 12.0);
        assert_eq!(next_font_size(75.0, true), 80.0);
        assert_eq!(next_font_size(75.0, false), 72.0);
        assert_eq!(next_font_size(1638.0, false), 1630.0);
        assert_eq!(next_font_size(1630.0, true), 1638.0);
        assert_eq!(next_font_size(1638.0, true), 1638.0);
        assert_eq!(next_font_size(1.0, false), 1.0);
        assert_eq!(next_font_size(7.5, false), 6.5);
    }

    #[::core::prelude::v1::test]
    fn cases_change_as_words_do() {
        let joined = |text: &str, change| change_case(text, change).concat();
        let text = "hello WORLD. abc ABC１２ab";
        assert_eq!(
            joined(text, CaseChange::Lower),
            "hello world. abc abc１２ab"
        );
        assert_eq!(
            joined(text, CaseChange::Upper),
            "HELLO WORLD. ABC ABC１２AB"
        );
        assert_eq!(
            joined(text, CaseChange::EachWord),
            "Hello WORLD. Abc ABC１２Ab"
        );
        assert_eq!(
            joined(text, CaseChange::Sentence),
            "Hello WORLD. Abc ABC１２ab"
        );
        assert_eq!(
            joined(text, CaseChange::Toggle),
            "HELLO world. ABC abc１２AB"
        );
        assert_eq!(
            joined(text, CaseChange::HalfWidth),
            "hello WORLD. abc ABC12ab"
        );
        assert_eq!(
            joined(text, CaseChange::FullWidth),
            "ｈｅｌｌｏ　ＷＯＲＬＤ．　ａｂｃ　ＡＢＣ１２ａｂ"
        );
        // Chinese stays as it is.
        assert_eq!(joined("中文 text", CaseChange::Upper), "中文 TEXT");
    }

    #[::core::prelude::v1::test]
    fn shift_f3_cycles_as_words_does() {
        assert_eq!(
            next_case("hello world. second sentence"),
            CaseChange::Sentence
        );
        assert_eq!(next_case("hello world"), CaseChange::EachWord);
        assert_eq!(next_case("Hello World"), CaseChange::Upper);
        assert_eq!(next_case("HELLO WORLD"), CaseChange::Lower);
        assert_eq!(next_case("hELLO wORLD"), CaseChange::Upper);
        let mut text = "hello world".to_owned();
        let mut seen = Vec::new();
        for _ in 0..3 {
            text = change_case(&text, next_case(&text)).concat();
            seen.push(text.clone());
        }
        assert_eq!(seen, ["Hello World", "HELLO WORLD", "hello world"]);
    }
}
