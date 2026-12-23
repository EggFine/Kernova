//! The changes edits are made of, and making them.
//!
//! A [`Step`] says what it changed and nothing else: typing a letter records
//! the letter, not the paragraph. Places are given by the id of a block, not
//! by its index, so a step means the same whatever happens to other blocks.

use crate::attributes::{
    ColumnAttribute, CommentAttribute, ListAttribute, MetaAttribute, ParagraphAttribute,
    RowAttribute, RunAttribute, SectionAttribute, SettingsAttribute, StyleAttribute,
    TableAttribute, ThemeAttribute,
};
use crate::{
    Block, BlockContent, BlockId, Comment, Document, EditError, ImageData, ImageId, LineId,
    ListDef, ListId, Paragraph, ParagraphMark, Position, Rare, Run, Section, SectionId, StoryId,
    Style, StyleId, TableColumn, TableDef, TableId, TableRow,
};
use kernova_history::{Attribute, Change, make};

/// One reversible change. Each step holds what it takes to undo it, so
/// [`Step::inverted`] undoes it exactly.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Puts text into a paragraph.
    InsertText { at: Position, runs: Vec<Run> },
    /// Takes text out of a paragraph.
    DeleteText { at: Position, runs: Vec<Run> },
    /// Changes settings of text, for stretches of it one after the other
    /// from `at`.
    FormatText {
        at: Position,
        stretches: Vec<Stretch>,
    },
    /// Cuts a paragraph in two. The text after `at` stays as it is and
    /// becomes the text of the new block `tail`, right after the first,
    /// whose settings are those of `format`, a paragraph without text. The
    /// mark that ends the paragraph ends that one, and the first gets the
    /// new one, `mark`.
    Split {
        at: Position,
        tail: BlockId,
        format: Box<Paragraph>,
        mark: Rare<ParagraphMark>,
    },
    /// Undoes a split: joins the block `tail` to the end of the one before
    /// it, at `at`. `format` is what the settings of `tail` were, and `mark`
    /// the mark between the two, which goes.
    Join {
        at: Position,
        tail: BlockId,
        format: Box<Paragraph>,
        mark: Rare<ParagraphMark>,
    },
    /// Adds blocks after the block `after`, or before the first.
    InsertBlocks {
        after: Option<BlockId>,
        blocks: Vec<Block>,
    },
    /// Removes blocks, which stand after the block `after`.
    DeleteBlocks {
        after: Option<BlockId>,
        blocks: Vec<Block>,
    },
    /// Moves blocks that stand together from after one block to after
    /// another, which is none of them.
    MoveBlocks {
        blocks: Vec<BlockId>,
        from: Option<BlockId>,
        to: Option<BlockId>,
    },
    /// Changes one setting of something.
    Set(Setting),
    /// Adds something the text names: a style, a list, a picture, a table's
    /// grid or a section.
    Add(Box<Part>),
    /// Removes what `Add` adds.
    Remove(Box<Part>),
    /// Adds rows or columns to a table's grid, after the one named, or
    /// before the first. A merged cell they fall inside of grows.
    InsertLines {
        table: TableId,
        after: Option<LineId>,
        lines: Lines,
    },
    /// Removes rows or columns from a table's grid. A merged cell they are
    /// inside of shrinks; none may start or end at one.
    DeleteLines {
        table: TableId,
        after: Option<LineId>,
        lines: Lines,
    },
}

/// Text of `len` bytes that all changed the same settings in the same way,
/// or none.
#[derive(Clone, Debug, PartialEq)]
pub struct Stretch {
    pub len: usize,
    pub changes: Vec<Change<RunAttribute>>,
}

/// A changed setting, and what it is a setting of.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Paragraph(BlockId, Change<ParagraphAttribute>),
    Section(SectionId, Change<SectionAttribute>),
    Comment(StoryId, Change<CommentAttribute>),
    Document(Change<SettingsAttribute>),
    Theme(Box<Change<ThemeAttribute>>),
    Meta(Change<MetaAttribute>),
    Style(StyleId, Box<Change<StyleAttribute>>),
    List(ListId, Change<ListAttribute>),
    Table(TableId, Change<TableAttribute>),
    Row(TableId, LineId, Change<RowAttribute>),
    Column(TableId, LineId, Change<ColumnAttribute>),
    /// How far the merged cell that starts at a row and column reaches: to
    /// which row and column. `None` when it is not merged.
    Merge(TableId, (LineId, LineId), Change<Option<(LineId, LineId)>>),
}

/// Something the document keeps apart from its blocks, which they name.
#[derive(Clone, Debug, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "a step keeps it in a box")]
pub enum Part {
    Style(Style),
    List(ListId, ListDef),
    Image(ImageId, ImageData),
    Table(TableId, TableDef),
    Section(SectionId, Section),
    /// Who wrote a comment, and the like. Its text is a story.
    Comment(StoryId, Comment),
}

/// Rows or columns of a table's grid that stand together.
#[derive(Clone, Debug, PartialEq)]
pub enum Lines {
    Rows(Vec<TableRow>),
    Columns(Vec<TableColumn>),
}

impl Step {
    pub fn inverted(&self) -> Step {
        match self.clone() {
            Step::InsertText { at, runs } => Step::DeleteText { at, runs },
            Step::DeleteText { at, runs } => Step::InsertText { at, runs },
            Step::FormatText { at, stretches } => Step::FormatText {
                at,
                stretches: stretches
                    .into_iter()
                    .map(|stretch| Stretch {
                        len: stretch.len,
                        changes: stretch.changes.into_iter().map(Change::inverted).collect(),
                    })
                    .collect(),
            },
            Step::Split {
                at,
                tail,
                format,
                mark,
            } => Step::Join {
                at,
                tail,
                format,
                mark,
            },
            Step::Join {
                at,
                tail,
                format,
                mark,
            } => Step::Split {
                at,
                tail,
                format,
                mark,
            },
            Step::InsertBlocks { after, blocks } => Step::DeleteBlocks { after, blocks },
            Step::DeleteBlocks { after, blocks } => Step::InsertBlocks { after, blocks },
            Step::MoveBlocks { blocks, from, to } => Step::MoveBlocks {
                blocks,
                from: to,
                to: from,
            },
            Step::Set(setting) => Step::Set(setting.inverted()),
            Step::Add(part) => Step::Remove(part),
            Step::Remove(part) => Step::Add(part),
            Step::InsertLines {
                table,
                after,
                lines,
            } => Step::DeleteLines {
                table,
                after,
                lines,
            },
            Step::DeleteLines {
                table,
                after,
                lines,
            } => Step::InsertLines {
                table,
                after,
                lines,
            },
        }
    }
}

impl Setting {
    pub(crate) fn inverted(self) -> Setting {
        match self {
            Setting::Paragraph(id, change) => Setting::Paragraph(id, change.inverted()),
            Setting::Section(id, change) => Setting::Section(id, change.inverted()),
            Setting::Comment(id, change) => Setting::Comment(id, change.inverted()),
            Setting::Document(change) => Setting::Document(change.inverted()),
            Setting::Theme(change) => Setting::Theme(Box::new(change.inverted())),
            Setting::Meta(change) => Setting::Meta(change.inverted()),
            Setting::Style(id, change) => Setting::Style(id, Box::new(change.inverted())),
            Setting::List(id, change) => Setting::List(id, change.inverted()),
            Setting::Table(id, change) => Setting::Table(id, change.inverted()),
            Setting::Row(id, row, change) => Setting::Row(id, row, change.inverted()),
            Setting::Column(id, column, change) => Setting::Column(id, column, change.inverted()),
            Setting::Merge(id, cell, change) => Setting::Merge(id, cell, change.inverted()),
        }
    }
}

impl Lines {
    pub(crate) fn ids(&self) -> Vec<LineId> {
        match self {
            Lines::Rows(rows) => rows.iter().map(|row| row.id).collect(),
            Lines::Columns(columns) => columns.iter().map(|column| column.id).collect(),
        }
    }
}

/// The length of the text of runs, in bytes.
pub(crate) fn runs_len(runs: &[Run]) -> usize {
    runs.iter().map(|run| run.text.len()).sum()
}

/// A paragraph's settings without its text.
pub(crate) fn format_of(paragraph: &Paragraph) -> Box<Paragraph> {
    Box::new(Paragraph {
        style: paragraph.style.clone(),
        props: paragraph.props.clone(),
        list: paragraph.list,
        cell: paragraph.cell,
        section: paragraph.section,
        comments: paragraph.comments.clone(),
        tracked: paragraph.tracked.clone(),
        runs: Vec::new(),
    })
}

/// Makes a step's change, or gives [`EditError::Mismatch`] and changes
/// nothing if the document is not as the step expects.
impl Document {
    pub(crate) fn apply_step(&mut self, step: &Step) -> Result<(), EditError> {
        match step {
            Step::InsertText { at, runs } => {
                let paragraph = self.text_at(*at, 0)?;
                paragraph.insert_runs(at.offset, runs.iter().cloned());
            }
            Step::DeleteText { at, runs } => {
                let len = runs_len(runs);
                let paragraph = self.text_at(*at, len)?;
                let range = at.offset..at.offset + len;
                if !same_runs(&paragraph.slice(range.clone()), runs) {
                    return Err(EditError::Mismatch);
                }
                paragraph.delete(range);
            }
            Step::FormatText { at, stretches } => {
                let len = stretches.iter().map(|stretch| stretch.len).sum();
                let paragraph = self.text_at(*at, len)?;
                paragraph.change_format(at.offset, stretches)?;
            }
            Step::Split {
                at,
                tail,
                format,
                mark,
            } => {
                if self.place_of(*tail).is_some() || !format.runs.is_empty() {
                    return Err(EditError::Mismatch);
                }
                let paragraph = self.text_at(*at, 0)?;
                if paragraph.mark() != format.mark() {
                    return Err(EditError::Mismatch);
                }
                paragraph.put_mark(mark);
                let runs = paragraph.split_off(at.offset);
                let block = Block {
                    id: *tail,
                    content: BlockContent::Paragraph(Paragraph {
                        runs,
                        ..(**format).clone()
                    }),
                };
                self.insert_blocks(Some(at.block), vec![block])?;
            }
            Step::Join {
                at,
                tail,
                format,
                mark,
            } => {
                let index = self.place_of(at.block).ok_or(EditError::Mismatch)?;
                let fits = self.all_blocks().get(index + 1).is_some_and(|block| {
                    block.id == *tail && block.as_paragraph().is_some_and(|p| p.is_like(format))
                });
                let first = self.all_blocks()[index].as_paragraph();
                if !fits || !first.is_some_and(|p| p.len() == at.offset && p.mark() == *mark) {
                    return Err(EditError::Mismatch);
                }
                let removed = self.remove_blocks(index + 1..index + 2);
                let runs = removed.into_iter().map(|block| match block.content {
                    BlockContent::Paragraph(paragraph) => paragraph.runs,
                    BlockContent::Story(_) | BlockContent::End => Vec::new(),
                });
                let runs: Vec<Run> = runs.flatten().collect();
                let paragraph = self.text_at(*at, 0)?;
                paragraph.append(runs);
                paragraph.put_mark(&format.mark());
            }
            Step::InsertBlocks { after, blocks } => {
                self.insert_blocks(*after, blocks.clone())?;
            }
            Step::DeleteBlocks { after, blocks } => {
                let start = self.index_after(*after)?;
                let end = start + blocks.len();
                if self.all_blocks().get(start..end) != Some(&blocks[..]) {
                    return Err(EditError::Mismatch);
                }
                self.remove_blocks(start..end);
            }
            Step::MoveBlocks { blocks, from, to } => {
                let start = self.index_after(*from)?;
                let end = start + blocks.len();
                let stands = self.all_blocks().get(start..end).is_some_and(|found| {
                    found
                        .iter()
                        .map(|block| block.id)
                        .eq(blocks.iter().copied())
                });
                if !stands || to.is_some_and(|to| blocks.contains(&to)) {
                    return Err(EditError::Mismatch);
                }
                self.index_after(*to)?;
                let moved = self.remove_blocks(start..end);
                self.insert_blocks(*to, moved)?;
            }
            Step::Set(setting) => {
                if !self.apply_setting(setting) {
                    return Err(EditError::Mismatch);
                }
            }
            Step::Add(part) => self.add_part(part)?,
            Step::Remove(part) => self.remove_part(part)?,
            Step::InsertLines {
                table,
                after,
                lines,
            } => {
                let table = self.table_mut(*table).ok_or(EditError::Mismatch)?;
                table.insert_lines(*after, lines)?;
            }
            Step::DeleteLines {
                table,
                after,
                lines,
            } => {
                let found = self.table_mut(*table).ok_or(EditError::Mismatch)?;
                found.delete_lines(*after, lines)?;
                self.note_lines(*table, lines);
            }
        }
        self.resolve_colors_of(step);
        Ok(())
    }

    /// The paragraph at a valid position with at least `len` bytes of text
    /// after it, to change.
    fn text_at(&mut self, at: Position, len: usize) -> Result<&mut Paragraph, EditError> {
        self.block_mut(at.block)
            .and_then(Block::as_paragraph_mut)
            .filter(|paragraph| {
                paragraph.is_char_boundary(at.offset) && paragraph.is_char_boundary(at.offset + len)
            })
            .ok_or(EditError::Mismatch)
    }

    /// The index right after a block, or the first.
    fn index_after(&self, after: Option<BlockId>) -> Result<usize, EditError> {
        match after {
            None => Ok(0),
            Some(id) => Ok(self.place_of(id).ok_or(EditError::Mismatch)? + 1),
        }
    }

    fn insert_blocks(
        &mut self,
        after: Option<BlockId>,
        blocks: Vec<Block>,
    ) -> Result<(), EditError> {
        let index = self.index_after(after)?;
        if blocks.iter().any(|block| self.place_of(block.id).is_some()) {
            return Err(EditError::Mismatch);
        }
        self.add_blocks(index, blocks);
        Ok(())
    }

    fn apply_setting(&mut self, setting: &Setting) -> bool {
        match setting {
            Setting::Paragraph(id, change) => self
                .block_mut(*id)
                .and_then(Block::as_paragraph_mut)
                .is_some_and(|paragraph| make(change, paragraph)),
            Setting::Section(id, change) => self
                .section_mut(*id)
                .is_some_and(|section| make(change, section)),
            Setting::Comment(id, change) => self
                .comments_mut()
                .get_mut(id)
                .is_some_and(|comment| make(change, comment)),
            Setting::Document(change) => make(change, self.settings_mut()),
            Setting::Theme(change) => make(change, self.theme_mut()),
            Setting::Meta(change) => make(change, self.meta_mut()),
            Setting::Style(id, change) => self
                .styles_mut()
                .get_mut(id)
                .is_some_and(|style| make(change, style)),
            Setting::List(id, change) => {
                let list = self.lists_mut().get_mut(id);
                list.is_some_and(|list| make(change, list))
            }
            Setting::Table(..) | Setting::Row(..) | Setting::Column(..) | Setting::Merge(..) => {
                let table = setting.table().and_then(|id| self.table_mut(id));
                table.is_some_and(|table| table.apply_setting(setting))
            }
        }
    }

    fn add_part(&mut self, part: &Part) -> Result<(), EditError> {
        let is_there = match part {
            Part::Style(style) => self.styles().contains(&style.id),
            Part::List(id, _) => self.list(*id).is_some(),
            Part::Image(id, _) => self.image(*id).is_some(),
            Part::Table(id, _) => self.table(*id).is_some(),
            Part::Section(id, _) => self.section(*id).is_some(),
            Part::Comment(id, _) => self.comment(*id).is_some(),
        };
        if is_there {
            return Err(EditError::Mismatch);
        }
        self.put_part(part.clone());
        Ok(())
    }

    fn remove_part(&mut self, part: &Part) -> Result<(), EditError> {
        let fits = match part {
            Part::Style(style) => self.styles().get(&style.id) == Some(style),
            Part::List(id, list) => self.list(*id) == Some(list),
            Part::Image(id, image) => self.image(*id) == Some(image),
            Part::Table(id, table) => self.table(*id) == Some(table),
            Part::Section(id, section) => self.sections().get(id) == Some(section),
            Part::Comment(id, comment) => self.comment(*id) == Some(comment),
        };
        if !fits {
            return Err(EditError::Mismatch);
        }
        self.take_part(part);
        Ok(())
    }
}

impl Setting {
    /// The table it is a setting of.
    pub(crate) fn table(&self) -> Option<TableId> {
        match self {
            Setting::Table(id, _)
            | Setting::Row(id, _, _)
            | Setting::Column(id, _, _)
            | Setting::Merge(id, _, _) => Some(*id),
            _ => None,
        }
    }
}

/// Whether two lists of runs are the same text with the same settings,
/// wherever they are cut.
fn same_runs(a: &[Run], b: &[Run]) -> bool {
    let joined = |runs: &[Run]| {
        let mut paragraph = Paragraph::new();
        paragraph.append(runs.iter().cloned());
        paragraph.runs
    };
    a == b || joined(a) == joined(b)
}

impl Paragraph {
    /// Whether the settings of both are the same, whatever their text.
    pub(crate) fn is_like(&self, other: &Paragraph) -> bool {
        ParagraphAttribute::changes(self, other).is_empty()
    }

    /// Puts runs in at `offset`.
    pub(crate) fn insert_runs(&mut self, offset: usize, runs: impl IntoIterator<Item = Run>) {
        let tail = self.split_off(offset);
        self.append(runs);
        self.append(tail);
    }

    /// Changes settings of the text from `offset`, or gives
    /// [`EditError::Mismatch`] and changes nothing if some of it does not
    /// have the old ones.
    pub(crate) fn change_format(
        &mut self,
        offset: usize,
        stretches: &[Stretch],
    ) -> Result<(), EditError> {
        let mut changed = self.clone();
        let mut start = offset;
        for stretch in stretches {
            let end = start + stretch.len;
            if !changed.is_char_boundary(end) {
                return Err(EditError::Mismatch);
            }
            let mut fits = true;
            if !stretch.changes.is_empty() {
                changed.format_pieces(start..end, |props| {
                    for change in &stretch.changes {
                        fits &= make(change, props);
                    }
                });
            }
            if !fits {
                return Err(EditError::Mismatch);
            }
            start = end;
        }
        changed.normalize();
        *self = changed;
        Ok(())
    }
}

impl Step {
    /// The blocks it writes: adds, or changes something of.
    pub(crate) fn written_blocks(&self) -> Vec<BlockId> {
        match self {
            Step::InsertText { at, .. }
            | Step::DeleteText { at, .. }
            | Step::FormatText { at, .. }
            | Step::Join { at, .. } => vec![at.block],
            Step::Split { at, tail, .. } => vec![at.block, *tail],
            Step::InsertBlocks { blocks, .. } => blocks.iter().map(|block| block.id).collect(),
            Step::MoveBlocks { blocks, .. } => blocks.clone(),
            Step::Set(Setting::Paragraph(id, _)) => vec![*id],
            _ => Vec::new(),
        }
    }
}
