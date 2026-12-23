//! What tracked changes there are, how the text looks with or without them,
//! and accepting and rejecting them.

use crate::diff::format_step;
use crate::step::{Setting, Step, format_of};
use crate::tx::cell_of;
use crate::{
    Attribute, Author, Block, BlockId, Document, EditError, LineId, MoveId, Origin, Paragraph,
    ParagraphAttribute, ParagraphFormat, Position, Range, RunProps, Stamp, StyleId, StyleKind,
    TableDef, TableId, TableRow, TrackedEdit, Tx,
};
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops;

/// What to show of text with tracked changes, apart from all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    /// As if every change was accepted.
    Final,
    /// As if every change was rejected.
    Original,
}

/// A paragraph as a [`View`] shows it, without marks of tracked changes, and
/// where what is left of its text is.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub paragraph: Paragraph,
    /// The stretches of the whole text that are left out, in order.
    hidden: Vec<ops::Range<usize>>,
}

impl Shown {
    /// Where an offset in the whole text is in what is shown. One in text
    /// that is left out is where that was.
    pub fn shown_offset(&self, offset: usize) -> usize {
        let before = self.hidden.iter().take_while(|gone| gone.start < offset);
        let gone: usize = before.map(|gone| gone.end.min(offset) - gone.start).sum();
        offset - gone
    }

    /// Where an offset in what is shown is in the whole text: right after
    /// the character before it.
    pub fn offset_of(&self, shown: usize) -> usize {
        let mut offset = shown;
        for gone in &self.hidden {
            if gone.start >= offset {
                break;
            }
            offset += gone.len();
        }
        offset
    }

    /// The stretches of the whole text that a stretch of what is shown is
    /// made of.
    pub fn pieces_of(&self, shown: ops::Range<usize>) -> Vec<ops::Range<usize>> {
        if shown.is_empty() {
            return Vec::new();
        }
        let end = self.offset_of(shown.end);
        let mut start = self.offset_of(shown.start);
        let mut pieces = Vec::new();
        for gone in &self.hidden {
            if gone.start < start || gone.start >= end {
                continue;
            }
            if gone.start > start {
                pieces.push(start..gone.start);
            }
            start = gone.end;
        }
        pieces.push(start..end);
        pieces
    }
}

/// What a tracked change did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TrackedKind {
    /// Text, or marks that end paragraphs, was taken out. It is still there.
    Deleted,
    /// The same, but it is put in elsewhere, in the change with the same
    /// [`TrackedChange::moved`].
    MovedAway,
    /// Text, or marks that end paragraphs, was put in.
    Inserted,
    /// The same, but it is taken out elsewhere.
    MovedHere,
    /// Text was formatted anew.
    Formatted,
    /// A paragraph was: its style, settings or list.
    ParagraphFormatted,
}

/// A tracked change, as it stands in the text: what one author did of one
/// kind without a gap.
///
/// It is found, not kept, so it holds until the next edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackedChange {
    pub kind: TrackedKind,
    /// Who made it, and when they began.
    pub by: Stamp,
    /// What the two ends of something that was moved have in common. An end
    /// of which the other is gone is not said to be moved.
    pub moved: Option<MoveId>,
    /// The text it is on. The mark that ends a paragraph belongs to it if it
    /// goes on in the next one, or if it reaches the end of one that nothing
    /// follows, as in a table's cell.
    pub range: Range,
}

/// The part of a [`TrackedChange`] in one paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackedRange {
    pub kind: TrackedKind,
    pub by: Stamp,
    /// Set if it was moved, though the other end may be gone.
    pub moved: Option<MoveId>,
    /// The text it is on: none if it is only on the mark that ends the
    /// paragraph.
    pub range: ops::Range<usize>,
    /// Whether it is on the mark that ends the paragraph.
    pub mark: bool,
}

impl TrackedRange {
    /// Whether what is next to it belongs to it if someone did it.
    fn goes_on(&self, by: &Stamp, moved: Option<MoveId>) -> bool {
        self.by.author == by.author && self.moved == moved
    }
}

impl RunProps {
    fn is_shown(&self, view: View) -> bool {
        match view {
            View::Final => self.deleted().is_none(),
            View::Original => self.inserted().is_none(),
        }
    }

    /// Without the marks of tracked changes, formatted as it is or was.
    fn shown(&self, view: View) -> RunProps {
        let mut props = match self.formatted().filter(|_| view == View::Original) {
            Some(was) => self.formatted_as(&was.props),
            None => self.clone(),
        };
        props.tracked = Default::default();
        props
    }
}

impl Paragraph {
    /// The paragraph as a view shows it. Whether it goes on in the next one
    /// there, [`Document::runs_on`] says.
    pub fn shown(&self, view: View) -> Shown {
        let mut paragraph = *format_of(self);
        paragraph.tracked = Default::default();
        if let Some(was) = self.formatted().filter(|_| view == View::Original) {
            was.format.clone().put(&mut paragraph);
        }
        let mut hidden: Vec<ops::Range<usize>> = Vec::new();
        let mut start = 0;
        for run in &self.runs {
            let end = start + run.text.len();
            if run.props.is_shown(view) {
                paragraph.push(crate::Run {
                    text: run.text.clone(),
                    props: run.props.shown(view),
                });
            } else {
                match hidden.last_mut() {
                    Some(last) if last.end == start => last.end = end,
                    _ => hidden.push(start..end),
                }
            }
            start = end;
        }
        Shown { paragraph, hidden }
    }

    /// Whether a view shows none of its text.
    pub fn shows_nothing(&self, view: View) -> bool {
        self.shows_nothing_in(0..self.len(), view)
    }

    /// Whether a view shows none of a stretch of its text.
    pub(crate) fn shows_nothing_in(&self, range: ops::Range<usize>, view: View) -> bool {
        let mut start = 0;
        let mut runs = self.runs.iter().filter(|run| {
            let text = start..start + run.text.len();
            start = text.end;
            text.start.max(range.start) < text.end.min(range.end)
        });
        !runs.any(|run| run.props.is_shown(view))
    }

    /// The tracked changes of the paragraph, in the order they start in, for
    /// [`Document::tracked_changes_in`]. For one who keeps that.
    pub fn tracked_ranges(&self) -> Vec<TrackedRange> {
        if !self.has_tracked() {
            return Vec::new();
        }
        let len = self.len();
        let mut all: Vec<TrackedRange> = Vec::new();
        type Finds = fn(&RunProps) -> Option<(&Stamp, Option<MoveId>)>;
        fn of_edit(edit: &TrackedEdit) -> (&Stamp, Option<MoveId>) {
            (&edit.by, edit.moved)
        }
        let edits: [(TrackedKind, Finds, Option<&TrackedEdit>); 3] = [
            (
                TrackedKind::Deleted,
                |props| props.deleted().map(of_edit),
                self.mark_deleted(),
            ),
            (
                TrackedKind::Inserted,
                |props| props.inserted().map(of_edit),
                self.mark_inserted(),
            ),
            (
                TrackedKind::Formatted,
                |props| Some((&props.formatted()?.by, None)),
                None,
            ),
        ];
        for (kind, of, mark) in edits {
            let first = all.len();
            let mut start = 0;
            for run in &self.runs {
                let end = start + run.text.len();
                if let Some((by, moved)) = of(&run.props) {
                    let last = all[first..].last_mut();
                    match last.filter(|last| last.goes_on(by, moved) && last.range.end == start) {
                        Some(last) => last.range.end = end,
                        None => all.push(TrackedRange {
                            kind,
                            by: by.clone(),
                            moved,
                            range: start..end,
                            mark: false,
                        }),
                    }
                }
                start = end;
            }
            let Some(edit) = mark else { continue };
            let last = all[first..].last_mut();
            match last.filter(|last| last.goes_on(&edit.by, edit.moved) && last.range.end == len) {
                Some(last) => last.mark = true,
                None => all.push(TrackedRange {
                    kind,
                    by: edit.by.clone(),
                    moved: edit.moved,
                    range: len..len,
                    mark: true,
                }),
            }
        }
        if let Some(was) = self.formatted() {
            all.push(TrackedRange {
                kind: TrackedKind::ParagraphFormatted,
                by: was.by.clone(),
                moved: None,
                range: 0..len,
                mark: false,
            });
        }
        all.sort_by_key(|change| (change.range.start, change.kind));
        all
    }
}

/// Whether formatting a paragraph anew came of cutting it from the one
/// before, by putting in the mark between them. Accepting or rejecting that
/// does the same with it, so it is no change of its own.
fn came_of_cut(first: &Paragraph, second: &Paragraph) -> bool {
    match (first.mark_inserted(), second.formatted()) {
        (Some(cut), Some(was)) => cut.by == was.by,
        _ => false,
    }
}

impl Document {
    /// The paragraph after one that it would be joined to if the mark between
    /// them went: the next, unless it is in another cell of a table.
    pub(crate) fn joinable_after(&self, id: BlockId) -> Option<BlockId> {
        let place = self.place_of(id)?;
        let cell = |place: usize| Some(self.all_blocks().get(place)?.as_paragraph()?.cell);
        let is_with = cell(place)? == cell(place + 1)?;
        is_with.then(|| self.all_blocks()[place + 1].id)
    }

    /// Whether a view shows a block. The paragraphs of a table's row are gone
    /// with the row.
    pub fn shows(&self, id: BlockId, view: View) -> bool {
        let cell = self.paragraph(id).and_then(|paragraph| paragraph.cell);
        let Some(cell) = cell else { return true };
        let table = self.table(cell.table);
        let mut rows = table.into_iter().flat_map(|table| &table.rows);
        let row = rows.find(|row| row.id == cell.row);
        row.is_none_or(|row| row.is_shown(view))
    }

    /// Whether anything is left of a block once what was taken out is gone:
    /// not of a paragraph without its text and the mark that ends it.
    pub(crate) fn is_left(&self, block: &Block) -> bool {
        self.shows(block.id, View::Final)
            && block.as_paragraph().is_none_or(|paragraph| {
                paragraph.mark_deleted().is_none() || !paragraph.shows_nothing(View::Final)
            })
    }

    /// The place of a block, with those of the rows next to it in its table
    /// that were taken out.
    pub(crate) fn with_hidden_rows(&self, place: usize) -> ops::Range<usize> {
        let blocks = self.all_blocks();
        let table = |block: &Block| cell_of(block).map(|cell| cell.table);
        let own = table(&blocks[place]);
        let is_hidden = |block: &&Block| {
            own.is_some() && table(block) == own && !self.shows(block.id, View::Final)
        };
        let before = blocks[..place].iter().rev().take_while(is_hidden).count();
        let after = blocks[place + 1..].iter().take_while(is_hidden).count();
        place - before..place + 1 + after
    }

    /// The paragraph after one that it would be joined to in a view if the
    /// mark between them went: there may be a table between them that is not
    /// shown.
    pub(crate) fn next_shown(&self, id: BlockId, view: View) -> Option<BlockId> {
        let blocks = &self.all_blocks()[self.place_of(id)?..];
        let cell = blocks[0].as_paragraph()?.cell;
        let mut after = blocks[1..].iter().take_while(|block| !block.is_boundary());
        let next = after.find(|block| self.shows(block.id, view))?;
        (cell_of(next) == cell).then_some(next.id)
    }

    /// The block before another in its story that a view shows.
    pub(crate) fn before_shown(&self, id: BlockId, view: View) -> Option<BlockId> {
        self.before_that(id, |block| self.shows(block.id, view))
    }

    /// The block before another in its story of which anything is left once
    /// what was taken out is gone.
    pub(crate) fn before_left(&self, id: BlockId) -> Option<BlockId> {
        self.before_that(id, |block| self.is_left(block))
    }

    fn before_that(&self, id: BlockId, is_it: impl Fn(&Block) -> bool) -> Option<BlockId> {
        let before = self.all_blocks()[..self.place_of(id)?].iter().rev();
        let mut before = before.take_while(|block| !block.is_boundary());
        before.find(|block| is_it(block)).map(|block| block.id)
    }

    /// Whether a paragraph goes on in the next one shown in a view, as the
    /// mark that ends it was taken out, or not put in yet. So it does if
    /// nothing is left of the next one and nothing follows that.
    pub fn runs_on(&self, id: BlockId, view: View) -> bool {
        let is_mark_gone = |paragraph: &Paragraph| match view {
            View::Final => paragraph.mark_deleted().is_some(),
            View::Original => paragraph.mark_inserted().is_some(),
        };
        let next = self.next_shown(id, view);
        let Some((first, (next, second))) = self
            .paragraph(id)
            .zip(next.and_then(|next| Some((next, self.paragraph(next)?))))
        else {
            return false;
        };
        is_mark_gone(first)
            || is_mark_gone(second)
                && second.shows_nothing(view)
                && self.next_shown(next, view).is_none()
    }

    /// The position after what was taken out right after another and is
    /// still there. What replaces that goes there, as in Word, and there the
    /// cursor goes once the Delete key took something out.
    pub fn after_deleted(&self, at: Position) -> Position {
        let mut at = at;
        while let Some(paragraph) = self.paragraph(at.block) {
            let mut start = 0;
            for run in &paragraph.runs {
                let end = start + run.text.len();
                if (start..end).contains(&at.offset) && run.props.deleted().is_some() {
                    at.offset = end;
                }
                start = end;
            }
            let goes_on = at.offset == start && paragraph.mark_deleted().is_some();
            match self.next_shown(at.block, View::Final).filter(|_| goes_on) {
                Some(next) => at = Position::new(next, 0),
                None => break,
            }
        }
        at
    }

    /// Whether anything in the document is a tracked change.
    pub fn has_tracked_changes(&self) -> bool {
        self.tables_with_tracked().next().is_some()
            || self
                .all_paragraphs()
                .any(|(_, paragraph)| paragraph.has_tracked())
    }

    /// The tables in the text with rows that were put in or taken out. One
    /// that is gone from the text is kept, but does not count.
    fn tables_with_tracked(&self) -> impl Iterator<Item = TableId> {
        let has_tracked = |table: &TableDef| table.rows.iter().any(|row| !row.tracked.is_empty());
        let tables = self.tables().iter();
        let tables = tables.filter(move |(_, table)| has_tracked(table));
        let ids = tables.map(|(id, _)| *id);
        ids.filter(|id| self.table_places(*id).is_some())
    }

    /// The document as a view shows it, without tracked changes. Where a
    /// paragraph [runs on](Self::runs_on) in the next, the two are one.
    pub fn shown(&self, view: View) -> Document {
        let mut doc = self.clone();
        if doc.has_tracked_changes() {
            let resolved = doc.edit(Origin::User, |tx| match view {
                View::Final => tx.accept_all(),
                View::Original => tx.reject_all(),
            });
            debug_assert!(resolved.is_ok(), "{:?}", resolved.err());
        }
        doc
    }

    /// The tracked changes, those of the body first and then those of each
    /// story, in the order they start in.
    pub fn tracked_changes(&self) -> Vec<TrackedChange> {
        let tracked = self.all_paragraphs();
        let tracked = tracked.filter(|(_, paragraph)| paragraph.has_tracked());
        self.tracked_changes_in(
            tracked.map(|(block, paragraph)| (block, paragraph.tracked_ranges())),
        )
    }

    /// The tracked changes, from those of each paragraph, as
    /// [`Paragraph::tracked_ranges`] says them. For one who keeps that, of
    /// every paragraph.
    pub fn tracked_changes_in<R: AsRef<[TrackedRange]>>(
        &self,
        paragraphs: impl IntoIterator<Item = (BlockId, R)>,
    ) -> Vec<TrackedChange> {
        let mut parts: Vec<Part> = Vec::new();
        for (block, ranges) in paragraphs {
            let Some(place) = self.place_of(block) else {
                continue;
            };
            for tracked in ranges.as_ref() {
                if tracked.kind == TrackedKind::ParagraphFormatted && self.is_of_cut(block) {
                    continue;
                }
                parts.push(Part {
                    kind: tracked.kind,
                    by: tracked.by.clone(),
                    moved: tracked.moved,
                    start: (place, tracked.range.start),
                    end: match tracked.mark {
                        true => (place + 1, 0),
                        false => (place, tracked.range.end),
                    },
                });
            }
        }
        let rows = self.tables_with_tracked();
        for (row, [start, end]) in rows.flat_map(|id| self.row_places(id)) {
            let edits = [
                (TrackedKind::Deleted, row.deleted()),
                (TrackedKind::Inserted, row.inserted()),
            ];
            parts.extend(edits.into_iter().filter_map(|(kind, edit)| {
                Some(Part {
                    kind,
                    by: edit?.by.clone(),
                    moved: None,
                    start,
                    end: (end.0 + 1, 0),
                })
            }));
        }
        // Something was moved if both ends of that are there.
        let ends = |kind: TrackedKind| -> HashSet<MoveId> {
            let ends = parts.iter().filter(|part| part.kind == kind);
            ends.filter_map(|part| part.moved).collect()
        };
        let (from, to) = (ends(TrackedKind::Deleted), ends(TrackedKind::Inserted));
        for part in &mut parts {
            part.moved = part.moved.filter(|id| from.contains(id) && to.contains(id));
            part.kind = match part.kind {
                TrackedKind::Deleted if part.moved.is_some() => TrackedKind::MovedAway,
                TrackedKind::Inserted if part.moved.is_some() => TrackedKind::MovedHere,
                kind => kind,
            };
        }
        // What starts first and, of that, what goes further.
        parts.sort_by_key(|part| (part.start, part.kind, std::cmp::Reverse(part.end)));

        // Those of one kind and author that touch are one.
        let mut whole: Vec<Part> = Vec::new();
        let mut last_of: HashMap<(TrackedKind, Option<MoveId>, Author), usize> = HashMap::new();
        for part in parts {
            let key = (part.kind, part.moved, part.by.author.clone());
            let last = last_of.get(&key).map(|index| &mut whole[*index]);
            match last.filter(|last| part.start <= last.end) {
                Some(last) => last.end = last.end.max(part.end),
                None => {
                    last_of.insert(key, whole.len());
                    whole.push(part);
                }
            }
        }
        whole.into_iter().map(|part| self.change_of(part)).collect()
    }

    /// The rows of a table, each with where it starts and ends: the place of
    /// its first paragraph and an offset there, and that of its last. One
    /// that merged cells of others cover has none, and is at the end of the
    /// one before.
    fn row_places(&self, id: TableId) -> Vec<(&TableRow, [(usize, usize); 2])> {
        let Some((table, places)) = self.table(id).zip(self.table_places(id)) else {
            return Vec::new();
        };
        let mut next = places.start;
        let rows = table.rows.iter().map(|row| {
            let first = next;
            let in_row = |block: &Block| cell_of(block).is_some_and(|cell| cell.row == row.id);
            while next < places.end && in_row(&self.all_blocks()[next]) {
                next += 1;
            }
            let last = next.saturating_sub(1).max(places.start);
            let end = (last, self.len_at(last));
            let start = if next > first { (first, 0) } else { end };
            (row, [start, end])
        });
        rows.collect()
    }

    /// The rows of tables that are all in a range.
    fn rows_in(&self, start: (usize, usize), end: (usize, usize)) -> Vec<(TableId, Vec<LineId>)> {
        let mut tables: Vec<TableId> = Vec::new();
        for cell in self.all_blocks()[start.0..=end.0]
            .iter()
            .filter_map(cell_of)
        {
            if !tables.contains(&cell.table) {
                tables.push(cell.table);
            }
        }
        let rows = tables.into_iter().map(|table| {
            let rows = self.row_places(table).into_iter();
            let rows = rows.filter(|(_, places)| start <= places[0] && places[1] <= end);
            (table, rows.map(|(row, _)| row.id).collect())
        });
        rows.collect()
    }

    /// The length of the text of the block at a place.
    fn len_at(&self, place: usize) -> usize {
        let paragraph = self.all_blocks()[place].as_paragraph();
        paragraph.map_or(0, Paragraph::len)
    }

    fn change_of(&self, part: Part) -> TrackedChange {
        let at =
            |(place, offset): (usize, usize)| Position::new(self.all_blocks()[place].id, offset);
        let start = at(part.start);
        // One that ends with a paragraph goes on to the next, if that would
        // be joined to it.
        let end = match part.end {
            (place, 0) if place > part.start.0 => {
                let last = self.all_blocks()[place - 1].id;
                match self.joinable_after(last) {
                    Some(next) => Position::new(next, 0),
                    None => at((place - 1, self.len_at(place - 1))),
                }
            }
            end => at(end),
        };
        TrackedChange {
            kind: part.kind,
            by: part.by,
            moved: part.moved,
            range: Range::new(start, end),
        }
    }

    /// Whether a paragraph was formatted anew by cutting it from the one
    /// before.
    fn is_of_cut(&self, block: BlockId) -> bool {
        let first = self.before_shown(block, View::Original);
        let first = first.and_then(|first| self.paragraph(first));
        let second = self.paragraph(block);
        first
            .zip(second)
            .is_some_and(|(first, second)| came_of_cut(first, second))
    }
}

/// A stretch of one kind by one author, from one place among all blocks and
/// offset there to another. One that ends with the mark of a paragraph or
/// with a row ends where the next block starts.
struct Part {
    kind: TrackedKind,
    by: Stamp,
    moved: Option<MoveId>,
    start: (usize, usize),
    end: (usize, usize),
}

/// Which tracked changes to accept or reject.
struct Picked<'a> {
    accept: bool,
    only: Only<'a>,
}

/// Which of the tracked changes in a range.
enum Only<'a> {
    All,
    One(&'a TrackedChange),
    /// Both ends of something that was moved.
    Move(MoveId),
}

impl Picked<'_> {
    fn has(&self, kind: TrackedKind, by: Option<&Stamp>) -> bool {
        by.is_some_and(|by| match self.only {
            Only::All => true,
            Only::One(only) => only.kind == kind && only.by.author == by.author,
            Only::Move(_) => false,
        })
    }

    fn has_edit(&self, kind: TrackedKind, edit: Option<&TrackedEdit>) -> bool {
        match self.only {
            Only::Move(id) => edit.is_some_and(|edit| edit.moved == Some(id)),
            _ => self.has(kind, edit.map(|edit| &edit.by)),
        }
    }
}

impl Tx<'_> {
    /// Accepts a tracked change: the text stays as it is now. Of what was
    /// moved, both ends are.
    pub fn accept(&mut self, change: &TrackedChange) -> Result<(), EditError> {
        self.resolve_one(change, true)
    }

    /// Rejects a tracked change: the text is as it was before. Of what was
    /// moved, both ends are.
    pub fn reject(&mut self, change: &TrackedChange) -> Result<(), EditError> {
        self.resolve_one(change, false)
    }

    /// Accepts what of the tracked changes is in a range. What was moved
    /// from there or to there is accepted whole.
    pub fn accept_in(&mut self, range: Range) -> Result<(), EditError> {
        self.resolve_range(range, true)
    }

    /// Rejects what of the tracked changes is in a range. What was moved
    /// from there or to there is rejected whole.
    pub fn reject_in(&mut self, range: Range) -> Result<(), EditError> {
        self.resolve_range(range, false)
    }

    /// Accepts every tracked change, in the body and beside it.
    pub fn accept_all(&mut self) -> Result<(), EditError> {
        self.resolve_all(true)
    }

    /// Rejects every tracked change, in the body and beside it.
    pub fn reject_all(&mut self) -> Result<(), EditError> {
        self.resolve_all(false)
    }

    fn resolve_all(&mut self, accept: bool) -> Result<(), EditError> {
        let mut parts = vec![Range::new(self.doc().start(), self.doc().end())];
        for (story, _) in self.doc().stories() {
            let blocks = self.doc().story(story).unwrap_or_default();
            if let [first, ..] = blocks
                && let Some(last) = blocks.last()
            {
                let len = last.as_paragraph().map_or(0, Paragraph::len);
                let start = Position::new(first.id, 0);
                parts.push(Range::new(start, Position::new(last.id, len)));
            }
        }
        for part in parts {
            self.resolve(part, accept, Only::All)?;
        }
        Ok(())
    }

    fn resolve_one(&mut self, change: &TrackedChange, accept: bool) -> Result<(), EditError> {
        match change.moved {
            Some(id) => self.resolve_move(id, accept),
            None => self.resolve(change.range, accept, Only::One(change)),
        }
    }

    fn resolve_range(&mut self, range: Range, accept: bool) -> Result<(), EditError> {
        let doc = self.doc();
        let (start, end) = doc.ordered(range)?;
        let is_before = |a, b| doc.compare(a, b) == Some(Ordering::Less);
        let touched = doc.tracked_changes().into_iter().filter(|change| {
            is_before(start, change.range.end) && is_before(change.range.start, end)
        });
        let moved: BTreeSet<MoveId> = touched.filter_map(|change| change.moved).collect();
        self.resolve(range, accept, Only::All)?;
        moved
            .into_iter()
            .try_for_each(|id| self.resolve_move(id, accept))
    }

    /// Accepts or rejects both ends of something that was moved.
    fn resolve_move(&mut self, id: MoveId, accept: bool) -> Result<(), EditError> {
        let is_it = |range: &TrackedRange| range.moved == Some(id);
        let has_it = |paragraph: &Paragraph| paragraph.tracked_ranges().iter().any(is_it);
        let blocks = self.doc().all_paragraphs();
        let mut blocks = blocks.filter(|(_, paragraph)| has_it(paragraph));
        let Some((first, _)) = blocks.next() else {
            return Ok(());
        };
        let last = blocks.last().map_or(first, |(last, _)| last);
        let len = self.doc().paragraph(last).map_or(0, Paragraph::len);
        // The mark that ends the last of them belongs to it.
        let end = self.doc().joinable_after(last);
        let end = end.map_or(Position::new(last, len), |next| Position::new(next, 0));
        let range = Range::new(Position::new(first, 0), end);
        self.resolve(range, accept, Only::Move(id))
    }

    /// Accepts or rejects tracked changes in a range. That is no change to
    /// track.
    fn resolve(&mut self, range: Range, accept: bool, only: Only<'_>) -> Result<(), EditError> {
        self.untracked(|tx| tx.resolve_in(range, &Picked { accept, only }))
    }

    fn resolve_in(&mut self, range: Range, picked: &Picked<'_>) -> Result<(), EditError> {
        let (start, end) = self.doc().ordered(range)?;
        let (first, _) = self.doc().checked(start)?;
        let (last, _) = self.doc().checked(end)?;
        let rows = self
            .doc()
            .rows_in((first, start.offset), (last, end.offset));
        let blocks: Vec<BlockId> = self.doc().all_blocks()[first..=last]
            .iter()
            .map(|block| block.id)
            .collect();
        let part = |doc: &Document, place: usize| {
            let len = doc.paragraph(blocks[place])?.len();
            let from = if place == 0 { start.offset } else { 0 };
            let goes_beyond = place + 1 < blocks.len();
            let to = if goes_beyond { len } else { end.offset };
            let next = doc.joinable_after(blocks[place]);
            let has_mark = goes_beyond || to == len && next.is_none();
            Some((from..to, to == len, has_mark))
        };

        // Formatting anew by cutting a paragraph goes the way of the cut.
        for (place, id) in blocks.iter().enumerate() {
            let Some(paragraph) = self.doc().paragraph(*id) else {
                continue;
            };
            let is_cut = picked.has_edit(TrackedKind::Inserted, paragraph.mark_inserted())
                && part(self.doc(), place).is_some_and(|(_, _, has_mark)| has_mark);
            let second = self.doc().next_shown(*id, View::Original);
            let second = second.filter(|_| is_cut).filter(|second| {
                let second = self.doc().paragraph(*second);
                second.is_some_and(|second| came_of_cut(paragraph, second))
            });
            if let Some(second) = second {
                let all = Picked {
                    accept: picked.accept,
                    only: Only::All,
                };
                self.resolve_format(second, &all)?;
            }
        }
        // Tables that go no longer keep the paragraphs around them apart.
        for (table, rows) in rows {
            self.resolve_rows(table, &rows, picked)?;
        }
        // From the last, so that a paragraph is right before another is
        // joined to it.
        for (place, id) in blocks.iter().enumerate().rev() {
            if !self
                .doc()
                .paragraph(*id)
                .is_some_and(Paragraph::has_tracked)
            {
                continue;
            }
            let Some((text, has_end, has_mark)) = part(self.doc(), place) else {
                continue;
            };
            let is_whole = has_end && (text.start == 0 || has_mark);
            self.resolve_text(*id, text, picked)?;
            if is_whole {
                self.resolve_format(*id, picked)?;
            }
            if has_mark {
                self.resolve_mark(*id, picked)?;
            }
        }
        Ok(())
    }

    /// Accepts or rejects what was done to rows of a table.
    fn resolve_rows(
        &mut self,
        id: TableId,
        rows: &[LineId],
        picked: &Picked<'_>,
    ) -> Result<(), EditError> {
        let table = self.doc().table(id).ok_or(EditError::UnknownTable(id))?;
        let (mut table, mut gone) = (table.clone(), Vec::new());
        for row in table.rows.iter_mut().filter(|row| rows.contains(&row.id)) {
            let inserted = picked.has_edit(TrackedKind::Inserted, row.inserted());
            let deleted = picked.has_edit(TrackedKind::Deleted, row.deleted());
            if picked.accept && deleted || !picked.accept && inserted {
                gone.push(row.id);
            } else if inserted || deleted {
                row.tracked.change(|tracked| {
                    if inserted {
                        tracked.inserted = None;
                    }
                    if deleted {
                        tracked.deleted = None;
                    }
                });
            }
        }
        self.update_table(id, |grid| *grid = table)?;
        match gone.is_empty() {
            true => Ok(()),
            false => self.remove_rows(id, &gone),
        }
    }

    fn resolve_text(
        &mut self,
        block: BlockId,
        range: ops::Range<usize>,
        picked: &Picked<'_>,
    ) -> Result<(), EditError> {
        let at = Position::new(block, range.start);
        let old = self.doc().checked(at)?.1.slice(range.clone());
        let (mut new, mut gone) = (old.clone(), Vec::new());
        let mut start = range.start;
        for run in &mut new {
            let end = start + run.text.len();
            let props = &mut run.props;
            let inserted = picked.has_edit(TrackedKind::Inserted, props.inserted());
            let deleted = picked.has_edit(TrackedKind::Deleted, props.deleted());
            let was = props.formatted();
            let formatted = picked.has(TrackedKind::Formatted, was.map(|was| &was.by));
            if picked.accept && deleted || !picked.accept && inserted {
                gone.push(Position::new(block, start)..Position::new(block, end));
            } else if inserted || deleted || formatted {
                if let Some(was) = was.filter(|_| formatted && !picked.accept) {
                    *props = props.formatted_as(&self.known_formatting(&was.props));
                }
                props.tracked.change(|tracked| {
                    if inserted {
                        tracked.inserted = None;
                    }
                    if deleted {
                        tracked.deleted = None;
                    }
                    if formatted {
                        tracked.was = None;
                    }
                });
            }
            start = end;
        }
        if let Some(step) = format_step(at, &old, &new) {
            self.push(step)?;
        }
        for gone in gone.into_iter().rev() {
            self.delete_text(gone.start, gone.end.offset)?;
        }
        Ok(())
    }

    /// Formatting that was, without a style the document has no more.
    fn known_formatting(&self, props: &RunProps) -> RunProps {
        let styles = self.doc().styles();
        let is_known = |id: &StyleId| {
            let style = styles.get(id);
            style.is_some_and(|style| style.kind == StyleKind::Character)
        };
        RunProps {
            style: props.style.clone().filter(is_known),
            ..props.clone()
        }
    }

    /// Accepts or rejects how a paragraph was formatted anew.
    fn resolve_format(&mut self, block: BlockId, picked: &Picked<'_>) -> Result<(), EditError> {
        let paragraph = self.doc().paragraph(block);
        let was = paragraph.and_then(Paragraph::formatted);
        let kind = TrackedKind::ParagraphFormatted;
        if !picked.has(kind, was.map(|was| &was.by)) {
            return Ok(());
        }
        let format = was.map(|was| was.format.clone());
        let format = format.filter(|_| !picked.accept);
        let format = format.map(|format| self.known_format(format));
        self.change_settings(block, |paragraph| {
            paragraph.tracked.change(|tracked| tracked.was = None);
            if let Some(format) = format {
                format.put(paragraph);
            }
        })
    }

    /// A format that was, without a style or list the document has no more.
    fn known_format(&self, mut format: ParagraphFormat) -> ParagraphFormat {
        let style = self.doc().styles().get(&format.style);
        if style.is_none_or(|style| style.kind != StyleKind::Paragraph) {
            format.style = StyleId::NORMAL;
        }
        format.list = format
            .list
            .filter(|list| self.doc().list(list.list).is_some());
        format
    }

    /// Accepts or rejects what was done to the mark that ends a paragraph.
    fn resolve_mark(&mut self, id: BlockId, picked: &Picked<'_>) -> Result<(), EditError> {
        let Some(paragraph) = self.doc().paragraph(id) else {
            return Ok(());
        };
        let inserted = picked.has_edit(TrackedKind::Inserted, paragraph.mark_inserted());
        let deleted = picked.has_edit(TrackedKind::Deleted, paragraph.mark_deleted());
        if !inserted && !deleted {
            return Ok(());
        }
        let goes = picked.accept && deleted || !picked.accept && inserted;
        if goes && self.remove_mark(id, !picked.accept)? {
            return Ok(());
        }
        self.change_settings(id, |paragraph| {
            paragraph.tracked.change(|tracked| {
                if inserted {
                    tracked.inserted = None;
                }
                if deleted {
                    tracked.deleted = None;
                }
            });
        })
    }

    /// Takes away the mark that ends a paragraph, and gives `false` if there
    /// is nothing it keeps apart. A paragraph without text goes with it.
    /// Otherwise the next one is joined to it, and the format is that of the
    /// next `if_put_in`, which the paragraph had before it was cut, or if
    /// nothing is left of the first.
    fn remove_mark(&mut self, id: BlockId, if_put_in: bool) -> Result<bool, EditError> {
        let doc = self.doc();
        let place = doc.place_of(id).ok_or(EditError::BlockNotFound(id))?;
        let blocks = doc.all_blocks();
        let paragraph = blocks[place].as_paragraph();
        let paragraph = paragraph.ok_or(EditError::NotAParagraph(id))?;
        let next = doc.joinable_after(id);
        if paragraph.is_empty() {
            let last = place.checked_sub(1).map(|place| &blocks[place]);
            let last = last.filter(|last| !last.is_boundary()).map(cell_of);
            // A cell keeps one paragraph, and so does a story, after its last
            // table.
            let is_needed = match paragraph.cell {
                _ if next.is_some() => false,
                Some(cell) => last != Some(Some(cell)),
                None => doc.story_end(place) == place + 1 && last != Some(None),
            };
            if !is_needed {
                self.delete_blocks(place..place + 1)?;
            }
            return Ok(!is_needed);
        }
        // It stays apart from a table, and ends the last of a story.
        let Some(next) = next else {
            return Ok(false);
        };
        let takes_next = if_put_in || paragraph.shows_nothing(View::Final);
        self.join(id, next, takes_next)?;
        Ok(true)
    }

    /// Changes settings of a paragraph, not its text, as they are.
    pub(crate) fn change_settings(
        &mut self,
        id: BlockId,
        f: impl FnOnce(&mut Paragraph),
    ) -> Result<(), EditError> {
        let paragraph = self.doc().paragraph(id);
        let old = format_of(paragraph.ok_or(EditError::NotAParagraph(id))?);
        let mut new = old.clone();
        f(&mut new);
        let changes = ParagraphAttribute::changes(&old, &new);
        self.set_all(changes, |change| Setting::Paragraph(id, change))
    }

    /// Joins a paragraph with the next one, `tail`. The mark that is left is
    /// that of `tail`, and `takes_format` gives it that one's format too.
    pub(crate) fn join(
        &mut self,
        id: BlockId,
        tail: BlockId,
        takes_format: bool,
    ) -> Result<(), EditError> {
        let paragraph = |id| self.doc().paragraph(id).ok_or(EditError::NotAParagraph(id));
        let (first, second) = (paragraph(id)?, paragraph(tail)?);
        let (at, mark) = (Position::new(id, first.len()), first.mark());
        let format = format_of(second);
        let taken = takes_format.then(|| format.clone());
        self.push(Step::Join {
            at,
            tail,
            format,
            mark,
        })?;
        let Some(taken) = taken else { return Ok(()) };
        self.change_settings(id, |paragraph| {
            ParagraphFormat::of(&taken).put(paragraph);
            let was = taken.formatted().cloned().map(Box::new);
            paragraph.tracked.change(|tracked| tracked.was = was);
        })
    }
}

#[cfg(test)]
mod tests;
