use crate::{
    Block, BlockContent, BlockId, Document, EditError, IMAGE_CHAR, ImageData, ImageId, InlineImage,
    ListDef, ListId, ListRef, Metadata, PageSetup, Paragraph, Position, Range, RunProps, Style,
    StyleId,
};
use serde::{Deserialize, Serialize};

/// Who made a change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// The person editing the document.
    #[default]
    User,
    /// Kernova's built-in AI assistant.
    Ai,
    /// An external agent connected over MCP.
    Mcp,
    /// Kernova itself, such as a migration or an automatic fix.
    System,
}

/// One reversible change. Each step records the state it replaces, so
/// [`Step::inverted`] undoes it exactly.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Replaces `removed`, the blocks starting at `index`, with `inserted`.
    ReplaceBlocks {
        index: usize,
        removed: Vec<Block>,
        inserted: Vec<Block>,
    },
    SetPage {
        old: PageSetup,
        new: PageSetup,
    },
    SetMeta {
        old: Box<Metadata>,
        new: Box<Metadata>,
    },
    /// Adds (`old` is `None`), changes or removes (`new` is `None`) a style.
    SetStyle {
        id: StyleId,
        old: Option<Box<Style>>,
        new: Option<Box<Style>>,
    },
    /// Adds, changes or removes a list definition.
    SetList {
        id: ListId,
        old: Option<ListDef>,
        new: Option<ListDef>,
    },
    /// Adds or removes a picture.
    SetImage {
        id: ImageId,
        old: Option<Box<ImageData>>,
        new: Option<Box<ImageData>>,
    },
}

impl Step {
    pub fn inverted(&self) -> Step {
        match self {
            Step::ReplaceBlocks {
                index,
                removed,
                inserted,
            } => Step::ReplaceBlocks {
                index: *index,
                removed: inserted.clone(),
                inserted: removed.clone(),
            },
            Step::SetPage { old, new } => Step::SetPage {
                old: *new,
                new: *old,
            },
            Step::SetMeta { old, new } => Step::SetMeta {
                old: new.clone(),
                new: old.clone(),
            },
            Step::SetStyle { id, old, new } => Step::SetStyle {
                id: id.clone(),
                old: new.clone(),
                new: old.clone(),
            },
            Step::SetList { id, old, new } => Step::SetList {
                id: *id,
                old: new.clone(),
                new: old.clone(),
            },
            Step::SetImage { id, old, new } => Step::SetImage {
                id: *id,
                old: new.clone(),
                new: old.clone(),
            },
        }
    }
}

/// The steps of one edit, applied together and undone together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transaction {
    pub origin: Origin,
    pub steps: Vec<Step>,
    /// The selection before the edit, so undoing it can restore the
    /// selection. Editors fill this in; [`Document::edit`] leaves it `None`.
    pub selection_before: Option<Range>,
    /// The selection after the edit, restored by redo.
    pub selection_after: Option<Range>,
}

impl Transaction {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The transaction that undoes this one.
    pub fn inverted(&self) -> Transaction {
        Transaction {
            origin: self.origin,
            steps: self.steps.iter().rev().map(Step::inverted).collect(),
            selection_before: self.selection_after,
            selection_after: self.selection_before,
        }
    }

    /// Ids of the blocks this transaction wrote, in the order it wrote them,
    /// without repeats. Some may have been removed again by a later step.
    pub fn written_blocks(&self) -> Vec<BlockId> {
        let mut ids = Vec::new();
        for step in &self.steps {
            if let Step::ReplaceBlocks { inserted, .. } = step {
                for block in inserted {
                    if !ids.contains(&block.id) {
                        ids.push(block.id);
                    }
                }
            }
        }
        ids
    }

    /// Where `at`, a position from before this transaction, ends up in
    /// `doc`, the document this transaction left.
    ///
    /// Each step is followed in turn. Text kept around the position keeps it
    /// in place: an edit earlier in the paragraph shifts it, one later leaves
    /// it. A position inside text a step replaced moves to the end of the
    /// replacement, and one in a removed paragraph moves to the end of what
    /// replaced that paragraph, or to the start of the paragraph that
    /// followed it.
    pub fn map_position(&self, doc: &Document, at: Position) -> Position {
        let mut mapped = Some(at);
        let mut gone_at = None;
        for step in &self.steps {
            let Step::ReplaceBlocks {
                index,
                removed,
                inserted,
            } = step
            else {
                continue;
            };
            let Some(pos) = mapped else {
                break;
            };
            let Some(old) = removed.iter().find(|block| block.id == pos.block) else {
                continue;
            };
            mapped = match inserted.iter().find(|block| block.id == pos.block) {
                Some(new) => Some(Position::new(
                    pos.block,
                    map_offset(&block_text(old), &block_text(new), pos.offset),
                )),
                None => match inserted.last() {
                    Some(last) => Some(Position::new(last.id, block_text(last).len())),
                    None => {
                        gone_at = Some(*index);
                        None
                    }
                },
            };
        }
        match mapped {
            Some(pos) if doc.paragraph(pos.block).is_some() => clamp_to_paragraph(doc, pos),
            _ => match gone_at {
                Some(index) if index < doc.blocks().len() => {
                    Position::new(doc.blocks()[index].id, 0)
                }
                Some(_) => doc.end(),
                None => doc.start(),
            },
        }
    }
}

fn block_text(block: &Block) -> String {
    block
        .as_paragraph()
        .map(Paragraph::text)
        .unwrap_or_default()
}

/// Moves a byte offset in `old` to the same place in `new`, taking the text
/// the two share at their start and end as unchanged.
fn map_offset(old: &str, new: &str, offset: usize) -> usize {
    let offset = offset.min(old.len());
    let prefix: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let suffix: usize = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    if offset <= prefix {
        offset
    } else if offset >= old.len() - suffix {
        new.len() - (old.len() - offset)
    } else {
        new.len() - suffix
    }
}

/// The position itself if it is valid, or the nearest character boundary
/// before it in the same paragraph.
fn clamp_to_paragraph(doc: &Document, pos: Position) -> Position {
    let Some(paragraph) = doc.paragraph(pos.block) else {
        return doc.start();
    };
    let mut offset = pos.offset.min(paragraph.len());
    while !paragraph.is_char_boundary(offset) {
        offset -= 1;
    }
    Position::new(pos.block, offset)
}

impl Document {
    /// Makes an edit. The closure changes the document through [`Tx`]; if it
    /// returns an error, every change it made is rolled back.
    ///
    /// Returns the closure's result and the transaction to record in
    /// [`History`](crate::History).
    pub fn edit<T>(
        &mut self,
        origin: Origin,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<(T, Transaction), EditError> {
        let mut tx = Tx {
            doc: self,
            steps: Vec::new(),
        };
        match f(&mut tx) {
            Ok(value) => Ok((
                value,
                Transaction {
                    origin,
                    steps: tx.steps,
                    selection_before: None,
                    selection_after: None,
                },
            )),
            Err(error) => {
                let steps = std::mem::take(&mut tx.steps);
                self.rollback(&steps);
                Err(error)
            }
        }
    }

    /// Applies a recorded transaction, such as an undo. If a step does not
    /// match the document, nothing is changed.
    pub fn apply(&mut self, transaction: &Transaction) -> Result<(), EditError> {
        for (applied, step) in transaction.steps.iter().enumerate() {
            if let Err(error) = self.apply_step(step) {
                self.rollback(&transaction.steps[..applied]);
                return Err(error);
            }
        }
        Ok(())
    }

    fn rollback(&mut self, applied: &[Step]) {
        for step in applied.iter().rev() {
            self.apply_step(&step.inverted())
                .expect("the inverse of an applied step applies");
        }
    }

    fn apply_step(&mut self, step: &Step) -> Result<(), EditError> {
        match step {
            Step::ReplaceBlocks {
                index,
                removed,
                inserted,
            } => {
                let blocks = self.blocks();
                let end = index
                    .checked_add(removed.len())
                    .filter(|&end| end <= blocks.len())
                    .ok_or(EditError::Mismatch)?;
                if blocks[*index..end] != removed[..] {
                    return Err(EditError::Mismatch);
                }
                if blocks.len() - removed.len() + inserted.len() == 0 {
                    return Err(EditError::LastBlock);
                }
                let outside = blocks[..*index].iter().chain(&blocks[end..]);
                for block in outside {
                    if inserted.iter().any(|new| new.id == block.id) {
                        return Err(EditError::Mismatch);
                    }
                }
                self.blocks_mut()
                    .splice(*index..end, inserted.iter().cloned());
                for block in inserted {
                    self.note_block_id(block.id);
                }
            }
            Step::SetPage { old, new } => {
                if self.page() != old {
                    return Err(EditError::Mismatch);
                }
                self.set_page_raw(*new);
            }
            Step::SetMeta { old, new } => {
                if self.meta() != &**old {
                    return Err(EditError::Mismatch);
                }
                self.set_meta_raw((**new).clone());
            }
            Step::SetStyle { id, old, new } => {
                if self.styles().get(id) != old.as_deref() {
                    return Err(EditError::Mismatch);
                }
                self.set_style_raw(id, new.as_deref().cloned());
            }
            Step::SetList { id, old, new } => {
                if self.list(*id) != old.as_ref() {
                    return Err(EditError::Mismatch);
                }
                self.set_list_raw(*id, new.clone());
            }
            Step::SetImage { id, old, new } => {
                if self.image(*id) != old.as_deref() {
                    return Err(EditError::Mismatch);
                }
                self.set_image_raw(*id, new.as_deref().cloned());
            }
        }
        Ok(())
    }
}

/// An edit in progress, handed to the closure of [`Document::edit`]. Each
/// method changes the document at once and records the step.
pub struct Tx<'a> {
    doc: &'a mut Document,
    steps: Vec<Step>,
}

impl Tx<'_> {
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
    /// it.
    pub fn insert_text_with(
        &mut self,
        at: Position,
        text: &str,
        props: RunProps,
    ) -> Result<Position, EditError> {
        let (index, paragraph) = self.doc.checked(at)?;
        if text.is_empty() {
            return Ok(at);
        }
        let mut paragraph = paragraph.clone();
        paragraph.insert(at.offset, text, props);
        self.doc.validate_paragraph(&paragraph)?;
        self.replace_paragraph(index, paragraph)?;
        Ok(Position::new(at.block, at.offset + text.len()))
    }

    /// Deletes the text in a range, joining the paragraphs at its ends, and
    /// returns where the range began.
    pub fn delete(&mut self, range: Range) -> Result<Position, EditError> {
        let (start, end) = self.doc.ordered(range)?;
        let (start_index, start_paragraph) = self.doc.checked(start)?;
        let (end_index, end_paragraph) = self.doc.checked(end)?;
        if start == end {
            return Ok(start);
        }
        let mut joined = start_paragraph.clone();
        joined.delete(start.offset..joined.len());
        joined.append(end_paragraph.slice(end.offset..end_paragraph.len()));
        let id = start.block;
        self.replace(
            start_index,
            end_index - start_index + 1,
            vec![paragraph_block(id, joined)],
        )?;
        Ok(start)
    }

    /// Splits a paragraph in two, as Enter does, and returns the start of the
    /// second one. Splitting at the end gives the new paragraph the style's
    /// `next` style, so a heading is followed by body text.
    pub fn split_block(&mut self, at: Position) -> Result<Position, EditError> {
        let (index, paragraph) = self.doc.checked(at)?;
        let mut head = paragraph.clone();
        let at_end = at.offset == head.len();
        let tail_runs = head.split_off(at.offset);
        let style = at_end
            .then(|| self.doc.styles().get(&head.style)?.next.clone())
            .flatten()
            .unwrap_or_else(|| head.style.clone());
        let mut props = head.props.clone();
        props.page_break_before = None;
        let tail = Paragraph {
            style,
            props,
            list: head.list,
            runs: tail_runs,
        };
        let tail_block = self.new_block(tail);
        let tail_id = tail_block.id;
        self.replace(index, 1, vec![paragraph_block(at.block, head), tail_block])?;
        Ok(Position::new(tail_id, 0))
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
        let current = &self.doc.blocks()[start_index..=end_index];
        let mut changed = current.to_vec();
        for (index, block) in (start_index..).zip(&mut changed) {
            if let Some(paragraph) = block.as_paragraph_mut() {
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
                paragraph.format(from..to, &mut f);
                self.doc.validate_paragraph(paragraph)?;
            }
        }
        if changed[..] == *current {
            return Ok(());
        }
        self.replace(start_index, end_index - start_index + 1, changed)
    }

    /// Changes a paragraph as a whole: its style, formatting, list or runs.
    pub fn update_paragraph(
        &mut self,
        id: BlockId,
        f: impl FnOnce(&mut Paragraph),
    ) -> Result<(), EditError> {
        let index = self.doc.index_of(id).ok_or(EditError::BlockNotFound(id))?;
        let current = self.doc.blocks()[index]
            .as_paragraph()
            .ok_or(EditError::NotAParagraph(id))?;
        let mut paragraph = current.clone();
        f(&mut paragraph);
        paragraph.normalize();
        if paragraph == *current {
            return Ok(());
        }
        self.doc.validate_paragraph(&paragraph)?;
        self.replace_paragraph(index, paragraph)
    }

    pub fn set_paragraph_style(&mut self, id: BlockId, style: StyleId) -> Result<(), EditError> {
        self.update_paragraph(id, |paragraph| paragraph.style = style)
    }

    /// Puts a paragraph in a list, or takes it out with `None`.
    pub fn set_list(&mut self, id: BlockId, list: Option<ListRef>) -> Result<(), EditError> {
        self.update_paragraph(id, |paragraph| paragraph.list = list)
    }

    /// Inserts whole paragraphs after a block, or at the start with `None`,
    /// and returns their new ids.
    pub fn insert_paragraphs(
        &mut self,
        after: Option<BlockId>,
        paragraphs: Vec<Paragraph>,
    ) -> Result<Vec<BlockId>, EditError> {
        let index = match after {
            None => 0,
            Some(id) => self.doc.index_of(id).ok_or(EditError::BlockNotFound(id))? + 1,
        };
        for paragraph in &paragraphs {
            self.doc.validate_paragraph(paragraph)?;
        }
        if paragraphs.is_empty() {
            return Ok(Vec::new());
        }
        let blocks: Vec<Block> = paragraphs
            .into_iter()
            .map(|mut paragraph| {
                paragraph.normalize();
                self.new_block(paragraph)
            })
            .collect();
        let ids = blocks.iter().map(|block| block.id).collect();
        self.replace(index, 0, blocks)?;
        Ok(ids)
    }

    /// Removes a block. The last block of a document cannot be removed.
    pub fn remove_block(&mut self, id: BlockId) -> Result<(), EditError> {
        let index = self.doc.index_of(id).ok_or(EditError::BlockNotFound(id))?;
        if self.doc.blocks().len() == 1 {
            return Err(EditError::LastBlock);
        }
        self.replace(index, 1, Vec::new())
    }

    /// Pastes paragraphs at a position, as from the clipboard, and returns
    /// the position after the pasted content. The first paragraph's text joins
    /// the paragraph at `at`; the last one's text runs into the rest of it.
    pub fn insert_fragment(
        &mut self,
        at: Position,
        fragment: Vec<Paragraph>,
    ) -> Result<Position, EditError> {
        let (index, paragraph) = self.doc.checked(at)?;
        for pasted in &fragment {
            self.doc.validate_paragraph(pasted)?;
        }
        let mut head = paragraph.clone();
        let tail = head.split_off(at.offset);
        let mut pasted = fragment.into_iter();
        let Some(first) = pasted.next() else {
            return Ok(at);
        };
        head.append(first.runs);
        let mut middle: Vec<Paragraph> = pasted.collect();
        let Some(mut last) = middle.pop() else {
            let end = head.len();
            head.append(tail);
            self.replace_paragraph(index, head)?;
            return Ok(Position::new(at.block, end));
        };
        last.normalize();
        let end = last.len();
        last.append(tail);
        let mut blocks = vec![paragraph_block(at.block, head)];
        for mut paragraph in middle {
            paragraph.normalize();
            blocks.push(self.new_block(paragraph));
        }
        let last_block = self.new_block(last);
        let last_id = last_block.id;
        blocks.push(last_block);
        self.replace(index, 1, blocks)?;
        Ok(Position::new(last_id, end))
    }

    pub fn set_page(&mut self, page: PageSetup) -> Result<(), EditError> {
        let old = *self.doc.page();
        if old == page {
            return Ok(());
        }
        self.push(Step::SetPage { old, new: page })
    }

    pub fn set_meta(&mut self, meta: Metadata) -> Result<(), EditError> {
        let old = self.doc.meta().clone();
        if old == meta {
            return Ok(());
        }
        self.push(Step::SetMeta {
            old: Box::new(old),
            new: Box::new(meta),
        })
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
        if old.as_ref() == Some(&style) {
            return Ok(());
        }
        self.push(Step::SetStyle {
            id: style.id.clone(),
            old: old.map(Box::new),
            new: Some(Box::new(style)),
        })
    }

    /// Adds a list definition and returns its id.
    pub fn define_list(&mut self, list: ListDef) -> Result<ListId, EditError> {
        let id = self.doc.next_list_id();
        self.push(Step::SetList {
            id,
            old: None,
            new: Some(list),
        })?;
        Ok(id)
    }

    /// Adds a picture for images to show, and returns its id.
    pub fn add_image(&mut self, image: ImageData) -> Result<ImageId, EditError> {
        let id = self.doc.next_image_id();
        self.push(Step::SetImage {
            id,
            old: None,
            new: Some(Box::new(image)),
        })?;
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
        props.image = Some(image);
        self.insert_text_with(at, &IMAGE_CHAR.to_string(), props)
    }

    /// Changes an existing list definition.
    pub fn update_list(&mut self, id: ListId, list: ListDef) -> Result<(), EditError> {
        let old = self
            .doc
            .list(id)
            .cloned()
            .ok_or(EditError::UnknownList(id))?;
        if old == list {
            return Ok(());
        }
        self.push(Step::SetList {
            id,
            old: Some(old),
            new: Some(list),
        })
    }

    fn push(&mut self, step: Step) -> Result<(), EditError> {
        self.doc.apply_step(&step)?;
        self.steps.push(step);
        Ok(())
    }

    fn replace(
        &mut self,
        index: usize,
        count: usize,
        inserted: Vec<Block>,
    ) -> Result<(), EditError> {
        let removed = self.doc.blocks()[index..index + count].to_vec();
        self.push(Step::ReplaceBlocks {
            index,
            removed,
            inserted,
        })
    }

    fn replace_paragraph(&mut self, index: usize, paragraph: Paragraph) -> Result<(), EditError> {
        let id = self.doc.blocks()[index].id;
        self.replace(index, 1, vec![paragraph_block(id, paragraph)])
    }

    fn new_block(&mut self, paragraph: Paragraph) -> Block {
        paragraph_block(self.doc.alloc_block_id(), paragraph)
    }
}

fn paragraph_block(id: BlockId, paragraph: Paragraph) -> Block {
    Block {
        id,
        content: BlockContent::Paragraph(paragraph),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{History, ListKind, Run};

    fn doc_with(lines: &[&str]) -> Document {
        let mut builder = Document::builder();
        for line in lines {
            builder.push(Paragraph::with_text(*line));
        }
        builder.build()
    }

    fn ids(doc: &Document) -> Vec<BlockId> {
        doc.blocks().iter().map(|block| block.id).collect()
    }

    fn bold() -> RunProps {
        RunProps {
            bold: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn typing_records_undoable_steps() {
        let mut doc = Document::new();
        let mut history = History::default();
        let start = doc.start();
        let (end, tx) = doc
            .edit(Origin::User, |tx| tx.insert_text(start, "你好"))
            .unwrap();
        assert_eq!(end.offset, 6);
        assert_eq!(doc.plain_text(), "你好");
        history.record(tx);

        history.undo(&mut doc).unwrap();
        assert_eq!(doc.plain_text(), "");
        history.redo(&mut doc).unwrap();
        assert_eq!(doc.plain_text(), "你好");
    }

    #[test]
    fn delete_across_blocks_joins_them_and_undo_restores_them() {
        let mut doc = doc_with(&["first", "second", "third"]);
        let before = doc.clone();
        let [a, _, c] = ids(&doc)[..] else { panic!() };
        let range = Range::new(Position::new(c, 2), Position::new(a, 3));
        let (at, tx) = doc.edit(Origin::User, |tx| tx.delete(range)).unwrap();
        assert_eq!(at, Position::new(a, 3));
        assert_eq!(doc.plain_text(), "firird");
        assert_eq!(ids(&doc), vec![a]);

        doc.apply(&tx.inverted()).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn split_at_end_of_heading_starts_body_text() {
        let mut builder = Document::builder();
        builder.push(Paragraph::with_text("Title").with_style(StyleId::heading(1)));
        let mut doc = builder.build();
        let end = doc.end();
        let (next, _) = doc.edit(Origin::User, |tx| tx.split_block(end)).unwrap();
        let new = doc.paragraph(next.block).unwrap();
        assert_eq!(new.style, StyleId::NORMAL);
        assert!(new.is_empty());

        let first = doc.start().block;
        let middle = Position::new(first, 2);
        let (next, _) = doc.edit(Origin::User, |tx| tx.split_block(middle)).unwrap();
        assert_eq!(doc.paragraph(first).unwrap().text(), "Ti");
        let tail = doc.paragraph(next.block).unwrap();
        assert_eq!(tail.text(), "tle");
        assert_eq!(tail.style, StyleId::heading(1));
    }

    #[test]
    fn format_across_blocks() {
        let mut doc = doc_with(&["abc", "def"]);
        let [a, b] = ids(&doc)[..] else { panic!() };
        let range = Range::new(Position::new(a, 1), Position::new(b, 2));
        doc.edit(Origin::User, |tx| {
            tx.format_text(range, |props| props.bold = Some(true))
        })
        .unwrap();
        assert_eq!(
            doc.paragraph(a).unwrap().runs,
            vec![Run::new("a"), Run::styled("bc", bold())]
        );
        assert_eq!(
            doc.paragraph(b).unwrap().runs,
            vec![Run::styled("de", bold()), Run::new("f")]
        );

        let (_, noop) = doc
            .edit(Origin::User, |tx| {
                tx.format_text(range, |props| props.bold = Some(true))
            })
            .unwrap();
        assert!(noop.is_empty());
    }

    #[test]
    fn failed_edit_rolls_back() {
        let mut doc = doc_with(&["keep"]);
        let before = doc.clone();
        let start = doc.start();
        let result = doc.edit(Origin::Ai, |tx| {
            tx.insert_text(start, "changed ")?;
            tx.split_block(start)?;
            tx.set_paragraph_style(start.block, StyleId::new("Missing"))
        });
        assert_eq!(
            result.unwrap_err(),
            EditError::UnknownStyle(StyleId::new("Missing"))
        );
        assert_eq!(doc, before);
    }

    #[test]
    fn rejects_positions_inside_a_character() {
        let mut doc = doc_with(&["中"]);
        let block = doc.start().block;
        let error = doc
            .edit(Origin::User, |tx| {
                tx.insert_text(Position::new(block, 1), "x")
            })
            .unwrap_err();
        assert_eq!(error, EditError::InvalidPosition { block, offset: 1 });
        let missing = BlockId(999);
        let error = doc
            .edit(Origin::User, |tx| {
                tx.insert_text(Position::new(missing, 0), "x")
            })
            .unwrap_err();
        assert_eq!(error, EditError::BlockNotFound(missing));
    }

    #[test]
    fn paste_fragment_into_the_middle_of_a_paragraph() {
        let mut doc = doc_with(&["HeadTail"]);
        let block = doc.start().block;
        let fragment = vec![
            Paragraph::with_text("1"),
            Paragraph::with_text("2").with_style(StyleId::QUOTE),
            Paragraph::with_text("3"),
        ];
        let (end, _) = doc
            .edit(Origin::User, |tx| {
                tx.insert_fragment(Position::new(block, 4), fragment)
            })
            .unwrap();
        assert_eq!(doc.plain_text(), "Head1\n2\n3Tail");
        assert_eq!(end.offset, 1);
        assert_eq!(doc.paragraph(end.block).unwrap().text(), "3Tail");
        assert_eq!(doc.blocks()[0].id, block);
        assert_eq!(
            doc.blocks()[1].as_paragraph().unwrap().style,
            StyleId::QUOTE
        );

        let (end, _) = doc
            .edit(Origin::User, |tx| {
                tx.insert_fragment(Position::new(block, 0), vec![Paragraph::with_text(">")])
            })
            .unwrap();
        assert_eq!(end, Position::new(block, 1));
        assert_eq!(doc.paragraph(block).unwrap().text(), ">Head1");
    }

    #[test]
    fn copy_fragment_round_trips_through_paste() {
        let mut doc = doc_with(&["one", "two", "three"]);
        let [a, _, c] = ids(&doc)[..] else { panic!() };
        let range = Range::new(Position::new(a, 1), Position::new(c, 2));
        let fragment = doc.copy_fragment(range).unwrap();
        let texts: Vec<String> = fragment.iter().map(Paragraph::text).collect();
        assert_eq!(texts, ["ne", "two", "th"]);

        let end = doc.end();
        doc.edit(Origin::User, |tx| tx.insert_fragment(end, fragment))
            .unwrap();
        assert_eq!(doc.plain_text(), "one\ntwo\nthreene\ntwo\nth");
    }

    #[test]
    fn insert_and_remove_blocks() {
        let mut doc = doc_with(&["only"]);
        let first = doc.start().block;
        let (new_ids, _) = doc
            .edit(Origin::Mcp, |tx| {
                tx.insert_paragraphs(
                    Some(first),
                    vec![Paragraph::with_text("a"), Paragraph::with_text("b")],
                )
            })
            .unwrap();
        assert_eq!(doc.plain_text(), "only\na\nb");
        doc.edit(Origin::Mcp, |tx| {
            tx.remove_block(first)?;
            tx.remove_block(new_ids[0])
        })
        .unwrap();
        assert_eq!(doc.plain_text(), "b");
        let error = doc
            .edit(Origin::Mcp, |tx| tx.remove_block(new_ids[1]))
            .unwrap_err();
        assert_eq!(error, EditError::LastBlock);
    }

    #[test]
    fn lists_must_be_defined_before_use() {
        let mut doc = doc_with(&["item"]);
        let block = doc.start().block;
        let missing = ListRef {
            list: ListId(5),
            level: 0,
        };
        assert_eq!(
            doc.edit(Origin::User, |tx| tx.set_list(block, Some(missing)))
                .unwrap_err(),
            EditError::UnknownList(ListId(5))
        );
        let (list, _) = doc
            .edit(Origin::User, |tx| {
                let list = tx.define_list(ListDef::ordered(1))?;
                tx.set_list(block, Some(ListRef { list, level: 1 }))?;
                Ok(list)
            })
            .unwrap();
        assert_eq!(doc.list(list).unwrap().kind, ListKind::Ordered);
        assert_eq!(doc.paragraph(block).unwrap().list.unwrap().level, 1);
    }

    #[test]
    fn stale_transactions_are_rejected_whole() {
        let mut doc = doc_with(&["abc"]);
        let start = doc.start();
        let (_, first) = doc
            .edit(Origin::User, |tx| tx.insert_text(start, "x"))
            .unwrap();
        doc.edit(Origin::User, |tx| tx.insert_text(start, "y"))
            .unwrap();
        let snapshot = doc.clone();
        assert_eq!(doc.apply(&first.inverted()), Err(EditError::Mismatch));
        assert_eq!(doc, snapshot);
    }

    #[test]
    fn document_settings_are_undoable() {
        let mut doc = Document::new();
        let before = doc.clone();
        let (_, tx) = doc
            .edit(Origin::User, |tx| {
                tx.set_page(PageSetup::letter())?;
                tx.set_meta(Metadata {
                    title: Some("Report".into()),
                    ..Default::default()
                })?;
                let mut style = Style::paragraph(StyleId::new("Note"), "Note");
                style.run.italic = Some(true);
                tx.set_style(style)
            })
            .unwrap();
        assert_eq!(*doc.page(), PageSetup::letter());
        assert!(doc.styles().contains(&StyleId::new("Note")));
        doc.apply(&tx.inverted()).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn style_kind_cannot_change() {
        let mut doc = Document::new();
        let error = doc
            .edit(Origin::User, |tx| {
                tx.set_style(Style::character(StyleId::NORMAL, "Normal"))
            })
            .unwrap_err();
        assert!(matches!(error, EditError::WrongStyleKind { .. }));
    }

    #[test]
    fn written_blocks_lists_each_block_once() {
        let mut doc = doc_with(&["a"]);
        let start = doc.start();
        let (next, tx) = doc
            .edit(Origin::Ai, |tx| {
                let at = tx.insert_text(start, "b")?;
                let next = tx.split_block(at)?;
                tx.insert_text(next, "c")?;
                Ok(next)
            })
            .unwrap();
        assert_eq!(tx.origin, Origin::Ai);
        assert_eq!(tx.written_blocks(), vec![start.block, next.block]);
    }

    #[test]
    fn mapped_position_follows_its_text() {
        let mut doc = doc_with(&["你好世界", "second"]);
        let first = doc.blocks()[0].id;
        let cursor = Position::new(first, "你好".len());

        // Text inserted before the cursor shifts it; text after leaves it.
        let (_, tx) = doc
            .edit(Origin::Mcp, |tx| {
                tx.insert_text(Position::new(first, 0), "说：")?;
                tx.insert_text(Position::new(first, "说：你好世界".len()), "！")
            })
            .unwrap();
        assert_eq!(
            tx.map_position(&doc, cursor),
            Position::new(first, "说：你好".len())
        );

        // Paragraphs inserted above leave the cursor in its paragraph.
        let cursor = Position::new(first, 3);
        let (_, tx) = doc
            .edit(Origin::Mcp, |tx| {
                tx.insert_paragraphs(None, vec![Paragraph::with_text("above")])
            })
            .unwrap();
        assert_eq!(tx.map_position(&doc, cursor), cursor);
    }

    #[test]
    fn mapped_position_inside_replaced_text_moves_to_its_end() {
        let mut doc = doc_with(&["one two three"]);
        let id = doc.blocks()[0].id;
        let (_, tx) = doc
            .edit(Origin::Ai, |tx| {
                tx.update_paragraph(id, |paragraph| {
                    paragraph.delete(4..7);
                    paragraph.insert(4, "2", RunProps::default());
                })
            })
            .unwrap();
        assert_eq!(doc.plain_text(), "one 2 three");
        assert_eq!(
            tx.map_position(&doc, Position::new(id, 5)),
            Position::new(id, 5)
        );
        assert_eq!(
            tx.map_position(&doc, Position::new(id, 9)),
            Position::new(id, 7)
        );
    }

    #[test]
    fn mapped_position_in_a_removed_paragraph_moves_to_the_next() {
        let mut doc = doc_with(&["a", "b", "c"]);
        let ids = ids(&doc);
        let (_, tx) = doc.edit(Origin::Mcp, |tx| tx.remove_block(ids[1])).unwrap();
        assert_eq!(
            tx.map_position(&doc, Position::new(ids[1], 1)),
            Position::new(ids[2], 0)
        );

        let (_, tx) = doc.edit(Origin::Mcp, |tx| tx.remove_block(ids[2])).unwrap();
        assert_eq!(tx.map_position(&doc, Position::new(ids[2], 0)), doc.end());
    }

    #[test]
    fn images_are_inserted_typed_around_and_undone() {
        let mut doc = doc_with(&["前后"]);
        let id = doc.blocks()[0].id;
        let data = ImageData::from_bytes(crate::image::tests::tiny_png()).unwrap();
        let before = doc.clone();
        let mut history = History::default();
        let (image, tx) = doc
            .edit(Origin::Mcp, |tx| {
                let image = tx.add_image(data.clone())?;
                let shown = InlineImage {
                    image,
                    width: 30.0,
                    height: 20.0,
                };
                tx.insert_image(Position::new(id, "前".len()), shown)?;
                Ok(image)
            })
            .unwrap();
        history.record(tx);
        let paragraph = doc.paragraph(id).unwrap();
        assert_eq!(paragraph.text(), format!("前{IMAGE_CHAR}后"));
        assert_eq!(
            paragraph.images().collect::<Vec<_>>(),
            vec![(
                "前".len(),
                InlineImage {
                    image,
                    width: 30.0,
                    height: 20.0
                }
            )]
        );
        assert_eq!(
            doc.referenced_images().into_iter().collect::<Vec<_>>(),
            [image]
        );

        // Text typed after an image does not become one.
        let after = Position::new(id, "前".len() + IMAGE_CHAR.len_utf8());
        doc.edit(Origin::User, |tx| tx.insert_text(after, "中"))
            .unwrap();
        let paragraph = doc.paragraph(id).unwrap();
        assert_eq!(paragraph.images().count(), 1);
        assert_eq!(paragraph.text(), format!("前{IMAGE_CHAR}中后"));

        // A paragraph showing a picture the document lacks is refused.
        let missing = Paragraph::new().with_run(Run::styled(
            IMAGE_CHAR.to_string(),
            RunProps {
                image: Some(InlineImage {
                    image: ImageId(99),
                    width: 1.0,
                    height: 1.0,
                }),
                ..Default::default()
            },
        ));
        let error = doc
            .edit(Origin::Mcp, |tx| tx.insert_paragraphs(None, vec![missing]))
            .unwrap_err();
        assert_eq!(error, EditError::UnknownImage(ImageId(99)));

        let mut doc = before.clone();
        let (_, tx) = doc
            .edit(Origin::Mcp, |tx| tx.add_image(data.clone()))
            .unwrap();
        let mut history = History::default();
        history.record(tx);
        history.undo(&mut doc).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn text_given_an_image_keeps_it_only_on_image_characters() {
        let image = InlineImage {
            image: ImageId(1),
            width: 1.0,
            height: 1.0,
        };
        let mut paragraph = Paragraph::new();
        paragraph.push(Run::styled(
            format!("a{IMAGE_CHAR}b"),
            RunProps {
                image: Some(image),
                bold: Some(true),
                ..Default::default()
            },
        ));
        let shown: Vec<(String, bool)> = paragraph
            .runs
            .iter()
            .map(|run| (run.text.clone(), run.props.image.is_some()))
            .collect();
        assert_eq!(
            shown,
            [
                ("a".to_owned(), false),
                (IMAGE_CHAR.to_string(), true),
                ("b".to_owned(), false)
            ]
        );
        assert!(
            paragraph
                .runs
                .iter()
                .all(|run| run.props.bold == Some(true))
        );
    }
}
