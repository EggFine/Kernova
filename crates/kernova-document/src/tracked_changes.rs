//! What tracked changes there are, how the text looks with or without them,
//! and accepting and rejecting them.

use crate::diff::format_step;
use crate::step::{Setting, Step, format_of};
use crate::tx::cell_of;
use crate::{
    Attribute, Block, BlockId, Document, EditError, Origin, Paragraph, ParagraphAttribute,
    ParagraphFormat, Position, Range, RunProps, Stamp, StyleId, StyleKind, TrackedEdit, Tx,
};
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
    /// Text, or marks that end paragraphs, was put in.
    Inserted,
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
    /// The text it is on: none if it is only on the mark that ends the
    /// paragraph.
    pub range: ops::Range<usize>,
    /// Whether it is on the mark that ends the paragraph.
    pub mark: bool,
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
        let mut runs = self.runs.iter().filter(|run| !run.text.is_empty());
        !runs.any(|run| run.props.is_shown(view))
    }

    /// The tracked changes of the paragraph, in the order they start in, for
    /// [`Document::tracked_changes_in`]. For one who keeps that.
    pub fn tracked_ranges(&self) -> Vec<TrackedRange> {
        if !self.has_tracked() {
            return Vec::new();
        }
        let len = self.len();
        let mut all = Vec::new();
        type Finds<T> = fn(&T) -> Option<&Stamp>;
        let edits: [(TrackedKind, Finds<RunProps>, Option<&TrackedEdit>); 3] = [
            (
                TrackedKind::Deleted,
                |props| Some(&props.deleted()?.by),
                self.mark_deleted(),
            ),
            (
                TrackedKind::Inserted,
                |props| Some(&props.inserted()?.by),
                self.mark_inserted(),
            ),
            (
                TrackedKind::Formatted,
                |props| Some(&props.formatted()?.by),
                None,
            ),
        ];
        for (kind, of, mark) in edits {
            let first = all.len();
            let mut start = 0;
            for run in &self.runs {
                let end = start + run.text.len();
                if let Some(by) = of(&run.props) {
                    match all[first..].last_mut() {
                        Some(TrackedRange {
                            by: last, range, ..
                        }) if range.end == start && last.author == by.author => {
                            range.end = end;
                        }
                        _ => all.push(TrackedRange {
                            kind,
                            by: by.clone(),
                            range: start..end,
                            mark: false,
                        }),
                    }
                }
                start = end;
            }
            let Some(edit) = mark else { continue };
            match all[first..].last_mut() {
                Some(last) if last.range.end == len && last.by.author == edit.by.author => {
                    last.mark = true;
                }
                _ => all.push(TrackedRange {
                    kind,
                    by: edit.by.clone(),
                    range: len..len,
                    mark: true,
                }),
            }
        }
        if let Some(was) = self.formatted() {
            all.push(TrackedRange {
                kind: TrackedKind::ParagraphFormatted,
                by: was.by.clone(),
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

    /// The paragraph before one that it would be joined to.
    pub(crate) fn joinable_before(&self, id: BlockId) -> Option<BlockId> {
        let place = self.place_of(id)?;
        let before = self.all_blocks().get(place.checked_sub(1)?)?.id;
        (self.joinable_after(before) == Some(id)).then_some(before)
    }

    /// Whether a paragraph goes on in the next one in a view, as the mark
    /// that ends it was taken out, or not put in yet. That may be said of the
    /// last of a story too, which then is what the one before goes on in.
    pub fn runs_on(&self, id: BlockId, view: View) -> bool {
        let is_mark_gone = |id: BlockId| {
            let paragraph = self.paragraph(id);
            let mark = paragraph.and_then(|paragraph| match view {
                View::Final => paragraph.mark_deleted(),
                View::Original => paragraph.mark_inserted(),
            });
            mark.is_some()
        };
        let Some(next) = self.joinable_after(id) else {
            return false;
        };
        is_mark_gone(id) || is_mark_gone(next) && self.joinable_after(next).is_none()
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
            match self.joinable_after(at.block).filter(|_| goes_on) {
                Some(next) => at = Position::new(next, 0),
                None => break,
            }
        }
        at
    }

    /// Whether anything in the document is a tracked change.
    pub fn has_tracked_changes(&self) -> bool {
        self.all_paragraphs()
            .any(|(_, paragraph)| paragraph.has_tracked())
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

    /// The tracked changes, from those of each paragraph, in order, as
    /// [`Paragraph::tracked_ranges`] says them. For one who keeps that.
    pub fn tracked_changes_in<R: AsRef<[TrackedRange]>>(
        &self,
        paragraphs: impl IntoIterator<Item = (BlockId, R)>,
    ) -> Vec<TrackedChange> {
        let mut all: Vec<TrackedChange> = Vec::new();
        // Those that go on in the paragraph named, by their place.
        let mut open: Vec<(BlockId, usize)> = Vec::new();
        for (block, ranges) in paragraphs {
            let next = self.joinable_after(block);
            let before = std::mem::take(&mut open);
            for change in ranges.as_ref() {
                let TrackedRange {
                    kind,
                    by,
                    range,
                    mark,
                } = change;
                if *kind == TrackedKind::ParagraphFormatted && self.is_of_cut(block) {
                    continue;
                }
                let end = match next.filter(|_| *mark) {
                    Some(next) => Position::new(next, 0),
                    None => Position::new(block, range.end),
                };
                let goes_on = before.iter().find(|(id, place)| {
                    let other = &all[*place];
                    *id == block
                        && range.start == 0
                        && other.kind == *kind
                        && other.by.author == by.author
                });
                let place = match goes_on {
                    Some((_, place)) => *place,
                    None => {
                        all.push(TrackedChange {
                            kind: *kind,
                            by: by.clone(),
                            range: Range::new(Position::new(block, range.start), end),
                        });
                        all.len() - 1
                    }
                };
                all[place].range.end = end;
                if let Some(next) = next.filter(|_| *mark) {
                    open.push((next, place));
                }
            }
        }
        all
    }

    /// Whether a paragraph was formatted anew by cutting it from the one
    /// before.
    fn is_of_cut(&self, block: BlockId) -> bool {
        let place = self.place_of(block);
        let before = place.and_then(|place| self.all_blocks().get(place.checked_sub(1)?));
        let first = before.and_then(Block::as_paragraph);
        let second = self.paragraph(block);
        first
            .zip(second)
            .is_some_and(|(first, second)| came_of_cut(first, second))
    }
}

/// Which tracked changes to accept or reject.
struct Picked<'a> {
    accept: bool,
    /// One, or whatever is in the range.
    only: Option<&'a TrackedChange>,
}

impl Picked<'_> {
    fn has(&self, kind: TrackedKind, by: Option<&Stamp>) -> bool {
        by.is_some_and(|by| {
            self.only
                .is_none_or(|only| only.kind == kind && only.by.author == by.author)
        })
    }

    fn has_edit(&self, kind: TrackedKind, edit: Option<&TrackedEdit>) -> bool {
        self.has(kind, edit.map(|edit| &edit.by))
    }
}

impl Tx<'_> {
    /// Accepts a tracked change: the text stays as it is now.
    pub fn accept(&mut self, change: &TrackedChange) -> Result<(), EditError> {
        self.resolve(change.range, true, Some(change))
    }

    /// Rejects a tracked change: the text is as it was before.
    pub fn reject(&mut self, change: &TrackedChange) -> Result<(), EditError> {
        self.resolve(change.range, false, Some(change))
    }

    /// Accepts what of the tracked changes is in a range.
    pub fn accept_in(&mut self, range: Range) -> Result<(), EditError> {
        self.resolve(range, true, None)
    }

    /// Rejects what of the tracked changes is in a range.
    pub fn reject_in(&mut self, range: Range) -> Result<(), EditError> {
        self.resolve(range, false, None)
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
            self.resolve(part, accept, None)?;
        }
        Ok(())
    }

    /// Accepts or rejects one tracked change, or what there is, in a range.
    /// That is no change to track.
    fn resolve(
        &mut self,
        range: Range,
        accept: bool,
        only: Option<&TrackedChange>,
    ) -> Result<(), EditError> {
        self.untracked(|tx| tx.resolve_in(range, &Picked { accept, only }))
    }

    fn resolve_in(&mut self, range: Range, picked: &Picked<'_>) -> Result<(), EditError> {
        let (start, end) = self.doc().ordered(range)?;
        let (first, _) = self.doc().checked(start)?;
        let (last, _) = self.doc().checked(end)?;
        let blocks: Vec<BlockId> = self.doc().all_blocks()[first..=last]
            .iter()
            .map(|block| block.id)
            .collect();
        // From the last, so that a paragraph is right before another is
        // joined to it.
        for (place, id) in blocks.iter().enumerate().rev() {
            let Some(paragraph) = self.doc().paragraph(*id).filter(|p| p.has_tracked()) else {
                continue;
            };
            let len = paragraph.len();
            let from = if place == 0 { start.offset } else { 0 };
            let goes_beyond = place + 1 < blocks.len();
            let to = if goes_beyond { len } else { end.offset };
            let next = self.doc().joinable_after(*id);
            let has_mark = goes_beyond || to == len && next.is_none();
            self.resolve_text(*id, from..to, picked)?;
            if to == len && (from == 0 || has_mark) {
                self.resolve_format(*id, picked)?;
            }
            if has_mark {
                self.resolve_mark(*id, next, picked)?;
            }
        }
        Ok(())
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
    fn resolve_mark(
        &mut self,
        id: BlockId,
        next: Option<BlockId>,
        picked: &Picked<'_>,
    ) -> Result<(), EditError> {
        let Some(paragraph) = self.doc().paragraph(id) else {
            return Ok(());
        };
        let inserted = picked.has_edit(TrackedKind::Inserted, paragraph.mark_inserted());
        let deleted = picked.has_edit(TrackedKind::Deleted, paragraph.mark_deleted());
        if !inserted && !deleted {
            return Ok(());
        }
        if let Some(next) = next.filter(|_| inserted)
            && self
                .doc()
                .paragraph(next)
                .is_some_and(|second| came_of_cut(paragraph, second))
        {
            let all = Picked {
                accept: picked.accept,
                only: None,
            };
            self.resolve_format(next, &all)?;
        }
        let goes = picked.accept && deleted || !picked.accept && inserted;
        if goes && self.remove_mark(id, next, !picked.accept)? {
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

    /// Takes away the mark that ends a paragraph, and gives `false` if it
    /// cannot go. A paragraph without text goes with it. Otherwise the next
    /// one is joined to it, and the format is that of the next `if_put_in`,
    /// which the paragraph had before it was cut, or if nothing is left of
    /// the first.
    fn remove_mark(
        &mut self,
        id: BlockId,
        next: Option<BlockId>,
        if_put_in: bool,
    ) -> Result<bool, EditError> {
        let place = self
            .doc()
            .place_of(id)
            .ok_or(EditError::BlockNotFound(id))?;
        let blocks = self.doc().all_blocks();
        let paragraph = blocks[place].as_paragraph();
        let paragraph = paragraph.ok_or(EditError::NotAParagraph(id))?;
        if paragraph.is_empty() {
            // A story and a cell keep one paragraph, and a story one after
            // its last table.
            let before = place.checked_sub(1).map(|place| &blocks[place]);
            let is_needed = match paragraph.cell {
                _ if next.is_some() => false,
                Some(cell) => before.and_then(cell_of) != Some(cell),
                None => {
                    self.doc().story_end(place) == place + 1
                        && before
                            .is_none_or(|before| before.is_boundary() || cell_of(before).is_some())
                }
            };
            if !is_needed {
                self.delete_blocks(place..place + 1)?;
            }
            return Ok(!is_needed);
        }
        let Some(next) = next else {
            // It goes on the end of the one before, and that keeps its mark.
            let Some(before) = self.doc().joinable_before(id) else {
                return Ok(false);
            };
            let mark = self.doc().paragraph(before).map(Paragraph::mark);
            self.join(before, id, false)?;
            self.change_settings(before, |paragraph| {
                paragraph.put_mark(&mark.unwrap_or_default());
            })?;
            return Ok(true);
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
