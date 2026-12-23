//! How an edit is made while changes are tracked: what it takes out stays,
//! marked as deleted, and what it puts in or formats is marked too.

use super::{Tx, cell_of};
use crate::diff::format_step;
use crate::{Attribute, ParagraphAttribute};
use crate::{
    Block, BlockId, EditError, Paragraph, ParagraphFormat, ParagraphWas, Position, Run, RunProps,
    Shown, Stamp, StoryId, TextWas, TrackedEdit, TrackedText, View,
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
fn put_in(runs: &mut [Run], by: &Stamp) {
    for run in runs {
        run.props.tracked = crate::Rare::new(TrackedText {
            inserted: Some(by.clone().into()),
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
        put_in(&mut runs, &by);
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
        for paragraph in &mut paragraphs {
            put_in(&mut paragraph.runs, &by);
            paragraph
                .tracked
                .change(|tracked| tracked.inserted = Some(by.clone().into()));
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
            && let Some(next) = self.doc.joinable_after(last)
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
        for (place, id) in ids.iter().enumerate().rev() {
            let len = self.doc.paragraph(*id).map_or(0, Paragraph::len);
            let from = if place == 0 { start.offset } else { 0 };
            let goes_beyond = place + 1 < ids.len();
            let to = if goes_beyond { len } else { end.offset };
            self.track_out(*id, from..to, by)?;
            if goes_beyond {
                self.track_mark_out(*id, by)?;
            }
        }
        Ok(())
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
                let edit = by.clone().into();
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
        let Some(next) = self.doc.joinable_after(id) else {
            return Ok(());
        };
        let paragraph = self.doc.paragraph(id);
        let first = paragraph.ok_or(EditError::NotAParagraph(id))?;
        if first.mark_deleted().is_some() {
            return Ok(());
        }
        if !is_by(first.mark_inserted(), by) {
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

    fn mark_deleted(&mut self, id: BlockId, by: &Stamp) -> Result<(), EditError> {
        self.change_settings(id, |paragraph| {
            let edit = by.clone().into();
            paragraph
                .tracked
                .change(|tracked| tracked.deleted = Some(edit));
        })
    }

    /// Removes paragraphs that are one, whole.
    pub(super) fn track_removal(&mut self, ids: &[BlockId], by: &Stamp) -> Result<(), EditError> {
        // The last of a story or cell goes with the mark of the one before,
        // and leaves its own.
        let last = ids[ids.len() - 1];
        if self.doc.joinable_after(last).is_none()
            && let Some(before) = self.doc.joinable_before(ids[0])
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
        let stays = |block: &&Block| {
            let paragraph = block.as_paragraph();
            paragraph.is_some_and(|paragraph| {
                paragraph.mark_deleted().is_none() || !paragraph.shows_nothing(View::Final)
            })
        };
        let is_other = |block: &&Block| match cell {
            Some(cell) => cell_of(block) == Some(cell),
            None => !block.is_boundary(),
        };
        let blocks = self.doc.all_blocks();
        let mut after = blocks[place + ids.len()..].iter().take_while(is_other);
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
