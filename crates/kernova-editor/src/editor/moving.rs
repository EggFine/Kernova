//! Moving text: paragraphs up or down past their neighbours, and what is
//! selected to where it is dragged. While changes are tracked, paragraphs
//! that are moved whole are marked as moved.

use super::{EditKind, Editor, Selection, clipboard::as_shown, input::past_deleted};
use crate::actions::{MoveParagraphsDown, MoveParagraphsUp};
use gpui_kit::{Context, Pixels, Point, Window};
use kernova_document::{
    Block, BlockId, CellRef, Document, EditError, Paragraph, Position, Range, StoryId, Tx, View,
};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::ops;

fn cell_of(block: &Block) -> Option<CellRef> {
    block.as_paragraph()?.cell
}

/// Whether anything is left of a paragraph once what was taken out is gone.
fn is_left(doc: &Document, block: &Block) -> bool {
    let is_gone = |paragraph: &Paragraph| {
        paragraph.mark_deleted().is_some() && paragraph.shows_nothing(View::Final)
    };
    doc.shows(block.id, View::Final) && !block.as_paragraph().is_some_and(is_gone)
}

/// The blocks that go together with one: its table or, `in_cell`, only the
/// paragraphs that are one with it since the marks between them were taken
/// out.
fn whole(doc: &Document, blocks: &[Block], index: usize, in_cell: bool) -> ops::Range<usize> {
    let table = |index: usize| cell_of(&blocks[index]).map(|cell| cell.table);
    let own = table(index).filter(|_| !in_cell);
    let is_with = |first: usize| match own {
        Some(own) => table(first) == Some(own) && table(first + 1) == Some(own),
        None => {
            cell_of(&blocks[first]) == cell_of(&blocks[first + 1])
                && doc.runs_on(blocks[first].id, View::Final)
        }
    };
    let mut range = index..index + 1;
    while range.start > 0 && is_with(range.start - 1) {
        range.start -= 1;
    }
    while range.end < blocks.len() && is_with(range.end - 1) {
        range.end += 1;
    }
    range
}

/// Moves blocks of a story to after another, and says where the selection in
/// them is then. While that is tracked, new ones are put in there.
fn move_blocks(
    tx: &mut Tx<'_>,
    selection: Selection,
    moved: &[BlockId],
    after: Option<BlockId>,
) -> Result<Selection, EditError> {
    let (Some(first), Some(last)) = (moved.first(), moved.last()) else {
        return Ok(selection);
    };
    let story = tx.doc().story_of(*first).unwrap_or(StoryId::BODY);
    let ids = |doc: &Document| -> Vec<BlockId> {
        let blocks = doc.story(story).unwrap_or_default();
        blocks.iter().map(|block| block.id).collect()
    };
    let old: HashSet<BlockId> = ids(tx.doc()).into_iter().collect();
    let left: Vec<BlockId> = (moved.iter().copied())
        .filter(|id| {
            tx.doc()
                .block(*id)
                .is_some_and(|block| is_left(tx.doc(), block))
        })
        .collect();
    let place = |at: Position| {
        let index = left.iter().position(|id| *id == at.block)?;
        let shown = tx.doc().paragraph(at.block)?.shown(View::Final);
        Some((index, shown.shown_offset(at.offset)))
    };
    let places = [selection.anchor, selection.head].map(place);
    tx.move_blocks(*first, *last, after)?;
    let new = ids(tx.doc()).into_iter().filter(|id| !old.contains(id));
    let new: Vec<BlockId> = new.collect();
    let last = new.last().unwrap_or(last);
    // Where the selection ended before what came after them, it does again.
    let next = {
        let blocks = tx.doc().story(story).unwrap_or_default();
        let index = blocks.iter().position(|block| block.id == *last);
        let pair = index.and_then(|index| blocks.get(index..index + 2));
        let next = pair.filter(|pair| cell_of(&pair[0]) == cell_of(&pair[1]));
        next.map(|pair| Position::new(pair[1].id, 0))
    };
    let after = next.unwrap_or_else(|| {
        let len = tx.doc().paragraph(*last).map_or(0, Paragraph::len);
        Position::new(*last, len)
    });
    let is_moved = |at: Position| moved.contains(&at.block);
    let place = |at: Position, place: Option<(usize, usize)>| match (new.is_empty(), place) {
        _ if !is_moved(at) => after,
        (true, _) => at,
        (false, Some((index, offset))) => {
            let block = new[index.min(new.len() - 1)];
            let len = tx.doc().paragraph(block).map_or(0, Paragraph::len);
            Position::new(block, offset.min(len))
        }
        (false, None) => after,
    };
    Ok(Selection {
        anchor: place(selection.anchor, places[0]),
        head: place(selection.head, places[1]),
        upstream: false,
    })
}

impl Editor {
    pub(super) fn move_paragraphs_up(
        &mut self,
        _: &MoveParagraphsUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_paragraphs(false, window, cx);
    }

    pub(super) fn move_paragraphs_down(
        &mut self,
        _: &MoveParagraphsDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_paragraphs(true, window, cx);
    }

    /// Moves the paragraphs the selection is on past the one before or after
    /// them. A table is passed whole, and those in a cell stay in it.
    fn move_paragraphs(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        let Some((moved, after)) = self.past_neighbour(down) else {
            return;
        };
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            move_blocks(tx, selection, &moved, after)
        });
    }

    /// The paragraphs the selection is on, and what they come after once
    /// they are past their neighbour. None if they have none.
    fn past_neighbour(&self, down: bool) -> Option<(Vec<BlockId>, Option<BlockId>)> {
        let doc = &self.doc;
        let story = self.story();
        let blocks = doc.story(story)?;
        let (start, end) = self.ordered_selection();
        let (_, first) = doc.place_in_story(start.block)?;
        let (_, mut last) = doc.place_in_story(end.block)?;
        // A selection to the start of a paragraph has nothing of it.
        if end.offset == 0 && last > first && cell_of(&blocks[last]) == cell_of(&blocks[last - 1]) {
            last -= 1;
        }
        let cell = cell_of(&blocks[first]);
        let in_cell = cell.is_some() && cell == cell_of(&blocks[last]);
        if !in_cell && self.crosses_cells(start, end) {
            return None;
        }
        let of_story = |index: &usize| !in_cell || cell_of(&blocks[*index]) == cell;
        let moved = whole(doc, blocks, first, in_cell).start..whole(doc, blocks, last, in_cell).end;
        let is_neighbour = |index: &usize| is_left(doc, &blocks[*index]);
        let after = match down {
            true => {
                let mut below = (moved.end..blocks.len()).take_while(of_story);
                let next = below.find(is_neighbour)?;
                whole(doc, blocks, next, in_cell).end.checked_sub(1)
            }
            false => {
                let mut above = (0..moved.start).rev().take_while(of_story);
                let next = above.find(is_neighbour)?;
                whole(doc, blocks, next, in_cell).start.checked_sub(1)
            }
        };
        let after = after.map_or(story.start(), |after| Some(blocks[after].id));
        Some((blocks[moved].iter().map(|block| block.id).collect(), after))
    }

    /// Whether a point in the window is on selected text that can be dragged
    /// from there.
    pub(super) fn is_on_selected(&self, at: Point<Pixels>) -> bool {
        if self.selection.is_collapsed()
            || self.painter.is_some()
            || self.shows_original()
            || !self.viewport.contains(&at)
        {
            return false;
        }
        let (start, end) = self.ordered_selection();
        if self.crosses_cells(start, end) {
            return false;
        }
        let (Some(layout), Some(text)) = (self.layout.as_ref(), self.text_view()) else {
            return false;
        };
        let (page, at) = self.on_page(layout, self.to_content(at));
        let rects = text.range_rects(start, end, page..page + 1);
        rects.iter().any(|(_, rect)| rect.contains(&at))
    }

    /// Whole paragraphs, if that is what is selected: where they start and
    /// end among the blocks of the story. It counts whether or not the last
    /// one's end is selected too, as after a triple click.
    fn whole_paragraphs(&self) -> Option<ops::Range<usize>> {
        let (start, end) = self.ordered_selection();
        let blocks = self.doc.story(self.story())?;
        let (_, first) = self.doc.place_in_story(start.block)?;
        let (_, last) = self.doc.place_in_story(end.block)?;
        let len = self.doc.paragraph(end.block)?.len();
        let last = match end.offset {
            0 if last > first => last - 1,
            offset if offset == len => last,
            _ => return None,
        };
        let is_free = start.offset == 0 && cell_of(&blocks[first]).is_none();
        (is_free && cell_of(&blocks[last]).is_none()).then_some(first..last + 1)
    }

    /// What whole paragraphs come after if they are dropped at a position,
    /// if that is between two paragraphs. None if it is in one's text.
    fn between_paragraphs(&self, to: Position) -> Option<Option<BlockId>> {
        let story = self.story();
        let blocks = self.doc.story(story)?;
        let (_, index) = self.doc.place_in_story(to.block)?;
        let len = self.doc.paragraph(to.block)?.len();
        if cell_of(&blocks[index]).is_some() {
            return None;
        }
        let own = whole(&self.doc, blocks, index, false);
        let after = match to.offset {
            0 if own.start == index => index.checked_sub(1),
            offset if offset == len && own.end == index + 1 => Some(index),
            _ => return None,
        };
        Some(after.map_or(story.start(), |after| Some(blocks[after].id)))
    }

    /// Moves what is selected to a position, or puts a copy of it there, and
    /// selects it there.
    pub(super) fn drop_selected(
        &mut self,
        to: Position,
        copies: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (start, end) = self.ordered_selection();
        let order = |a: Position, b: Position| self.doc.compare(a, b).unwrap_or(Ordering::Equal);
        let is_within =
            order(start, to) != Ordering::Greater && order(to, end) != Ordering::Greater;
        if is_within && !copies {
            return;
        }
        let blocks = self.doc.story(self.story()).unwrap_or_default();
        let paragraphs = self.whole_paragraphs();
        let between = self.between_paragraphs(to);
        if let Some((paragraphs, after)) = paragraphs.clone().zip(between) {
            let moved: Vec<BlockId> = blocks[paragraphs].iter().map(|block| block.id).collect();
            if !copies {
                self.edit(EditKind::Other, window, cx, |tx, selection| {
                    move_blocks(tx, selection, &moved, after)
                });
                return;
            }
        }
        // Whole paragraphs are copied up to the end of the last one's text.
        let last = paragraphs
            .as_ref()
            .map(|paragraphs| &blocks[paragraphs.end - 1]);
        let last = last.and_then(|last| Some(Position::new(last.id, last.as_paragraph()?.len())));
        let text = Range::new(start, last.unwrap_or(end));
        let Ok(fragment) = self.doc.copy_fragment(text) else {
            return;
        };
        let fragment = as_shown(fragment, self.markup().view().unwrap_or(View::Final));
        let has_cells = fragment.iter().any(|paragraph| paragraph.cell.is_some());
        if let Some(after) = between.filter(|_| paragraphs.is_some() && !has_cells) {
            self.edit(EditKind::Other, window, cx, |tx, _| {
                let new = tx.insert_paragraphs(after, fragment)?;
                let (Some(first), Some(last)) = (new.first(), new.last()) else {
                    return Ok(Selection::collapsed(to));
                };
                let len = tx.doc().paragraph(*last).map_or(0, Paragraph::len);
                let range = Range::new(Position::new(*first, 0), Position::new(*last, len));
                Ok(Selection::from_range(range))
            });
            return;
        }
        let comments = self.doc.copy_comments(&fragment);
        // Whole paragraphs go with the marks that end them.
        let next = paragraphs.and_then(|paragraphs| blocks.get(paragraphs.end));
        let next = next.filter(|next| cell_of(next).is_none());
        let end = next.map_or(end, |next| Position::new(next.id, 0));
        let taken = Range::new(start, end);
        let goes_back = order(to, start) == Ordering::Less;
        self.edit(EditKind::Other, window, cx, |tx, _| {
            if copies || goes_back {
                if !copies {
                    tx.delete(taken)?;
                }
                let to = past_deleted(tx, to);
                let end = tx.insert_fragment_with_comments(to, fragment, comments)?;
                return Ok(Selection::from_range(Range::new(to, end)));
            }
            let end = tx.insert_fragment_with_comments(to, fragment, comments)?;
            // What is after a position in its paragraph stays the same when
            // text before it goes.
            let len = |tx: &Tx<'_>, block| tx.doc().paragraph(block).map(Paragraph::len);
            let rest = [to, end].map(|at| {
                let len = len(tx, at.block).unwrap_or(at.offset);
                (at.block, len - at.offset)
            });
            let at = tx.delete(taken)?;
            let [start, end] = rest.map(|(block, rest)| {
                let (block, len) = match len(tx, block) {
                    Some(len) => (block, len),
                    None => (at.block, len(tx, at.block).unwrap_or(rest)),
                };
                Position::new(block, len.saturating_sub(rest))
            });
            Ok(Selection::from_range(Range::new(start, end)))
        });
    }
}
