//! Typing and deleting text, and the input method.

use super::{EditKind, Editor, EditorEvent, Selection};
use crate::actions::*;
use crate::links;
use gpui_kit::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window};
use kernova_document::{
    BlockId, Document, EditError, Origin, Paragraph, Position, Range, Run, RunProps, Transaction,
    Tx, View,
};

/// Text being composed with an input method: inserted into the document so
/// it shows in place, but kept out of the undo history until it is committed.
pub(super) struct Composition {
    pub(super) block: BlockId,
    pub(super) range: std::ops::Range<usize>,
    pub(super) transaction: Transaction,
}

impl Editor {
    /// Inserts typed or pasted text in place of the selection.
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.contains('\n') {
            self.insert_plain_lines(&text, window, cx);
            return;
        }
        let pending = self.pending.take();
        self.edit(EditKind::Typing, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let props = pending.unwrap_or_else(|| props_at(tx.doc(), at));
            let end = tx.insert_text_with(at, &text, props)?;
            Ok(Selection::collapsed(end))
        });
    }

    /// Inserts text with line breaks as separate paragraphs in the style of
    /// the paragraph at the cursor.
    fn insert_plain_lines(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let template = tx.doc().paragraph(at.block).cloned().unwrap_or_default();
            let props = props_at(tx.doc(), at);
            let fragment: Vec<Paragraph> = text
                .split('\n')
                .map(|line| Paragraph {
                    runs: vec![Run::styled(line, props.clone())],
                    ..template.clone()
                })
                .collect();
            let end = tx.insert_fragment(at, fragment)?;
            Ok(Selection::collapsed(end))
        });
    }

    /// Keeps composed text: records it for undo and ends the composition.
    pub(super) fn commit_composition(&mut self) {
        let Some(composition) = self.composition.take() else {
            return;
        };
        let start = Position::new(composition.block, composition.range.start);
        let end = Position::new(composition.block, composition.range.end);
        let starts_page_text = self.keep_added_page_text();
        let mut transaction = composition.transaction;
        transaction.selection_before = Some(Range::collapsed(start));
        transaction.selection_after = Some(Range::collapsed(end));
        match starts_page_text {
            true => self.history.record_merged(transaction),
            false => self.history.record(transaction),
        }
        self.modified = true;
    }

    /// Takes composed text back out of the document, returning where it
    /// started.
    fn cancel_composition(&mut self) -> Option<Position> {
        let composition = self.composition.take()?;
        let removal = composition.transaction.inverted();
        match self.doc.apply(&removal) {
            Ok(()) => self.follow(removal.changes(&self.doc)),
            Err(error) => log::warn!("could not remove composed text: {error}"),
        }
        Some(Position::new(composition.block, composition.range.start))
    }

    fn select_utf16(&mut self, range: std::ops::Range<usize>) {
        let block = self.selection.head.block;
        let text = self.paragraph_text(block);
        let start = utf16_to_byte(&text, range.start);
        let end = utf16_to_byte(&text, range.end);
        self.selection = Selection {
            anchor: Position::new(block, start),
            head: Position::new(block, end),
            upstream: false,
        };
    }

    fn delete_backward(&mut self, by_word: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_collapsed() {
            self.edit(EditKind::Other, window, cx, |tx, selection| {
                Ok(Selection::collapsed(tx.delete(selection.range())?))
            });
            return;
        }
        let head = self.selection.head;
        let in_list = self
            .doc
            .paragraph(head.block)
            .is_some_and(|p| p.list.is_some());
        let at_start = self.shown_paragraph(head.block).shown_at(head.offset) == 0;
        if at_start && in_list {
            self.edit(EditKind::Other, window, cx, |tx, selection| {
                tx.set_list(head.block, None)?;
                Ok(selection)
            });
            return;
        }
        let from = self.step(head, false, by_word);
        if from == head {
            return;
        }
        if self.crosses_cells(from, head) {
            self.remove_empty_beside_table(head, from, window, cx);
            return;
        }
        self.edit(EditKind::Other, window, cx, |tx, _| {
            Ok(Selection::collapsed(tx.delete(Range::new(from, head))?))
        });
    }

    fn delete_forward(&mut self, by_word: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_collapsed() {
            self.edit(EditKind::Other, window, cx, |tx, selection| {
                Ok(Selection::collapsed(delete_selection(tx, selection)?))
            });
            return;
        }
        let head = self.selection.head;
        let to = self.step(head, true, by_word);
        if to == head {
            return;
        }
        if self.crosses_cells(head, to) {
            self.remove_empty_beside_table(head, to, window, cx);
            return;
        }
        self.edit(EditKind::Other, window, cx, |tx, _| {
            let at = tx.delete(Range::new(head, to))?;
            Ok(Selection::collapsed(past_deleted(tx, at)))
        });
    }

    pub(super) fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_backward(false, window, cx);
    }

    pub(super) fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_forward(false, window, cx);
    }

    pub(super) fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_backward(true, window, cx);
    }

    pub(super) fn delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_forward(true, window, cx);
    }

    pub(super) fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let paragraph = tx.doc().paragraph(at.block).cloned().unwrap_or_default();
            // Enter in an empty list item ends the list, as in Word.
            if paragraph.list.is_some() && paragraph.shows_nothing(View::Final) {
                tx.set_list(at.block, None)?;
                return Ok(Selection::collapsed(at));
            }
            Ok(Selection::collapsed(tx.split_block(at)?))
        });
    }

    pub(super) fn line_break(
        &mut self,
        _: &LineBreak,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert_break(kernova_document::LINE_BREAK, window, cx);
    }

    pub(super) fn insert_page_break(
        &mut self,
        _: &InsertPageBreak,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A header has no pages of its own to break.
        if !self.is_editing_page_text() {
            self.insert_break(kernova_document::PAGE_BREAK, window, cx);
        }
    }

    fn insert_break(&mut self, ch: char, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let props = props_at(tx.doc(), at);
            let end = tx.insert_text_with(at, &ch.to_string(), props)?;
            Ok(Selection::collapsed(end))
        });
    }

    pub(super) fn tab(&mut self, _: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.move_to_cell(true, window, cx) {
            return;
        }
        let at_item_start = self.selection.is_collapsed() && self.selection.head.offset == 0;
        let spans = !self.selection.is_collapsed()
            && self.selection.anchor.block != self.selection.head.block;
        if (at_item_start || spans) && self.change_list_level(true, window, cx) {
            return;
        }
        self.insert("\t", window, cx);
    }

    pub(super) fn outdent(&mut self, _: &Outdent, window: &mut Window, cx: &mut Context<Self>) {
        if self.move_to_cell(false, window, cx) {
            return;
        }
        self.change_list_level(false, window, cx);
    }

    pub fn insert_page_break_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.insert_page_break(&InsertPageBreak, window, cx);
    }
}

/// Input method support. The text the platform sees is the paragraph the
/// cursor is in, measured in UTF-16 code units.
impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        adjusted_range: &mut Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.paragraph_text(self.selection.head.block);
        let start = utf16_to_byte(&text, range_utf16.start);
        let end = utf16_to_byte(&text, range_utf16.end).max(start);
        adjusted_range.replace(byte_to_utf16(&text, start)..byte_to_utf16(&text, end));
        Some(text[start..end].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let Selection { anchor, head, .. } = self.selection;
        let text = self.paragraph_text(head.block);
        let head16 = byte_to_utf16(&text, head.offset);
        if anchor.block != head.block {
            return Some(UTF16Selection {
                range: head16..head16,
                reversed: false,
            });
        }
        let anchor16 = byte_to_utf16(&text, anchor.offset);
        Some(UTF16Selection {
            range: anchor16.min(head16)..anchor16.max(head16),
            reversed: head16 < anchor16,
        })
    }

    fn marked_text_range(
        &self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        let composition = self.composition.as_ref()?;
        if composition.block != self.selection.head.block {
            return None;
        }
        let text = self.paragraph_text(composition.block);
        Some(
            byte_to_utf16(&text, composition.range.start)
                ..byte_to_utf16(&text, composition.range.end),
        )
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<std::ops::Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(start) = self.cancel_composition() {
            self.selection = Selection::collapsed(start);
        } else if let Some(range) = range_utf16 {
            self.select_utf16(range);
        }
        if text.is_empty() {
            if !self.selection.is_collapsed() {
                self.edit(EditKind::Other, window, cx, |tx, selection| {
                    Ok(Selection::collapsed(delete_selection(tx, selection)?))
                });
            } else {
                cx.notify();
            }
            return;
        }
        self.insert(text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<std::ops::Range<usize>>,
        new_text: &str,
        new_selected_range: Option<std::ops::Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = match self.cancel_composition() {
            Some(start) => start,
            None => {
                if let Some(range) = range_utf16 {
                    self.select_utf16(range);
                }
                if !self.selection.is_collapsed() {
                    self.edit(EditKind::Other, window, cx, |tx, selection| {
                        Ok(Selection::collapsed(delete_selection(tx, selection)?))
                    });
                }
                self.selection.head
            }
        };
        if new_text.is_empty() {
            self.selection = Selection::collapsed(at);
            cx.notify();
            return;
        }
        if self.shows_original() {
            cx.emit(EditorEvent::EditRefused);
            return;
        }
        let props = self
            .pending
            .clone()
            .unwrap_or_else(|| props_at(&self.doc, at));
        let by = self.writer(cx);
        let insert = |tx: &mut Tx<'_>| tx.insert_text_with(at, new_text, props);
        match self.doc.edit_by(Origin::User, by, insert) {
            Ok((end, transaction)) => {
                self.follow(transaction.changes(&self.doc));
                self.composition = Some(Composition {
                    block: at.block,
                    range: at.offset..end.offset,
                    transaction,
                });
                self.modified = true;
                let head = match new_selected_range {
                    Some(range) => {
                        let offset = at.offset + utf16_to_byte(new_text, range.end);
                        Position::new(at.block, offset)
                    }
                    None => end,
                };
                self.selection = Selection::collapsed(head);
            }
            Err(error) => log::warn!("could not show composed text: {error}"),
        }
        self.autoscroll = true;
        cx.emit(EditorEvent::Edited);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let block = self.selection.head.block;
        let text = self.paragraph_text(block);
        let offset = utf16_to_byte(&text, range_utf16.start);
        self.window_caret(Position::new(block, offset))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (pos, _) = self.window_hit(point)?;
        if pos.block != self.selection.head.block {
            return None;
        }
        Some(byte_to_utf16(&self.paragraph_text(pos.block), pos.offset))
    }
}

/// Deletes the selection, if any, and returns where what replaces it goes.
pub(super) fn delete_selection(
    tx: &mut Tx<'_>,
    selection: Selection,
) -> Result<Position, EditError> {
    if selection.is_collapsed() {
        return Ok(selection.head);
    }
    let at = tx.delete(selection.range())?;
    Ok(past_deleted(tx, at))
}

/// The position after what was just taken out at `at`, which is still there
/// if changes are tracked.
pub(super) fn past_deleted(tx: &Tx<'_>, at: Position) -> Position {
    match tx.doc().settings().track_changes {
        true => tx.doc().after_deleted(at),
        false => at,
    }
}

/// The formatting text typed at `at` takes. Text typed at either end of a
/// link is not part of it, as in Word.
pub(super) fn props_at(doc: &Document, at: Position) -> RunProps {
    doc.paragraph(at.block)
        .map(|paragraph| {
            let mut props = paragraph.props_at(at.offset);
            if props.link.is_some() && !links::is_inside_link(paragraph, at.offset) {
                links::unlink(&mut props);
            }
            props
        })
        .unwrap_or_default()
}

fn utf16_to_byte(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (index, ch) in text.char_indices() {
        if units >= utf16 {
            return index;
        }
        units += ch.len_utf16();
    }
    text.len()
}

fn byte_to_utf16(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())]
        .chars()
        .map(char::len_utf16)
        .sum()
}

impl Editor {
    /// Replace the selection as one undoable operation, keeping rich data
    /// attached to the run even when two notes show the same text.
    pub fn insert_scholar(
        &mut self,
        content: kernova_document::scholar::Content,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use kernova_document::scholar::Content;
        let ordinal = if let Content::Note { end, .. } = &content {
            1 + self
                .doc
                .paragraphs()
                .flat_map(|(_, p)| &p.runs)
                .filter(|r| matches!(r.props.content(),Some(Content::Note{end:e,..}) if e==end))
                .count()
        } else {
            0
        };
        let text = content.label(ordinal);
        self.edit(EditKind::Other, window, cx, |tx, s| {
            let at = delete_selection(tx, s)?;
            let mut props = props_at(tx.doc(), at);
            if matches!(content, Content::Note { .. }) {
                props.vertical_align = Some(kernova_document::VerticalAlign::Superscript)
            }
            props.typography_mut().content = Some(content);
            let end = tx.insert_text_with(at, &text, props)?;
            Ok(Selection::collapsed(end))
        });
        self.pending = Some(RunProps::default());
    }

    pub fn bibliography(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut entries = vec![];
        for line in self
            .doc
            .paragraphs()
            .flat_map(|(_, p)| &p.runs)
            .filter_map(|r| r.props.content()?.reference())
        {
            if !entries.contains(&line) {
                entries.push(line);
            }
        }
        if entries.is_empty() {
            return false;
        }
        let mut text = String::from("参考文献");
        for (n, entry) in entries.into_iter().enumerate() {
            text.push_str(&format!("\n[{}] {entry}", n + 1));
        }
        self.insert(&text, window, cx);
        true
    }
}

impl Editor {
    /// Include a caret on either edge. At a boundary prefer the object
    /// that starts at the cursor, falling back to the previous one.
    fn selected_item<T>(
        &self,
        read: impl Fn(&kernova_document::Run) -> Option<T>,
    ) -> Option<(Range, T)> {
        let (a, b) = self.ordered_selection();
        if a.block != b.block {
            return None;
        }
        let mut start = 0;
        let mut previous = None;
        for r in &self.doc.paragraph(a.block)?.runs {
            let stop = start + r.text.len();
            if a.offset >= start
                && b.offset <= stop
                && let Some(item) = read(r)
            {
                let range = Range::new(Position::new(a.block, start), Position::new(a.block, stop));
                let value = (range, item);
                if a.offset < stop {
                    return Some(value);
                }
                previous = Some(value);
            }
            if start > a.offset {
                break;
            }
            start = stop;
        }
        previous
    }
    pub fn selected_note(&self) -> Option<(Range, bool, String)> {
        use kernova_document::scholar::{Content, NoteSpan};
        let (range, (end, body)) = self.selected_item(|run| {
            let Content::Note { end, spans } = run.props.content()? else {
                return None;
            };
            (!spans.iter().any(|s| s.text.contains(['\r', '\n'])))
                .then(|| (*end, spans.iter().map(NoteSpan::markup).collect()))
        })?;
        Some((range, end, body))
    }

    fn equation_run(&self) -> Option<(Range, (RunProps, String))> {
        self.selected_item(|run| {
            let item = run.props.content()?;
            let expr = item.equation()?;
            (run.text == item.label(0)).then(|| (run.props.clone(), expr.tex()))
        })
    }

    pub fn selected_equation(&self) -> Option<(Range, String)> {
        let (range, (_, source)) = self.equation_run()?;
        Some((range, source))
    }

    pub fn revise_equation(
        &mut self,
        range: Range,
        equation: kernova_document::scholar::Equation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((current, (mut props, _))) = self.equation_run() else {
            return false;
        };
        if current != range || !equation.valid() {
            return false;
        }
        let item = equation.content();
        let label = item.label(0);
        props.typography_mut().content = Some(item);
        let changed = self.edit(EditKind::Other, window, cx, |tx, _| {
            let at = tx.delete(range)?;
            let end = tx.insert_text_with(at, &label, props)?;
            Ok(Selection::collapsed(end))
        });
        if changed {
            self.pending = Some(RunProps::default());
        }
        changed
    }

    pub fn revise_note(
        &mut self,
        range: Range,
        end: bool,
        spans: Vec<kernova_document::scholar::NoteSpan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.edit(EditKind::Other, window, cx, |tx, s| {
            tx.format_text(range, |p| {
                p.typography_mut().content = Some(kernova_document::scholar::Content::Note {
                    end,
                    spans: spans.clone(),
                });
            })?;
            Ok(s)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_offsets() {
        let text = "a中😀b";
        assert_eq!(byte_to_utf16(text, 0), 0);
        assert_eq!(byte_to_utf16(text, 1), 1);
        assert_eq!(byte_to_utf16(text, 4), 2);
        assert_eq!(byte_to_utf16(text, 8), 4);
        assert_eq!(utf16_to_byte(text, 4), 8);
        assert_eq!(utf16_to_byte(text, 2), 4);
        assert_eq!(utf16_to_byte(text, 99), text.len());
    }
}
