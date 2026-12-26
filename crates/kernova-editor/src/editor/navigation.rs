//! Moving the cursor and extending the selection: by characters, words,
//! lines, pages and to the ends of the document.

use super::{Editor, Selection};
use crate::actions::*;
use gpui_kit::{Context, Window, point, px};
use kernova_document::{BlockId, Position, Range};
use unicode_segmentation::UnicodeSegmentation as _;

impl Editor {
    /// Moves the cursor, extending the selection or collapsing it.
    pub(super) fn move_head(
        &mut self,
        head: Position,
        upstream: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let anchor = if extend { self.selection.anchor } else { head };
        self.goal_x = None;
        self.select(
            Selection {
                anchor,
                head,
                upstream,
            },
            window,
            cx,
        );
    }

    pub(super) fn neighbour_block(&self, block: BlockId, forward: bool) -> Option<BlockId> {
        let (story, index) = self.doc.place_in_story(block)?;
        let next = if forward {
            index.checked_add(1)?
        } else {
            index.checked_sub(1)?
        };
        self.doc.story(story)?.get(next).map(|block| block.id)
    }

    /// The position a character or a word after another, or before it, in
    /// the text as it shows. Past a paragraph's end is the next one's start,
    /// unless the two show as one.
    pub(super) fn step(&self, pos: Position, forward: bool, by_word: bool) -> Position {
        let mut at = pos;
        loop {
            let paragraph = self.shown_paragraph(at.block);
            let text = &paragraph.text;
            let offset = paragraph.shown_at(at.offset);
            let is_at_end = offset == if forward { text.len() } else { 0 };
            if !is_at_end {
                let offset = match (forward, by_word) {
                    (true, true) => next_word(text, offset),
                    (true, false) => next_grapheme(text, offset),
                    (false, true) => previous_word(text, offset),
                    (false, false) => previous_grapheme(text, offset),
                };
                return Position::new(at.block, paragraph.offset_of(offset));
            }
            let Some(next) = self.neighbour_block(at.block, forward) else {
                return pos;
            };
            let first = if forward { at.block } else { next };
            let offset = match forward {
                true => 0,
                false => self
                    .doc
                    .paragraph(next)
                    .map_or(0, |paragraph| paragraph.len()),
            };
            at = Position::new(next, offset);
            if !self.shows_on(first) {
                return at;
            }
        }
    }

    /// The word around a position, in the text as it shows.
    pub(super) fn word_around(&self, pos: Position) -> (Position, Position) {
        let paragraph = self.shown_paragraph(pos.block);
        let (start, end) = word_at(&paragraph.text, paragraph.shown_at(pos.offset));
        let at = |offset| Position::new(pos.block, paragraph.offset_of(offset));
        // What is left out before the word is not in it.
        let start = match paragraph.text[start..].chars().next() {
            Some(first) if start < end => Position::new(
                pos.block,
                at(start + first.len_utf8()).offset - first.len_utf8(),
            ),
            _ => at(start),
        };
        (start, at(end))
    }

    /// The word the cursor is in, or nothing where it is in none.
    pub(super) fn word_at_cursor(&self) -> Range {
        let head = self.selection.head;
        let (start, end) = self.word_around(head);
        let text = self.paragraph_text(head.block);
        match text[start.offset..end.offset].trim().is_empty() {
            true => Range::collapsed(head),
            false => Range::new(start, end),
        }
    }

    fn horizontal(
        &mut self,
        forward: bool,
        by_word: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        if !extend && !self.selection.is_collapsed() && !by_word {
            let (start, end) = self.ordered_selection();
            let to = if forward { end } else { start };
            self.move_head(to, false, false, window, cx);
            return;
        }
        let head = self.step(self.selection.head, forward, by_word);
        self.move_head(head, false, extend, window, cx);
    }

    fn vertical(
        &mut self,
        lines: isize,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        let Some(text) = self.text_view() else {
            return;
        };
        let selection = self.selection;
        let (Some(caret), Some(current)) = (
            text.caret(selection.head, selection.upstream),
            text.placed_line(selection.head, selection.upstream),
        ) else {
            return;
        };
        let goal = self.goal_x.unwrap_or(caret.x);
        let mut target = Some(current);
        for _ in 0..lines.unsigned_abs() {
            target = target.and_then(|line| text.vertical(line, lines > 0, goal));
        }
        let (head, upstream) = match target {
            Some(target) => text.hit_line(target, goal),
            None if lines < 0 => (self.text_start(), false),
            None => (self.text_end(), false),
        };
        self.move_head(head, upstream, extend, window, cx);
        self.goal_x = Some(goal);
    }

    fn line_edge(&mut self, end: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        let Some(text) = self.text_view() else {
            return;
        };
        let Some(placed) = text.placed_line(self.selection.head, self.selection.upstream) else {
            return;
        };
        let (start_pos, end_pos) = text.line_ends(placed);
        let (head, upstream) = if end { end_pos } else { start_pos };
        self.move_head(head, upstream, extend, window, cx);
    }

    fn document_edge(
        &mut self,
        end: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        let head = if end {
            self.text_end()
        } else {
            self.text_start()
        };
        self.move_head(head, false, extend, window, cx);
    }

    fn page(&mut self, down: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        let (Some(layout), Some(text)) = (self.layout.clone(), self.text_view()) else {
            return;
        };
        let Some(caret) = text.caret(self.selection.head, self.selection.upstream) else {
            return;
        };
        let distance = self.viewport.size.height.max(px(100.));
        let distance = if down { distance } else { -distance };
        let goal = self.goal_x.unwrap_or(caret.x);
        let from = point(goal, caret.top + caret.height / 2.);
        let target = self.in_content(&layout, caret.page, from) + point(px(0.), distance);
        let (head, upstream) = self.content_hit(&layout, target).unwrap_or((
            if down {
                self.text_end()
            } else {
                self.text_start()
            },
            false,
        ));
        self.scroll.y += distance;
        self.move_head(head, upstream, extend, window, cx);
        self.goal_x = Some(goal);
    }

    pub(super) fn move_left(&mut self, _: &MoveLeft, window: &mut Window, cx: &mut Context<Self>) {
        if self.nudge_picture(-1., 0., window, cx) {
            return;
        }
        self.horizontal(false, false, false, window, cx);
    }

    pub(super) fn move_right(
        &mut self,
        _: &MoveRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nudge_picture(1., 0., window, cx) {
            return;
        }
        self.horizontal(true, false, false, window, cx);
    }

    pub(super) fn move_up(&mut self, _: &MoveUp, window: &mut Window, cx: &mut Context<Self>) {
        if self.nudge_picture(0., -1., window, cx) {
            return;
        }
        self.vertical(-1, false, window, cx);
    }

    pub(super) fn move_down(&mut self, _: &MoveDown, window: &mut Window, cx: &mut Context<Self>) {
        if self.nudge_picture(0., 1., window, cx) {
            return;
        }
        self.vertical(1, false, window, cx);
    }

    pub(super) fn move_word_left(
        &mut self,
        _: &MoveWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.horizontal(false, true, false, window, cx);
    }

    pub(super) fn move_word_right(
        &mut self,
        _: &MoveWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.horizontal(true, true, false, window, cx);
    }

    pub(super) fn move_line_start(
        &mut self,
        _: &MoveLineStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line_edge(false, false, window, cx);
    }

    pub(super) fn move_line_end(
        &mut self,
        _: &MoveLineEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line_edge(true, false, window, cx);
    }

    pub(super) fn move_document_start(
        &mut self,
        _: &MoveDocumentStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.document_edge(false, false, window, cx);
    }

    pub(super) fn move_document_end(
        &mut self,
        _: &MoveDocumentEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.document_edge(true, false, window, cx);
    }

    pub(super) fn page_up(&mut self, _: &PageUp, window: &mut Window, cx: &mut Context<Self>) {
        self.page(false, false, window, cx);
    }

    pub(super) fn page_down(&mut self, _: &PageDown, window: &mut Window, cx: &mut Context<Self>) {
        self.page(true, false, window, cx);
    }

    pub(super) fn select_left(
        &mut self,
        _: &SelectLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.horizontal(false, false, true, window, cx);
    }

    pub(super) fn select_right(
        &mut self,
        _: &SelectRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.horizontal(true, false, true, window, cx);
    }

    pub(super) fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1, true, window, cx);
    }

    pub(super) fn select_down(
        &mut self,
        _: &SelectDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vertical(1, true, window, cx);
    }

    pub(super) fn select_word_left(
        &mut self,
        _: &SelectWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.horizontal(false, true, true, window, cx);
    }

    pub(super) fn select_word_right(
        &mut self,
        _: &SelectWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.horizontal(true, true, true, window, cx);
    }

    pub(super) fn select_line_start(
        &mut self,
        _: &SelectLineStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line_edge(false, true, window, cx);
    }

    pub(super) fn select_line_end(
        &mut self,
        _: &SelectLineEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line_edge(true, true, window, cx);
    }

    pub(super) fn select_document_start(
        &mut self,
        _: &SelectDocumentStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.document_edge(false, true, window, cx);
    }

    pub(super) fn select_document_end(
        &mut self,
        _: &SelectDocumentEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.document_edge(true, true, window, cx);
    }

    pub(super) fn select_page_up(
        &mut self,
        _: &SelectPageUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page(false, true, window, cx);
    }

    pub(super) fn select_page_down(
        &mut self,
        _: &SelectPageDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page(true, true, window, cx);
    }

    pub(super) fn select_all(
        &mut self,
        _: &SelectAll,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        let selection = Selection {
            anchor: self.text_start(),
            head: self.text_end(),
            upstream: false,
        };
        self.select(selection, window, cx);
    }

    pub fn select_all_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select_all(&SelectAll, window, cx);
    }
}

pub(super) fn previous_grapheme(text: &str, offset: usize) -> usize {
    text[..offset]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(index, _)| index)
}

pub(super) fn next_grapheme(text: &str, offset: usize) -> usize {
    text[offset..]
        .graphemes(true)
        .next()
        .map_or(offset, |grapheme| offset + grapheme.len())
}

fn previous_word(text: &str, offset: usize) -> usize {
    text[..offset]
        .split_word_bound_indices()
        .rev()
        .find(|(_, word)| !word.trim().is_empty())
        .map_or(0, |(index, _)| index)
}

fn next_word(text: &str, offset: usize) -> usize {
    let mut words = text[offset..].split_word_bound_indices().peekable();
    let Some((_, first)) = words.next() else {
        return offset;
    };
    let mut end = offset + first.len();
    while let Some((index, word)) = words.peek() {
        if word.trim().is_empty() {
            end = offset + index + word.len();
            words.next();
        } else {
            break;
        }
    }
    end
}

/// The word around an offset, for double-click.
pub(super) fn word_at(text: &str, offset: usize) -> (usize, usize) {
    for (index, word) in text.split_word_bound_indices() {
        let end = index + word.len();
        if offset < end || end == text.len() {
            return (index, end);
        }
    }
    (offset, offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_motion() {
        let text = "hello world  again";
        assert_eq!(next_word(text, 0), 6);
        assert_eq!(next_word(text, 6), 13);
        assert_eq!(previous_word(text, 13), 6);
        assert_eq!(previous_word(text, 6), 0);
        assert_eq!(word_at(text, 2), (0, 5));
        assert_eq!(next_grapheme("👍🏽x", 0), "👍🏽".len());
        assert_eq!(previous_grapheme("中文", 6), 3);
    }
}
