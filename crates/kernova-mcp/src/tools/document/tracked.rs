//! Tracked changes, as the tools take them: they see a document as it is
//! once all of them are accepted, so what was taken out is not read, found
//! or sent along. Paragraphs keep their ids in it. An edit is made to the
//! document with all that is in it, where this finds the places again.

use kernova_document::{Block, BlockId, Document, Position, Range, Shown, View};
use std::borrow::Cow;
use std::ops::Range as Bytes;

/// The document as the tools see it, with the same selected; `None` where
/// nothing is tracked.
pub(super) fn as_read(doc: &Document, selection: Range) -> Option<(Document, Range)> {
    if !doc.has_tracked_changes() {
        return None;
    }
    let seen = doc.shown(View::Final);
    let at = |position| seen_at(doc, &seen, position);
    let selection = Range::new(at(selection.start), at(selection.end));
    Some((seen, selection))
}

/// The same for an answer about what an edit has just changed.
pub(super) fn seen(doc: &Document) -> Cow<'_, Document> {
    match doc.has_tracked_changes() {
        true => Cow::Owned(doc.shown(View::Final)),
        false => Cow::Borrowed(doc),
    }
}

/// Where a position is in the document as the tools see it. One in what was
/// taken out is where that was.
fn seen_at(doc: &Document, seen: &Document, at: Position) -> Position {
    let Some((story, place)) = doc.place_in_story(at.block) else {
        return seen.start();
    };
    let blocks = doc.story(story).unwrap_or_default();
    let is_seen = |block: &&Block| seen.paragraph(block.id).is_some();
    // A paragraph that others run on in has their text too.
    let shown = blocks[place].as_paragraph().map(|p| p.shown(View::Final));
    let mut offset = shown.map_or(0, |shown| shown.shown_offset(at.offset));
    let mut whole = blocks[..=place].iter().rev().peekable();
    while let Some(block) = whole.next() {
        if is_seen(&block) {
            return Position::new(block.id, offset);
        }
        match whole.peek() {
            Some(before) if doc.runs_on(before.id, View::Final) => {
                let before = before.as_paragraph().map(|p| p.shown(View::Final));
                offset += before.map_or(0, |shown| shown.paragraph.len());
            }
            _ => break,
        }
    }
    let after = blocks[place..].iter().find(is_seen);
    let before = blocks[..place].iter().rev().find(is_seen);
    match (after, before) {
        (Some(block), _) => Position::new(block.id, 0),
        (None, Some(block)) => {
            let len = seen.paragraph(block.id).map_or(0, |p| p.len());
            Position::new(block.id, len)
        }
        (None, None) => seen.start(),
    }
}

/// The paragraphs that the tools see as the one `id` is, each as they do.
fn parts(doc: &Document, id: BlockId) -> Vec<(BlockId, Shown)> {
    let Some((story, place)) = doc.place_in_story(id) else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    for block in &doc.story(story).unwrap_or_default()[place..] {
        let Some(paragraph) = block.as_paragraph() else {
            break;
        };
        parts.push((block.id, paragraph.shown(View::Final)));
        if !doc.runs_on(block.id, View::Final) {
            break;
        }
    }
    parts
}

/// Where a stretch of a paragraph's text, as the tools see it, is in the
/// document: in several pieces if something was taken out in between.
pub(super) fn whole(doc: &Document, id: BlockId, seen: Bytes<usize>) -> Vec<Range> {
    let mut pieces = Vec::new();
    let mut start = 0;
    for (id, shown) in parts(doc, id) {
        let end = start + shown.paragraph.len();
        let here = seen.start.clamp(start, end) - start..seen.end.clamp(start, end) - start;
        let here = shown.pieces_of(here).into_iter();
        let at = |offset| Position::new(id, offset);
        pieces.extend(here.map(|piece| Range::new(at(piece.start), at(piece.end))));
        start = end;
    }
    pieces
}

/// Where an offset in a paragraph's text, as the tools see it, is in the
/// document.
pub(super) fn whole_position(doc: &Document, id: BlockId, seen: usize) -> Position {
    let mut offset = seen;
    for (id, shown) in parts(doc, id) {
        let len = shown.paragraph.len();
        if offset <= len {
            return Position::new(id, shown.offset_of(offset));
        }
        offset -= len;
    }
    Position::new(id, seen)
}

/// The stretch from the first character to the last of one that the tools
/// see, with what was taken out in between.
pub(super) fn whole_range(doc: &Document, id: BlockId, seen: Bytes<usize>) -> Range {
    let pieces = whole(doc, id, seen.clone());
    match (pieces.first(), pieces.last()) {
        (Some(first), Some(last)) => Range::new(first.start, last.end),
        _ => Range::collapsed(whole_position(doc, id, seen.start)),
    }
}
