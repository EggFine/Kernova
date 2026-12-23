//! How an edit is made while changes are tracked: what it takes out stays,
//! marked as deleted, and what it puts in or formats is marked too.

use super::{Tx, cell_of};
use crate::diff::format_step;
use crate::{Attribute, ParagraphAttribute};
use crate::{
    Block, BlockContent, BlockId, EditError, LineId, MoveId, Paragraph, ParagraphFormat,
    ParagraphWas, Position, Run, RunProps, Shown, Stamp, StoryId, TableId, TextWas, TrackedEdit,
    TrackedParagraph, TrackedText, View,
};
use kernova_history::text_changes;
use std::ops;

impl RunProps {
    /// Whether someone put the text in and may take it out as if it never
    /// was there.
    fn is_own(&self, by: &Stamp) -> bool {
        is_by(self.inserted(), by) && self.deleted().is_none()
    }

    /// Text that has this now, once someone gives it other settings. What it
    /// was formatted like is kept, unless they put it in themselves.
    fn reset(&self, new: RunProps, by: Option<&Stamp>) -> RunProps {
        let mut new = RunProps {
            tracked: self.tracked.clone(),
            ..new
        };
        let Some(by) = by.filter(|by| !is_by(self.inserted(), by)) else {
            return new;
        };
        let (old, now) = (self.formatting(), new.formatting());
        if old == now {
            return new;
        }
        let was = self.formatted().map_or(old, |was| was.props.clone());
        new.tracked.change(|tracked| {
            tracked.was = (was != now).then(|| {
                Box::new(TextWas {
                    by: by.clone(),
                    props: was,
                })
            });
        });
        new
    }
}

fn is_by(edit: Option<&TrackedEdit>, by: &Stamp) -> bool {
    edit.is_some_and(|edit| edit.by.author == by.author)
}

/// What to keep of how a paragraph was formatted once it is as `now` says:
/// nothing if it is as it was at first.
fn was_before(
    paragraph: &Paragraph,
    now: &ParagraphFormat,
    by: &Stamp,
) -> Option<Box<ParagraphWas>> {
    let current = ParagraphFormat::of(paragraph);
    let was = paragraph.formatted();
    if current == *now {
        return was.cloned().map(Box::new);
    }
    let first = was.map_or(current, |was| was.format.clone());
    (first != *now).then(|| {
        Box::new(ParagraphWas {
            by: by.clone(),
            format: first,
        })
    })
}

/// Paragraphs as if the tracked changes on them were accepted, to be put in
/// somewhere.
pub(super) fn accepted(paragraphs: Vec<Paragraph>) -> Vec<Paragraph> {
    let mut all: Vec<Paragraph> = Vec::with_capacity(paragraphs.len());
    let mut runs_on = false;
    for paragraph in paragraphs {
        if !paragraph.has_tracked() && !runs_on {
            all.push(paragraph);
            continue;
        }
        let shown = paragraph.shown(View::Final).paragraph;
        match all
            .last_mut()
            .filter(|last| runs_on && last.cell == shown.cell)
        {
            None => all.push(shown),
            Some(last) if last.is_empty() => *last = shown,
            Some(last) => {
                last.append(shown.runs);
                last.section = shown.section;
            }
        }
        runs_on = paragraph.mark_deleted().is_some();
    }
    all
}

/// Runs as someone puts them in.
fn put_in(runs: &mut [Run], edit: &TrackedEdit) {
    for run in runs {
        run.props.tracked = crate::Rare::new(TrackedText {
            inserted: Some(Box::new(edit.clone())),
            ..TrackedText::default()
        });
    }
}

impl Tx<'_> {
    /// Who a change to the story a block is in or starts is marked as made
    /// by, if it is tracked. What a comment says is not.
    pub(super) fn tracks(&self, block: Option<BlockId>) -> Option<Stamp> {
        let by = self.author.as_ref()?;
        let story = match block {
            None => StoryId::BODY,
            Some(id) if self.doc.block(id)?.is_boundary() => StoryId(id),
            Some(id) => self.doc.story_of(id)?,
        };
        let is_comment = story != StoryId::BODY && self.doc.comment(story).is_some();
        (!is_comment).then(|| by.clone())
    }

    /// What an edit is marked with.
    fn mark_of(&self, by: &Stamp) -> TrackedEdit {
        TrackedEdit {
            by: by.clone(),
            moved: self.moving,
        }
    }

    /// Changes the document without tracking that.
    pub(crate) fn untracked<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        let author = self.author.take();
        let result = f(self);
        self.author = author;
        result
    }

    /// Runs to put in at a place, marked if that is tracked.
    pub(super) fn runs_put_in(&self, at: Position, runs: Vec<Run>) -> Vec<Run> {
        let Some(by) = self.tracks(Some(at.block)) else {
            return runs;
        };
        let mut paragraph = Paragraph::new();
        paragraph.append(runs);
        let mut runs = paragraph.shown(View::Final).paragraph.runs;
        put_in(&mut runs, &self.mark_of(&by));
        runs
    }

    /// Paragraphs to put in after a block, marked if that is tracked.
    pub(super) fn paragraphs_put_in(
        &mut self,
        after: Option<BlockId>,
        paragraphs: Vec<Paragraph>,
    ) -> Result<Vec<Paragraph>, EditError> {
        let Some(by) = self.tracks(after) else {
            return Ok(paragraphs);
        };
        let mut paragraphs = accepted(paragraphs);
        let edit = self.mark_of(&by);
        for paragraph in &mut paragraphs {
            put_in(&mut paragraph.runs, &edit);
            paragraph
                .tracked
                .change(|tracked| tracked.inserted = Some(Box::new(edit.clone())));
        }
        // The mark that ends a cell is none to put in.
        let into = after.and_then(|id| self.doc.paragraph(id)?.cell);
        for place in 0..paragraphs.len() {
            let cell = paragraphs[place].cell;
            let next = paragraphs.get(place + 1);
            let ends_cell = next.map_or(cell != into, |next| next.cell != cell);
            if cell.is_some() && ends_cell {
                paragraphs[place]
                    .tracked
                    .change(|tracked| tracked.inserted = None);
            }
        }
        // After the last of a story or cell, the mark put in is the one that
        // ends it now, and its own ends the last of these.
        let before = after.and_then(|id| Some((id, self.doc.paragraph(id)?)));
        if let Some((id, before)) = before
            && let Some(last) = paragraphs.last_mut()
            && last.cell == before.cell
            && self.doc.joinable_after(id).is_none()
        {
            let was = self.cut_was(before, last, &by);
            let (own, new) = (before.mark(), last.mark());
            last.put_mark(&own);
            last.tracked.change(|tracked| tracked.was = was);
            self.change_settings(id, |paragraph| paragraph.put_mark(&new))?;
        }
        Ok(paragraphs)
    }

    /// The paragraphs that are one with a paragraph once the marks taken out
    /// are gone: itself, and those it runs on in.
    pub(super) fn one_with(&self, id: BlockId) -> Vec<BlockId> {
        let mut all = vec![id];
        let mut last = id;
        while self.doc.runs_on(last, View::Final)
            && let Some(next) = self.doc.next_shown(last, View::Final)
        {
            all.push(next);
            last = next;
        }
        all
    }

    /// Deletes from one position to another after it, in the same story.
    pub(super) fn track_deletion(
        &mut self,
        start: Position,
        end: Position,
        by: &Stamp,
    ) -> Result<(), EditError> {
        let (first, _) = self.doc.checked(start)?;
        let (last, _) = self.doc.checked(end)?;
        let blocks = &self.doc.all_blocks()[first..=last];
        let ids: Vec<BlockId> = blocks.iter().map(|block| block.id).collect();
        let mut tables = self.tables_deleted(start, end)?;
        for (place, id) in ids.iter().enumerate().rev() {
            let Some(paragraph) = self.doc.paragraph(*id) else {
                continue;
            };
            let (len, cell) = (paragraph.len(), paragraph.cell);
            if let Some(goes) = tables
                .iter_mut()
                .find(|(table, _)| cell.is_some_and(|cell| cell.table == *table))
            {
                // All of it at once.
                if !std::mem::replace(&mut goes.1, true) {
                    let rows = self
                        .doc
                        .table(goes.0)
                        .into_iter()
                        .flat_map(|table| &table.rows);
                    let rows: Vec<LineId> = rows.map(|row| row.id).collect();
                    self.track_rows_out(goes.0, &rows, by)?;
                }
                continue;
            }
            let from = if place == 0 { start.offset } else { 0 };
            let goes_beyond = place + 1 < ids.len();
            let to = if goes_beyond { len } else { end.offset };
            self.track_out(*id, from..to, by)?;
            // Not if the range ends with a table that goes, or nothing is
            // left before another that stays.
            let next = self.doc.next_shown(*id, View::Final);
            let next = next.filter(|_| self.next_left(*id).is_some());
            if goes_beyond && next.is_some_and(|next| ids.contains(&next)) {
                self.track_mark_out(*id, by)?;
            }
        }
        Ok(())
    }

    /// The paragraph after one in which its text would go on without the mark
    /// between them, past those of which nothing is left.
    fn next_left(&self, id: BlockId) -> Option<BlockId> {
        let mut next = self.doc.next_shown(id, View::Final)?;
        loop {
            let paragraph = self.doc.paragraph(next)?;
            if paragraph.mark_deleted().is_none() || !paragraph.shows_nothing(View::Final) {
                return Some(next);
            }
            next = self.doc.next_shown(next, View::Final)?;
        }
    }

    /// Takes text out: what `by` put in goes, and the rest is marked.
    fn track_out(
        &mut self,
        block: BlockId,
        range: ops::Range<usize>,
        by: &Stamp,
    ) -> Result<(), EditError> {
        if range.is_empty() {
            return Ok(());
        }
        let at = Position::new(block, range.start);
        let old = self.doc.checked(at)?.1.slice(range);
        let (mut new, mut own) = (old.clone(), Vec::new());
        let mut start = at.offset;
        for run in &mut new {
            let end = start + run.text.len();
            if run.props.is_own(by) {
                own.push(start..end);
            } else if run.props.deleted().is_none() {
                let edit = Box::new(self.mark_of(by));
                run.props
                    .tracked
                    .change(|tracked| tracked.deleted = Some(edit));
            }
            start = end;
        }
        self.push_all(format_step(at, &old, &new))?;
        for own in own.into_iter().rev() {
            self.delete_text(Position::new(block, own.start), own.end)?;
        }
        Ok(())
    }

    /// Takes the mark out that ends a paragraph, if another can be joined to
    /// it there: one that `by` put in goes, and another is marked.
    fn track_mark_out(&mut self, id: BlockId, by: &Stamp) -> Result<(), EditError> {
        let Some(next) = self.doc.next_shown(id, View::Final) else {
            return Ok(());
        };
        let paragraph = self.doc.paragraph(id);
        let first = paragraph.ok_or(EditError::NotAParagraph(id))?;
        if first.mark_deleted().is_some() {
            return Ok(());
        }
        // A table that is still there keeps them apart, too.
        let is_next = self.doc.joinable_after(id) == Some(next);
        if !is_next || !is_by(first.mark_inserted(), by) {
            return self.mark_deleted(id, by);
        }
        if first.shows_nothing(View::Final) {
            return self.join(id, next, true);
        }
        // The mark of the second ends a paragraph formatted as the first.
        let second = self.doc.paragraph(next);
        let second = second.ok_or(EditError::NotAParagraph(next))?;
        let was = match second.mark_inserted() {
            Some(_) => first.formatted().cloned().map(Box::new),
            None => was_before(second, &ParagraphFormat::of(first), by),
        };
        self.join(id, next, false)?;
        self.change_settings(id, |paragraph| {
            paragraph.tracked.change(|tracked| tracked.was = was);
        })
    }

    /// The tables that deleting a range takes out whole: those it covers and
    /// goes beyond. Each with `false`, as it is not done.
    fn tables_deleted(
        &self,
        start: Position,
        end: Position,
    ) -> Result<Vec<(TableId, bool)>, EditError> {
        // What is taken out already does not count.
        let (first, paragraph) = self.doc.checked(start)?;
        let has_start = paragraph.shows_nothing_in(0..start.offset, View::Final);
        let (last, paragraph) = self.doc.checked(end)?;
        let has_end = paragraph.shows_nothing_in(end.offset..paragraph.len(), View::Final);
        let blocks = &self.doc.all_blocks()[first..=last];
        let mut tables: Vec<TableId> = Vec::new();
        for cell in blocks.iter().filter_map(cell_of) {
            if !tables.contains(&cell.table) {
                tables.push(cell.table);
            }
        }
        tables.retain(|table| {
            let places = self.doc.table_places(*table).into_iter().flatten();
            let is_shown = |place: &usize| {
                let block = &self.doc.all_blocks()[*place];
                self.doc.shows(block.id, View::Final)
            };
            let shown: Vec<usize> = places.filter(is_shown).collect();
            let (Some(&from), Some(&to)) = (shown.first(), shown.last()) else {
                return false;
            };
            let is_covered = (first < from || first == from && has_start)
                && (to < last || to == last && has_end);
            is_covered && (first < from || to < last)
        });
        Ok(tables.into_iter().map(|table| (table, false)).collect())
    }

    /// Takes rows of a table out: those `by` put in go, and the rest are
    /// marked.
    pub(super) fn track_rows_out(
        &mut self,
        id: TableId,
        rows: &[LineId],
        by: &Stamp,
    ) -> Result<(), EditError> {
        let table = self.doc.table(id).ok_or(EditError::UnknownTable(id))?;
        let (mut table, mut own) = (table.clone(), Vec::new());
        for row in table.rows.iter_mut().filter(|row| rows.contains(&row.id)) {
            if row.deleted().is_some() {
                continue;
            }
            if is_by(row.inserted(), by) {
                own.push(row.id);
            } else {
                let edit = by.clone().into();
                row.tracked.change(|tracked| tracked.deleted = Some(edit));
            }
        }
        self.untracked(|tx| {
            tx.update_table(id, |grid| *grid = table)?;
            match own.is_empty() {
                true => Ok(()),
                false => tx.remove_rows(id, &own),
            }
        })
    }

    /// Adds an empty paragraph after a table, whose last paragraph is
    /// `last`, for the story not to end with it. If that is tracked, the
    /// mark that ended the story now ends this one.
    pub(super) fn end_after_table(&mut self, last: BlockId) -> Result<(), EditError> {
        let mut added = Paragraph::new();
        if let Some(by) = self.tracks(Some(last)) {
            let inserted = || TrackedParagraph {
                inserted: Some(by.clone().into()),
                ..TrackedParagraph::default()
            };
            let cell = self
                .doc
                .paragraph(last)
                .and_then(|paragraph| paragraph.cell);
            let places = cell.and_then(|cell| self.doc.table_places(cell.table));
            let before =
                places.and_then(|places| self.doc.all_blocks().get(places.start.checked_sub(1)?));
            let before = before.filter(|before| cell_of(before).is_none());
            match before.and_then(|before| Some((before.id, before.as_paragraph()?))) {
                Some((id, before)) => {
                    let was = self.cut_was(before, &added, &by);
                    added.put_mark(&before.mark());
                    added.tracked.change(|tracked| tracked.was = was);
                    let mut cut = Paragraph::new();
                    cut.tracked = crate::Rare::new(inserted());
                    self.change_settings(id, |paragraph| paragraph.put_mark(&cut.mark()))?;
                }
                None => added.tracked = crate::Rare::new(inserted()),
            }
        }
        let block = self.new_block(BlockContent::Paragraph(added));
        self.insert_blocks(Some(last), vec![block])
    }

    fn mark_deleted(&mut self, id: BlockId, by: &Stamp) -> Result<(), EditError> {
        let edit = Box::new(self.mark_of(by));
        self.change_settings(id, |paragraph| {
            paragraph
                .tracked
                .change(|tracked| tracked.deleted = Some(edit));
        })
    }

    /// Removes paragraphs whole, with nothing left between them.
    pub(super) fn track_removal(&mut self, ids: &[BlockId], by: &Stamp) -> Result<(), EditError> {
        // The last of a story or cell goes with the mark of the one before,
        // and leaves its own.
        let last = ids[ids.len() - 1];
        let before = self.doc.before_left(ids[0]);
        if self.doc.next_shown(last, View::Final).is_none()
            && let Some(before) = before
            && self.doc.next_shown(before, View::Final).is_some()
        {
            self.may_go(ids)?;
            let len = self.doc.paragraph(last).map_or(0, Paragraph::len);
            let start = self.doc.paragraph(before).map_or(0, Paragraph::len);
            let start = Position::new(before, start);
            return self.track_deletion(start, Position::new(last, len), by);
        }
        let kept = if self.may_go(ids)? { None } else { ids.last() };
        for id in ids.iter().rev() {
            let paragraph = self.doc.paragraph(*id);
            let len = paragraph.ok_or(EditError::NotAParagraph(*id))?.len();
            self.track_out(*id, 0..len, by)?;
            if kept == Some(id) {
                continue;
            }
            let paragraph = self.doc.paragraph(*id);
            let paragraph = paragraph.ok_or(EditError::NotAParagraph(*id))?;
            if paragraph.is_empty() && is_by(paragraph.mark_inserted(), by) {
                let place = self.doc.place_of(*id);
                let place = place.ok_or(EditError::BlockNotFound(*id))?;
                self.delete_blocks(place..place + 1)?;
            } else if paragraph.mark_deleted().is_none() {
                self.mark_deleted(*id, by)?;
            }
        }
        Ok(())
    }

    /// Moves blocks to after another: they are put in there anew, and marked
    /// as taken out where they were. What `by` put in itself really moves.
    pub(super) fn track_move(
        &mut self,
        range: ops::Range<usize>,
        after: Option<BlockId>,
        by: &Stamp,
    ) -> Result<(), EditError> {
        let doc = &*self.doc;
        let blocks = &doc.all_blocks()[range.clone()];
        let is_whole = |table: &TableId| {
            let places = doc.table_places(*table);
            places.is_some_and(|all| range.start <= all.start && all.end <= range.end)
        };
        let is_own = blocks.iter().all(|block| {
            let table = cell_of(block).map(|cell| cell.table).filter(is_whole);
            match table.and_then(|table| doc.table(table)) {
                Some(table) => {
                    let mut rows = table.rows.iter();
                    rows.all(|row| is_by(row.inserted(), by) && row.deleted().is_none())
                }
                None => block.as_paragraph().is_some_and(|paragraph| {
                    is_by(paragraph.mark_inserted(), by)
                        && paragraph.mark_deleted().is_none()
                        && paragraph.runs.iter().all(|run| run.props.is_own(by))
                }),
            }
        });
        // After the last of a story, the marks that end them change places.
        let is_last = after.is_some_and(|after| doc.joinable_after(after).is_none());
        if is_own && !is_last {
            return self.untracked(|tx| {
                let blocks = &tx.doc.all_blocks()[range.clone()];
                let blocks = blocks.iter().map(|block| block.id).collect();
                let from = super::block_before(tx.doc.all_blocks(), range.start);
                tx.push(crate::Step::MoveBlocks {
                    blocks,
                    from,
                    to: after,
                })
            });
        }

        // Tables, and the paragraphs that stand together between them.
        let mut parts: Vec<(Option<TableId>, Vec<BlockId>)> = Vec::new();
        for block in blocks.iter().filter(|block| doc.is_left(block)) {
            let table = cell_of(block).map(|cell| cell.table).filter(is_whole);
            match parts.last_mut().filter(|last| last.0 == table) {
                Some(last) => last.1.push(block.id),
                None => parts.push((table, vec![block.id])),
            }
        }
        // Only text is said to be moved. A table is put in and taken out.
        let is_text = parts.iter().all(|(table, _)| table.is_none());
        let id = is_text.then(|| MoveId(self.doc.alloc_block_id().0));
        let outer = std::mem::replace(&mut self.moving, id);
        let result = self.put_anew(&parts, after, by);
        self.moving = outer;
        result
    }

    /// Puts tables and paragraphs in again after a block, and takes them out
    /// where they are.
    fn put_anew(
        &mut self,
        parts: &[(Option<TableId>, Vec<BlockId>)],
        after: Option<BlockId>,
        by: &Stamp,
    ) -> Result<(), EditError> {
        let mut after = after;
        for (table, ids) in parts {
            let paragraphs = ids.iter().filter_map(|id| self.doc.paragraph(*id));
            let paragraphs: Vec<Paragraph> = paragraphs.cloned().collect();
            let new = match table {
                None => self.insert_paragraphs(after, paragraphs)?.pop(),
                Some(table) => Some(self.copy_table(*table, paragraphs, after)?),
            };
            after = new.or(after);
        }
        // Tables that are out no longer keep the paragraphs around them apart.
        for table in parts.iter().filter_map(|(table, _)| *table) {
            let rows = self.doc.table(table).map(|table| &table.rows);
            let rows: Vec<LineId> = rows.into_iter().flatten().map(|row| row.id).collect();
            self.track_rows_out(table, &rows, by)?;
        }
        let text = parts.iter().filter(|(table, _)| table.is_none());
        let text: Vec<BlockId> = text.flat_map(|(_, ids)| ids).copied().collect();
        match text.is_empty() {
            true => Ok(()),
            false => self.track_removal(&text, by),
        }
    }

    /// Puts a table in after a block as another is once what was taken out of
    /// it is gone, with the paragraphs of that, and gives the last of them.
    fn copy_table(
        &mut self,
        id: TableId,
        paragraphs: Vec<Paragraph>,
        after: Option<BlockId>,
    ) -> Result<BlockId, EditError> {
        let table = self.doc.table(id).ok_or(EditError::UnknownTable(id))?;
        let gone = table.rows.iter().filter(|row| !row.is_shown(View::Final));
        let gone: Vec<LineId> = gone.map(|row| row.id).collect();
        let table = match gone.is_empty() {
            true => table.clone(),
            false => table.with_rows_removed(&gone),
        };
        let mut text = accepted(paragraphs);
        let copy = self.add_table(table.clone())?;
        let mut blocks = Vec::new();
        for cell in table.cells(id) {
            let in_cell = text.extract_if(.., |paragraph| paragraph.cell == Some(cell));
            let mut in_cell: Vec<Paragraph> = in_cell.collect();
            if in_cell.is_empty() {
                in_cell.push(super::tables::cell_paragraph(cell, None));
            }
            for mut paragraph in in_cell {
                paragraph.cell = Some(crate::CellRef {
                    table: copy,
                    ..cell
                });
                blocks.push(self.new_block(BlockContent::Paragraph(paragraph)));
            }
        }
        let last = blocks.last().map(|block| block.id);
        self.insert_blocks(after, blocks)?;
        last.ok_or(EditError::BrokenTable(id))
    }

    /// What a paragraph that is cut off another was formatted like, now that
    /// it is as `now`: the mark that ends it was the other's.
    pub(super) fn cut_was(
        &self,
        paragraph: &Paragraph,
        now: &Paragraph,
        by: &Stamp,
    ) -> Option<Box<ParagraphWas>> {
        match paragraph.mark_inserted() {
            Some(_) => paragraph.formatted().cloned().map(Box::new),
            None => was_before(paragraph, &ParagraphFormat::of(now), by),
        }
    }

    /// The runs of some text once `f` changed their settings. It sees none
    /// of what is tracked, and that stays.
    pub(super) fn reset_runs(
        &self,
        block: BlockId,
        runs: Vec<Run>,
        mut f: impl FnMut(&mut RunProps),
    ) -> Vec<Run> {
        let by = self.tracks(Some(block));
        let runs = runs.into_iter().map(|run| {
            let old = run.props;
            let mut new = RunProps {
                tracked: Default::default(),
                ..old.clone()
            };
            f(&mut new);
            Run {
                text: run.text,
                props: old.reset(new, by.as_ref()),
            }
        });
        runs.collect()
    }

    /// Changes a paragraph that has tracked changes or gets some, as if it
    /// were as they leave it. That may be several, which are one then.
    pub(super) fn update_shown(
        &mut self,
        id: BlockId,
        f: impl FnOnce(&mut Paragraph),
    ) -> Result<(), EditError> {
        let by = self.tracks(Some(id));
        let ids = self.one_with(id);
        let mut parts = self.shown_parts(&ids);
        let whole = parts.iter().map(|part| part.1.paragraph.clone());
        let mut old = Paragraph::new();
        for (place, paragraph) in whole.enumerate() {
            if place == 0 || old.is_empty() {
                old = paragraph;
            } else {
                old.append(paragraph.runs);
                old.section = paragraph.section;
            }
        }
        let mut new = old.clone();
        f(&mut new);
        let mut new = new.shown(View::Final).paragraph;
        new.normalize();
        if new == old {
            return Ok(());
        }
        self.doc.validate_paragraph(&new)?;
        if let Some(section) = new.section.filter(|_| new.section != old.section) {
            return Err(EditError::UnknownSection(section));
        }

        // The text, from the end, so that what is before stays in place.
        let changes: Vec<_> = text_changes(&old.text(), &new.text()).into_iter().collect();
        for (removed, added) in changes.into_iter().rev() {
            let at = place_in(&parts, removed.end);
            if !added.is_empty() {
                let runs = self.runs_put_in(at, new.slice(added));
                self.push(crate::Step::InsertText { at, runs })?;
            }
            for (block, piece) in pieces_in(&parts, removed).into_iter().rev() {
                match &by {
                    Some(by) => self.track_out(block, piece, by)?,
                    None => self.delete_text(Position::new(block, piece.start), piece.end)?,
                }
            }
        }

        // Its settings.
        let changes = ParagraphAttribute::changes(&old, &new);
        let last = ids.len() - 1;
        for (place, id) in ids.iter().enumerate() {
            let paragraph = self.doc.paragraph(*id);
            let paragraph = paragraph.ok_or(EditError::NotAParagraph(*id))?;
            let mut now = paragraph.clone();
            for change in &changes {
                let is_here = match change.new {
                    ParagraphAttribute::Section(_) => place == last,
                    ParagraphAttribute::Comment(_) => place == 0,
                    _ => true,
                };
                if is_here {
                    change.new.put(&mut now);
                }
            }
            if let Some(by) = &by {
                let was = match is_by(paragraph.mark_inserted(), by) {
                    true => paragraph.formatted().cloned().map(Box::new),
                    false => was_before(paragraph, &ParagraphFormat::of(&now), by),
                };
                now.tracked.change(|tracked| tracked.was = was);
            }
            self.change_settings(*id, |paragraph| *paragraph = now)?;
        }

        // The settings of its text.
        parts = self.shown_parts(&ids);
        let mut start = 0;
        for (id, shown) in &parts {
            let end = start + shown.paragraph.len();
            let runs = new.slice(start..end);
            if runs != shown.paragraph.runs {
                let paragraph = self.doc.paragraph(*id);
                let old = &paragraph.ok_or(EditError::NotAParagraph(*id))?.runs;
                let wanted = reset_shown(old, runs, by.as_ref());
                let step = format_step(Position::new(*id, 0), old, &wanted);
                self.push_all(step)?;
            }
            start = end;
        }
        Ok(())
    }

    fn shown_parts(&self, ids: &[BlockId]) -> Vec<(BlockId, Shown)> {
        let parts = ids.iter().filter_map(|id| {
            let paragraph = self.doc.paragraph(*id)?;
            Some((*id, paragraph.shown(View::Final)))
        });
        parts.collect()
    }

    /// Whether paragraphs that are one can go, with others of their story or
    /// cell staying once what is marked as deleted is gone. `false` if they
    /// can only be emptied, as a story does not end with a table.
    fn may_go(&self, ids: &[BlockId]) -> Result<bool, EditError> {
        let id = ids[0];
        let place = self.doc.place_of(id).ok_or(EditError::BlockNotFound(id))?;
        let paragraph = self.doc.paragraph(id);
        let cell = paragraph.ok_or(EditError::NotAParagraph(id))?.cell;
        let stays = |block: &&Block| self.doc.is_left(block);
        let is_other = |block: &&Block| match cell {
            Some(cell) => cell_of(block) == Some(cell),
            None => !block.is_boundary(),
        };
        let blocks = self.doc.all_blocks();
        let mut after = blocks[place + 1..].iter().take_while(is_other);
        let mut after = after.by_ref().filter(|block| !ids.contains(&block.id));
        if after.any(|block| stays(&block)) {
            return Ok(true);
        }
        let mut before = blocks[..place].iter().rev().take_while(is_other);
        match (before.find(stays), cell) {
            (Some(block), _) => Ok(cell_of(block) == cell),
            (None, Some(cell)) => Err(EditError::BrokenTable(cell.table)),
            (None, None) => Err(EditError::LastBlock),
        }
    }
}

/// Where an offset in the text of parts that are one is: right after the
/// character before it.
fn place_in(parts: &[(BlockId, Shown)], mut offset: usize) -> Position {
    for (id, shown) in parts {
        let len = shown.paragraph.len();
        if offset <= len {
            return Position::new(*id, shown.offset_of(offset));
        }
        offset -= len;
    }
    unreachable!("the offset is in the text of the parts")
}

/// The pieces of the whole text that a stretch of the text of parts is made
/// of.
fn pieces_in(
    parts: &[(BlockId, Shown)],
    range: ops::Range<usize>,
) -> Vec<(BlockId, ops::Range<usize>)> {
    let mut pieces = Vec::new();
    let mut start = 0;
    for (id, shown) in parts {
        let end = start + shown.paragraph.len();
        let part = range.start.clamp(start, end) - start..range.end.clamp(start, end) - start;
        let part = shown.pieces_of(part).into_iter();
        pieces.extend(part.map(|piece| (*id, piece)));
        start = end;
    }
    pieces
}

/// Runs, of which those shown get the settings of `new`, runs of the same
/// text.
fn reset_shown(runs: &[Run], new: Vec<Run>, by: Option<&Stamp>) -> Vec<Run> {
    let mut new = new.into_iter();
    let mut current = new.next();
    let mut all = Vec::new();
    for run in runs {
        if run.props.deleted().is_some() {
            all.push(run.clone());
            continue;
        }
        let mut text = run.text.as_str();
        while !text.is_empty() {
            let Some(wanted) = &mut current else { break };
            let len = wanted.text.len().min(text.len());
            all.push(Run {
                text: text[..len].to_owned(),
                props: run.props.reset(wanted.props.clone(), by),
            });
            text = &text[len..];
            wanted.text.drain(..len);
            if wanted.text.is_empty() {
                current = new.next();
            }
        }
    }
    all
}
