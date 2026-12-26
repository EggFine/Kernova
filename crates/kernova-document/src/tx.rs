//! What an edit can do: [`Tx`].

mod sections;
mod tables;
mod tracking;

pub(crate) use tables::cell_paragraph;

use crate::diff::{format_step, paragraph_steps};
use crate::step::{Part, Setting, Step, format_of};
use crate::story::END;
use crate::{
    Attribute, Block, BlockContent, BlockId, CellRef, Change, Document, EditError, Field,
    IMAGE_CHAR, ImageData, ImageId, InlineImage, ListAttribute, ListDef, ListId, ListRef,
    MetaAttribute, Metadata, MoveId, Paragraph, ParagraphAttribute, ParagraphMark, Position, Range,
    Rare, Run, RunProps, Stamp, StoryId, Style, StyleAttribute, StyleId, StyleKind, TableId, Theme,
    ThemeAttribute, View,
};
use std::collections::BTreeSet;

/// An edit in progress, handed to the closure of [`Document::edit`]. Each
/// method changes the document at once and records the steps.
pub struct Tx<'a> {
    doc: &'a mut Document,
    steps: Vec<Step>,
    /// The tables a step changed, or put paragraphs next to, to be checked
    /// when the edit ends.
    tables: BTreeSet<TableId>,
    /// Who the changes are marked as made by, if they are tracked.
    author: Option<Stamp>,
    /// Set while something is moved, for the marks of its two ends to name.
    moving: Option<MoveId>,
}

impl<'a> Tx<'a> {
    pub(crate) fn new(doc: &'a mut Document) -> Self {
        Tx {
            doc,
            steps: Vec::new(),
            tables: BTreeSet::new(),
            author: None,
            moving: None,
        }
    }

    /// The same, with the changes tracked as made by someone.
    pub(crate) fn tracked_by(self, author: Stamp) -> Self {
        Tx {
            author: Some(author),
            ..self
        }
    }

    pub(crate) fn into_steps(self) -> Vec<Step> {
        self.steps
    }

    /// Ends the edit: puts a paragraph after a table that ends a story,
    /// and checks the tables that changed.
    pub(crate) fn finish(&mut self) -> Result<(), EditError> {
        let ends_in_table = |blocks: &[Block]| {
            let last = blocks.last();
            last.filter(|block| cell_of(block).is_some())
                .map(|last| last.id)
        };
        let mut ends = Vec::new();
        if !self.steps.is_empty() {
            ends.extend(ends_in_table(self.doc.blocks()));
        }
        // A story ends in a table only once an edit was made around it.
        for id in &self.tables {
            let table = self.doc.table_places(*id);
            let Some(end) = table.map(|places| places.end) else {
                continue;
            };
            if end > self.doc.blocks().len() && self.doc.story_end(end - 1) == end {
                ends.push(self.doc.all_blocks()[end - 1].id);
            }
        }
        for last in ends {
            self.end_after_table(last)?;
        }
        self.untracked(Self::drop_loose_comments)?;
        self.doc.validate_tables(&self.tables)
    }

    /// The steps recorded so far.
    pub(crate) fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The document as changed so far.
    pub fn doc(&self) -> &Document {
        self.doc
    }

    /// Inserts text with the formatting of the character before `at`, and
    /// returns the position after it.
    pub fn insert_text(&mut self, at: Position, text: &str) -> Result<Position, EditError> {
        let (_, paragraph) = self.doc.checked(at)?;
        let props = paragraph.props_at(at.offset);
        self.insert_text_with(at, text, props)
    }

    /// Inserts text with the given formatting, and returns the position after
    /// it. Tracked changes are no formatting.
    pub fn insert_text_with(
        &mut self,
        at: Position,
        text: &str,
        props: RunProps,
    ) -> Result<Position, EditError> {
        let props = RunProps {
            tracked: Default::default(),
            ..props
        };
        self.insert_runs(at, vec![Run::styled(text, props)])
    }

    /// Inserts runs of text, and returns the position after them.
    fn insert_runs(&mut self, at: Position, runs: Vec<Run>) -> Result<Position, EditError> {
        let in_body = self.doc.checked(at)?.0 < self.doc.blocks().len();
        // As a paragraph holds them.
        let mut inserted = Paragraph::new();
        inserted.append(self.runs_put_in(at, runs));
        self.drop_unknown_comments(&mut inserted, in_body);
        if inserted.is_empty() {
            return Ok(at);
        }
        self.doc.validate_runs(&inserted.runs)?;
        let end = Position::new(at.block, at.offset + inserted.len());
        self.push(Step::InsertText {
            at,
            runs: inserted.runs,
        })?;
        Ok(end)
    }

    /// Deletes the text in a range, joining the paragraphs at its ends, and
    /// returns where the range began. If nothing is left of the first, the
    /// joined paragraph is formatted as the last.
    ///
    /// Paragraphs of different table cells are not joined: a range over
    /// several cells empties the part of each that it covers. A table the
    /// range covers whole, with text beyond it, is removed.
    pub fn delete(&mut self, range: Range) -> Result<Position, EditError> {
        let (start, end) = self.doc.ordered(range)?;
        let (start_index, start_paragraph) = self.doc.checked(start)?;
        let (end_index, _) = self.doc.checked(end)?;
        if start == end {
            return Ok(start);
        }
        if let Some(by) = self.tracks(Some(start.block)) {
            self.track_deletion(start, end, &by)?;
            return Ok(start);
        }
        let blocks = &self.doc.all_blocks()[start_index..=end_index];
        if blocks
            .iter()
            .any(|block| cell_of(block) != start_paragraph.cell)
        {
            return self.delete_across_cells(start, end, start_index, end_index);
        }
        self.delete_and_join(start, end)?;
        Ok(start)
    }

    /// Deletes what is between two positions in order, whatever it is, and
    /// joins the paragraph of `end` to that of `start`.
    fn delete_and_join(&mut self, start: Position, end: Position) -> Result<(), EditError> {
        if start.block == end.block {
            return self.delete_text(start, end.offset);
        }
        let (start_index, first) = self.doc.checked(start)?;
        let first_len = first.len();
        let (end_index, _) = self.doc.checked(end)?;
        self.delete_text(start, first_len)?;
        self.delete_blocks(start_index + 1..end_index)?;
        self.delete_text(Position::new(end.block, 0), end.offset)?;
        let first = self.doc.checked(start)?.1;
        let is_nothing_left = first.shows_nothing(View::Final);
        self.join(start.block, end.block, is_nothing_left)
    }

    /// Deletes the text of a paragraph from `at` to the offset `to`.
    pub(crate) fn delete_text(&mut self, at: Position, to: usize) -> Result<(), EditError> {
        let (_, paragraph) = self.doc.checked(at)?;
        if to <= at.offset {
            return Ok(());
        }
        let runs = paragraph.slice(at.offset..to);
        self.push(Step::DeleteText { at, runs })
    }

    /// Splits a paragraph in two, as Enter does, and returns the start of the
    /// second one. Splitting at the end gives the new paragraph the style's
    /// `next` style, so a heading is followed by body text.
    pub fn split_block(&mut self, at: Position) -> Result<Position, EditError> {
        let (_, paragraph) = self.doc.checked(at)?;
        let mut format = format_of(paragraph);
        format.props.page_break_before = None;
        // A `next` naming a style the document lacks keeps the paragraph's
        // own style.
        let styles = self.doc.styles();
        let is_end = Paragraph {
            runs: paragraph.slice(at.offset..paragraph.len()),
            ..Paragraph::new()
        }
        .shows_nothing(View::Final);
        let next = is_end
            .then(|| styles.get(&paragraph.style)?.next.clone())
            .flatten()
            .filter(|next| {
                styles
                    .get(next)
                    .is_some_and(|s| s.kind == StyleKind::Paragraph)
            });
        if let Some(next) = next {
            format.style = next;
        }
        self.split(at, format, Rare::default())
    }

    /// Splits a paragraph, giving what comes after `at` the settings of
    /// `format`, and returns the start of it. The mark that ends the
    /// paragraph ends that part, and the first gets the new one, `mark`.
    fn split(
        &mut self,
        at: Position,
        mut format: Box<Paragraph>,
        mut mark: Rare<ParagraphMark>,
    ) -> Result<Position, EditError> {
        let paragraph = self.doc.checked(at)?.1;
        format.comments = Default::default();
        if let Some(by) = self.tracks(Some(at.block)) {
            let was = self.cut_was(paragraph, &format, &by);
            format.tracked.change(|tracked| tracked.was = was);
            mark.change(|mark| {
                mark.inserted = Some(by.into());
                mark.deleted = None;
            });
        }
        format.put_mark(&paragraph.mark());
        let tail = self.doc.alloc_block_id();
        self.push(Step::Split {
            at,
            tail,
            format,
            mark,
        })?;
        Ok(Position::new(tail, 0))
    }

    /// Changes the character formatting of the text in a range.
    pub fn format_text(
        &mut self,
        range: Range,
        mut f: impl FnMut(&mut RunProps),
    ) -> Result<(), EditError> {
        let (start, end) = self.doc.ordered(range)?;
        let (start_index, _) = self.doc.checked(start)?;
        let (end_index, _) = self.doc.checked(end)?;
        if start == end {
            return Ok(());
        }
        let mut steps = Vec::new();
        for (index, block) in (start_index..).zip(&self.doc.all_blocks()[start_index..=end_index]) {
            let Some(paragraph) = block.as_paragraph() else {
                continue;
            };
            let from = if index == start_index {
                start.offset
            } else {
                0
            };
            let to = if index == end_index {
                end.offset
            } else {
                paragraph.len()
            };
            let old = paragraph.slice(from..to);
            let mut changed = Paragraph::new();
            changed.append(self.reset_runs(block.id, old.clone(), &mut f));
            let new = changed.runs;
            self.doc.validate_runs(&new)?;
            steps.extend(format_step(Position::new(block.id, from), &old, &new));
        }
        self.push_all(steps)
    }

    /// Changes a paragraph as a whole: its style, formatting, list or runs.
    /// Text that stays the same keeps its place, for cursors in it and for
    /// others who change it at the same time.
    ///
    /// The paragraph is given as tracked changes leave it, without what was
    /// taken out.
    pub fn update_paragraph(
        &mut self,
        id: BlockId,
        f: impl FnOnce(&mut Paragraph),
    ) -> Result<(), EditError> {
        let block = self.doc.block(id).ok_or(EditError::BlockNotFound(id))?;
        let paragraph = block.as_paragraph().ok_or(EditError::NotAParagraph(id))?;
        match self.tracks(Some(id)).is_some() || paragraph.has_tracked() {
            true => self.update_shown(id, f),
            false => self.update_whole(id, f),
        }
    }

    /// Changes a paragraph with all that is in it, tracked changes too.
    pub(crate) fn update_whole(
        &mut self,
        id: BlockId,
        f: impl FnOnce(&mut Paragraph),
    ) -> Result<(), EditError> {
        let current = self.doc.paragraph(id);
        let current = current.ok_or(EditError::NotAParagraph(id))?;
        let mut paragraph = current.clone();
        f(&mut paragraph);
        paragraph.normalize();
        if paragraph == *current {
            return Ok(());
        }
        self.doc.validate_paragraph(&paragraph)?;
        // A section ends once.
        if let Some(section) = paragraph
            .section
            .filter(|_| paragraph.section != current.section)
        {
            return Err(EditError::UnknownSection(section));
        }
        let steps = paragraph_steps(id, current, &paragraph);
        self.push_all(steps)
    }

    pub fn set_paragraph_style(&mut self, id: BlockId, style: StyleId) -> Result<(), EditError> {
        self.update_paragraph(id, |paragraph| paragraph.style = style)
    }

    /// Puts a paragraph in a list, or takes it out with `None`.
    pub fn set_list(&mut self, id: BlockId, list: Option<ListRef>) -> Result<(), EditError> {
        self.update_paragraph(id, |paragraph| paragraph.list = list)
    }

    /// Inserts whole paragraphs after a block, or at the start with `None`,
    /// and returns their new ids. See [`StoryId::start`](crate::StoryId::start)
    /// for the start of a story.
    ///
    /// Where the mark that ends the block was taken out, they go after the
    /// paragraph it runs on in.
    pub fn insert_paragraphs(
        &mut self,
        after: Option<BlockId>,
        mut paragraphs: Vec<Paragraph>,
    ) -> Result<Vec<BlockId>, EditError> {
        if let Some(id) = after
            && (id == END || self.doc.place_of(id).is_none())
        {
            return Err(EditError::BlockNotFound(id));
        }
        let after = after.and_then(|id| self.one_with(id).pop());
        let story = after.and_then(|id| self.doc.story_of(id));
        let in_body = story.is_none_or(|story| story == StoryId::BODY);
        // Before a mark of these goes to the one they are put in after.
        for paragraph in &mut paragraphs {
            self.own_section(paragraph, in_body)?;
        }
        let paragraphs = self.paragraphs_put_in(after, paragraphs)?;
        let blocks = self.new_blocks(paragraphs, in_body)?;
        let ids = blocks.iter().map(|block| block.id).collect();
        self.insert_blocks(after, blocks)?;
        Ok(ids)
    }

    /// Checks paragraphs to put in, and gives each its id. Sections end only
    /// `in_body`.
    pub(crate) fn new_blocks(
        &mut self,
        mut paragraphs: Vec<Paragraph>,
        in_body: bool,
    ) -> Result<Vec<Block>, EditError> {
        for paragraph in &mut paragraphs {
            self.own_section(paragraph, in_body)?;
            self.drop_unknown_comments(paragraph, in_body);
            self.doc.validate_paragraph(paragraph)?;
        }
        let blocks = paragraphs.into_iter().map(|mut paragraph| {
            paragraph.normalize();
            self.new_block(BlockContent::Paragraph(paragraph))
        });
        Ok(blocks.collect())
    }

    /// Removes a block, and those it runs on in as the mark that ends it was
    /// taken out. The last block of the document or of a story cannot be
    /// removed.
    pub fn remove_block(&mut self, id: BlockId) -> Result<(), EditError> {
        let index = self.doc.place_of(id).ok_or(EditError::BlockNotFound(id))?;
        if self.doc.all_blocks()[index].is_boundary() {
            return Err(EditError::NotAParagraph(id));
        }
        let ids = self.one_with(id);
        if let Some(by) = self.tracks(Some(id)) {
            return self.track_removal(&ids, &by);
        }
        let blocks = self.doc.all_blocks();
        let is_in_story = |block: &&Block| !block.is_boundary();
        let before = blocks[..index].iter().rev().take_while(is_in_story);
        let after = blocks[index..].iter().take_while(is_in_story);
        if before.chain(after).all(|block| ids.contains(&block.id)) {
            return Err(EditError::LastBlock);
        }
        for id in ids.iter().rev() {
            let place = self
                .doc
                .place_of(*id)
                .ok_or(EditError::BlockNotFound(*id))?;
            self.delete_blocks(place..place + 1)?;
        }
        Ok(())
    }

    /// Moves the blocks from `first` to `last` to after a block that is none
    /// of them, or to the start with `None`. A table moves only whole, and
    /// blocks move only within their story. While changes are tracked, they
    /// stay, marked, and new ones are put in.
    pub fn move_blocks(
        &mut self,
        first: BlockId,
        last: BlockId,
        after: Option<BlockId>,
    ) -> Result<(), EditError> {
        let index = |id: BlockId| self.doc.place_of(id).ok_or(EditError::BlockNotFound(id));
        let (start, end) = (index(first)?, index(last)?);
        let (start, end) = (start.min(end), start.max(end));
        let blocks = self.doc.all_blocks();
        // A paragraph goes with those it is one with, and a table with its
        // rows that are taken out.
        let end_of = |id: BlockId| {
            let end = self.one_with(id).pop().map_or(Ok(0), index)?;
            Ok::<usize, EditError>(self.doc.with_hidden_rows(end).end - 1)
        };
        let range = self.doc.with_hidden_rows(start).start..end_of(blocks[end].id)? + 1;
        let to = after.map(end_of).transpose()?;
        if to.is_some_and(|to| range.contains(&to)) {
            return Err(EditError::Mismatch);
        }
        let goes_from = range.start.min(to.map_or(0, |to| to + 1));
        let goes_to = range.end.max(to.map_or(0, |to| to + 1));
        if blocks[goes_from..goes_to].iter().any(Block::is_boundary) {
            return Err(EditError::AcrossStories);
        }
        let mut before = blocks[..range.start].iter().rev();
        let before = before.find(|block| self.doc.is_left(block));
        let before = before.map(|block| block.id);
        let after_all = after.map(|after| self.one_with(after));
        if match (&after_all, before) {
            (None, None) => true,
            (Some(all), Some(before)) => all.contains(&before),
            _ => false,
        } {
            return Ok(());
        }
        let after = to.map(|to| blocks[to].id);
        if let Some(by) = self.tracks(Some(first)) {
            return self.track_move(range, after, &by);
        }
        let from = block_before(blocks, range.start);
        let blocks = blocks[range].iter().map(|block| block.id).collect();
        self.push(Step::MoveBlocks {
            blocks,
            from,
            to: after,
        })
    }

    /// Pastes paragraphs at a position, as from the clipboard, and returns
    /// the position after the pasted content. The first paragraph's text joins
    /// the paragraph at `at`; the last one's text runs into the rest of it.
    /// The pasted paragraphs go into the cell `at` is in, or into none.
    pub fn insert_fragment(
        &mut self,
        at: Position,
        mut fragment: Vec<Paragraph>,
    ) -> Result<Position, EditError> {
        let (index, paragraph) = self.doc.checked(at)?;
        let cell = paragraph.cell;
        let in_body = index < self.doc.blocks().len();
        if self.tracks(Some(at.block)).is_some() {
            fragment = tracking::accepted(fragment);
        }
        // Pasted text that all goes into one paragraph has no end of its own,
        // and no more has the last of several.
        if let Some(last) = fragment.last_mut() {
            last.section = None;
        }
        for pasted in &mut fragment {
            pasted.cell = cell;
            self.own_section(pasted, in_body)?;
            self.drop_unknown_comments(pasted, in_body);
            pasted.normalize();
            self.doc.validate_paragraph(pasted)?;
        }
        let mut middle = fragment.into_iter();
        let Some(first) = middle.next() else {
            return Ok(at);
        };
        let Some(last) = middle.next_back() else {
            return self.insert_runs(at, first.runs);
        };
        // What was after `at` goes on in the last paragraph pasted.
        let tail = self.split(at, format_of(&last), first.mark())?;
        self.insert_runs(at, first.runs)?;
        let blocks = self
            .paragraphs_put_in(Some(at.block), middle.collect())?
            .into_iter()
            .map(|paragraph| self.new_block(BlockContent::Paragraph(paragraph)))
            .collect();
        self.insert_blocks(Some(at.block), blocks)?;
        self.insert_runs(tail, last.runs)
    }

    /// Changes the theme. What follows it, colors and fonts, follows.
    pub fn set_theme(&mut self, theme: Theme) -> Result<(), EditError> {
        let changes = ThemeAttribute::changes(self.doc.theme(), &theme);
        self.set_all(changes, |change| Setting::Theme(Box::new(change)))
    }

    pub fn set_meta(&mut self, meta: Metadata) -> Result<(), EditError> {
        let changes = MetaAttribute::changes(self.doc.meta(), &meta);
        self.set_all(changes, Setting::Meta)
    }

    /// Adds a style or replaces the one with its id. A style's kind cannot
    /// change, and the style it is based on must exist.
    pub fn set_style(&mut self, style: Style) -> Result<(), EditError> {
        let old = self.doc.styles().get(&style.id).cloned();
        if let Some(old) = &old
            && old.kind != style.kind
        {
            return Err(EditError::WrongStyleKind {
                id: style.id,
                expected: old.kind,
            });
        }
        if let Some(base) = &style.based_on
            && !self.doc.styles().contains(base)
        {
            return Err(EditError::UnknownStyle(base.clone()));
        }
        // The style for the paragraph after this one must be a paragraph
        // style; this one may name itself.
        if let Some(next) = &style.next
            && *next != style.id
        {
            match self.doc.styles().get(next) {
                None => return Err(EditError::UnknownStyle(next.clone())),
                Some(found) if found.kind != StyleKind::Paragraph => {
                    return Err(EditError::WrongStyleKind {
                        id: next.clone(),
                        expected: StyleKind::Paragraph,
                    });
                }
                Some(_) => {}
            }
        }
        match old {
            None => self.push(Step::Add(Box::new(Part::Style(style)))),
            Some(old) => {
                let changes = StyleAttribute::changes(&old, &style);
                self.set_all(changes, |change| {
                    Setting::Style(style.id.clone(), Box::new(change))
                })
            }
        }
    }

    /// Adds a list definition and returns its id.
    pub fn define_list(&mut self, list: ListDef) -> Result<ListId, EditError> {
        let id = self.doc.alloc_list_id();
        self.push(Step::Add(Box::new(Part::List(id, list))))?;
        Ok(id)
    }

    /// Changes an existing list definition.
    pub fn update_list(&mut self, id: ListId, list: ListDef) -> Result<(), EditError> {
        let old = self.doc.list(id).ok_or(EditError::UnknownList(id))?;
        let changes = ListAttribute::changes(old, &list);
        self.set_all(changes, |change| Setting::List(id, change))
    }

    /// Adds a picture for images to show, and returns its id.
    pub fn add_image(&mut self, image: ImageData) -> Result<ImageId, EditError> {
        let id = self.doc.alloc_image_id();
        self.push(Step::Add(Box::new(Part::Image(id, image))))?;
        Ok(id)
    }

    /// Inserts an image at `at`, in the formatting of the text before it,
    /// and returns the position after it. Its picture must be in the
    /// document.
    pub fn insert_image(
        &mut self,
        at: Position,
        image: InlineImage,
    ) -> Result<Position, EditError> {
        let (_, paragraph) = self.doc.checked(at)?;
        let mut props = paragraph.props_at(at.offset);
        props.image = Some(Box::new(image));
        self.insert_text_with(at, &IMAGE_CHAR.to_string(), props)
    }

    /// Inserts a field at `at`, in the formatting of the text before it, and
    /// returns the position after it.
    pub fn insert_field(&mut self, at: Position, field: Field) -> Result<Position, EditError> {
        let (_, paragraph) = self.doc.checked(at)?;
        let mut props = paragraph.props_at(at.offset);
        props.field = Some(field);
        self.insert_text_with(at, &IMAGE_CHAR.to_string(), props)
    }

    /// Records a step for each change of a setting.
    pub(crate) fn set_all<A>(
        &mut self,
        changes: Vec<Change<A>>,
        setting: impl Fn(Change<A>) -> Setting,
    ) -> Result<(), EditError> {
        self.push_all(changes.into_iter().map(|change| Step::Set(setting(change))))
    }

    fn push_all(&mut self, steps: impl IntoIterator<Item = Step>) -> Result<(), EditError> {
        steps.into_iter().try_for_each(|step| self.push(step))
    }

    pub(crate) fn insert_blocks(
        &mut self,
        after: Option<BlockId>,
        blocks: Vec<Block>,
    ) -> Result<(), EditError> {
        match blocks.is_empty() {
            true => Ok(()),
            false => self.push(Step::InsertBlocks { after, blocks }),
        }
    }

    /// Removes the blocks of a range of indices.
    pub(crate) fn delete_blocks(&mut self, range: std::ops::Range<usize>) -> Result<(), EditError> {
        if range.is_empty() {
            return Ok(());
        }
        let blocks = self.doc.all_blocks();
        self.push(Step::DeleteBlocks {
            after: block_before(blocks, range.start),
            blocks: blocks[range].to_vec(),
        })
    }

    /// Makes a step's change and records it.
    pub(crate) fn push(&mut self, step: Step) -> Result<(), EditError> {
        self.note_tables(&step);
        self.doc.apply_step(&step)?;
        self.note_tables(&step);
        self.steps.push(step);
        Ok(())
    }

    /// Notes the tables a step may break, as the document is before or after
    /// it: those it changes the grid of, and those with paragraphs among or
    /// next to the ones it adds, removes, moves or gives another cell.
    fn note_tables(&mut self, step: &Step) {
        let doc = &*self.doc;
        let around = |id: Option<BlockId>| {
            let index = id.and_then(|id| doc.place_of(id));
            let next = index.map_or(0, |index| index + 1);
            [index, Some(next)]
                .into_iter()
                .flatten()
                .filter_map(|index| cell_of(doc.all_blocks().get(index)?))
        };
        let cells: Vec<CellRef> = match step {
            Step::Split { at, .. } | Step::Join { at, .. } => around(Some(at.block)).collect(),
            Step::InsertBlocks { after, blocks } | Step::DeleteBlocks { after, blocks } => {
                around(*after)
                    .chain(blocks.iter().filter_map(cell_of))
                    .collect()
            }
            Step::MoveBlocks { blocks, from, to } => {
                let moved = blocks.iter().flat_map(|id| around(Some(*id)));
                around(*from).chain(around(*to)).chain(moved).collect()
            }
            Step::Set(Setting::Paragraph(id, change)) => {
                match matches!(change.new, ParagraphAttribute::Cell(_)) {
                    true => doc.block(*id).and_then(cell_of).into_iter().collect(),
                    false => return,
                }
            }
            Step::Set(setting) => {
                self.tables.extend(setting.table());
                return;
            }
            Step::Add(part) | Step::Remove(part) => {
                if let Part::Table(id, _) = &**part {
                    self.tables.insert(*id);
                }
                return;
            }
            Step::InsertLines { table, .. } | Step::DeleteLines { table, .. } => {
                self.tables.insert(*table);
                return;
            }
            Step::InsertText { .. } | Step::DeleteText { .. } | Step::FormatText { .. } => return,
        };
        self.tables.extend(cells.into_iter().map(|cell| cell.table));
    }

    pub(crate) fn new_block(&mut self, content: BlockContent) -> Block {
        Block {
            id: self.doc.alloc_block_id(),
            content,
        }
    }
}

/// The block before the one at an index, if only one that starts a story.
pub(crate) fn block_before(blocks: &[Block], index: usize) -> Option<BlockId> {
    Some(blocks.get(index.checked_sub(1)?)?.id)
}

pub(crate) fn cell_of(block: &Block) -> Option<CellRef> {
    block.as_paragraph().and_then(|paragraph| paragraph.cell)
}
