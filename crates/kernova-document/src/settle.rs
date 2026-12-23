//! Puts right what two edits made at the same time may leave together,
//! though each was right by itself: a cell where one added a row and the
//! other a column, with no paragraph in it, or a paragraph typed in a row
//! the other removed.
//!
//! What to do follows from the document alone, and new paragraphs get ids
//! worked out from it, so every copy of the document settles alike.

use crate::id::settled_id;
use crate::step::{Part, Setting, Step};
use crate::tx::cell_of;
use crate::{
    AreaGrid, Block, BlockContent, BlockId, CellRef, Change, Document, EditError, Paragraph,
    StyleId, StyleKind, TableDef, TableId, Tx,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

impl Document {
    /// Puts right what edits that met may have left: tables with cells
    /// missing a paragraph, or with paragraphs in cells that are gone. Gives
    /// the steps it took, none if all was right.
    pub fn settle(&mut self) -> Result<Vec<Step>, EditError> {
        let mut tx = Tx::new(self);
        let result = tx.settle();
        let steps = tx.into_steps();
        match result {
            Ok(()) => Ok(steps),
            Err(error) => {
                self.rollback(&steps);
                Err(error)
            }
        }
    }

    /// Whether every table is as it must be and something follows the last.
    fn is_settled(&self) -> bool {
        let tables: BTreeSet<TableId> = self.tables().keys().copied().collect();
        let named = |block: &Block| match cell_of(block) {
            Some(cell) => tables.contains(&cell.table),
            None => true,
        };
        let paragraphs_fit = self
            .all_paragraphs()
            .all(|(_, paragraph)| self.names_styles_right(paragraph));
        let blocks = self.all_blocks();
        let ends_well = |(index, block): (usize, &Block)| {
            !block.is_boundary() || !lacks_end(index.checked_sub(1).map(|index| &blocks[index]))
        };
        blocks.iter().enumerate().all(ends_well)
            && !lacks_end(blocks.last())
            && paragraphs_fit
            && self.wrong_section_ends().is_empty()
            && self.has_settled_comments()
            && !self.tables().values().any(TableDef::is_empty)
            && blocks.iter().all(named)
            && self.validate_tables(&tables).is_ok()
    }
}

impl Document {
    /// Whether the styles a paragraph and its text name are there, and are
    /// styles for that.
    fn names_styles_right(&self, paragraph: &Paragraph) -> bool {
        let is = |id: &StyleId, kind| self.styles().get(id).is_some_and(|s| s.kind == kind);
        let mut runs = paragraph
            .runs
            .iter()
            .filter_map(|run| run.props.style.as_ref());
        is(&paragraph.style, StyleKind::Paragraph) && runs.all(|id| is(id, StyleKind::Character))
    }
}

impl Document {
    /// The paragraphs that name a section but cannot end it: those beside
    /// the body or in a table, and all but the last that name the same one.
    fn wrong_section_ends(&self) -> Vec<BlockId> {
        let mut seen = HashSet::new();
        let body = self.blocks().len();
        let blocks = self.all_blocks().iter().enumerate().rev();
        blocks
            .filter_map(|(place, block)| {
                let paragraph = block.as_paragraph()?;
                let id = paragraph.section?;
                let fits = place < body
                    && paragraph.cell.is_none()
                    && self.sections().contains_key(&id)
                    && seen.insert(id);
                (!fits).then_some(block.id)
            })
            .collect()
    }
}

impl Tx<'_> {
    /// Leaves each section ending once, as when two people each split the
    /// paragraph it ends with.
    fn settle_sections(&mut self) -> Result<(), EditError> {
        for id in self.doc().wrong_section_ends() {
            self.end_section(id, None)?;
        }
        Ok(())
    }

    /// Takes styles of the other kind off text and paragraphs, as when two
    /// people each added a style of the same name, one for each.
    fn settle_styles(&mut self) -> Result<(), EditError> {
        let doc = self.doc();
        let wrong: Vec<BlockId> = doc
            .all_paragraphs()
            .filter(|(_, paragraph)| !doc.names_styles_right(paragraph))
            .map(|(id, _)| id)
            .collect();
        for id in wrong {
            let styles = self.doc().styles().clone();
            let is = |id: &StyleId, kind| styles.get(id).is_some_and(|style| style.kind == kind);
            self.update_paragraph(id, |paragraph| {
                if !is(&paragraph.style, StyleKind::Paragraph) {
                    paragraph.style = StyleId::NORMAL;
                }
                for run in &mut paragraph.runs {
                    let style = &mut run.props.style;
                    *style = style.take().filter(|id| is(id, StyleKind::Character));
                }
            })?;
        }
        Ok(())
    }

    fn settle(&mut self) -> Result<(), EditError> {
        if self.doc().is_settled() {
            return Ok(());
        }
        self.settle_grids()?;
        self.settle_styles()?;
        self.settle_sections()?;
        let blocks = self.settled_blocks();
        self.arrange(0..self.doc().all_blocks().len(), blocks)?;
        self.settle_comments()
    }

    /// Splits merged cells that overlap others, and removes grids without
    /// rows or columns.
    fn settle_grids(&mut self) -> Result<(), EditError> {
        let tables: Vec<(TableId, TableDef)> = self
            .doc()
            .tables()
            .iter()
            .filter(|(_, table)| !table.is_valid())
            .map(|(id, table)| (*id, table.clone()))
            .collect();
        for (id, table) in tables {
            if table.is_empty() {
                self.push(Step::Remove(Box::new(Part::Table(id, table))))?;
                continue;
            }
            let mut taken = Vec::new();
            for (area, (cell, reach)) in table.areas().into_iter().zip(table.reaches()) {
                let (rows, columns) = &area;
                let overlaps = taken.iter().any(|(r, c): &crate::Area| {
                    r.start < rows.end
                        && rows.start < r.end
                        && c.start < columns.end
                        && columns.start < c.end
                });
                if overlaps {
                    let split = Change::new(Some(reach), None);
                    self.push(Step::Set(Setting::Merge(id, cell, split)))?;
                } else {
                    taken.push(area);
                }
            }
        }
        Ok(())
    }

    /// The blocks as they should be: each table's together where its first
    /// was, cell by cell, with at least one in each.
    fn settled_blocks(&self) -> Vec<Block> {
        let doc = self.doc();
        let grids: BTreeMap<TableId, AreaGrid> = doc
            .tables()
            .iter()
            .map(|(id, table)| (*id, table.area_grid()))
            .collect();
        // The cell a paragraph is to be in: its own, or the merged cell over
        // it.
        let place = |cell: CellRef| {
            let table = doc.table(cell.table)?;
            table.anchor_in(grids.get(&cell.table)?, cell)
        };

        // Paragraphs of the tables, by cell, and the rest in order, with
        // the place of each table among them.
        enum Piece {
            Block(Block),
            Table(TableId),
        }
        let mut pieces = Vec::new();
        let mut cells: HashMap<CellRef, Vec<Block>> = HashMap::new();
        let mut last_cell: HashMap<TableId, CellRef> = HashMap::new();
        let mut homeless: HashMap<TableId, Vec<Block>> = HashMap::new();
        for block in doc.all_blocks() {
            let Some(cell) = cell_of(block) else {
                pieces.push(Piece::Block(block.clone()));
                continue;
            };
            let table = cell.table;
            let is_empty = block.as_paragraph().is_none_or(Paragraph::is_empty);
            if doc.table(table).is_none() {
                // Text of a table that is gone goes on as body text.
                if !is_empty {
                    pieces.push(Piece::Block(in_cell(block, None)));
                }
                continue;
            }
            let is_new = !pieces
                .iter()
                .any(|piece| matches!(piece, Piece::Table(id) if *id == table));
            if is_new {
                pieces.push(Piece::Table(table));
            }
            let anchor = place(cell);
            // Text of a cell that is covered or gone goes into the cell over
            // it, or the one before it; without text it goes.
            if anchor != Some(cell) && is_empty {
                continue;
            }
            match anchor.or(last_cell.get(&table).copied()) {
                Some(home) => {
                    last_cell.insert(table, home);
                    let block = in_cell(block, Some(home));
                    cells.entry(home).or_default().push(block);
                }
                None => homeless.entry(table).or_default().push(block.clone()),
            }
        }

        let mut settled = Vec::with_capacity(doc.all_blocks().len());
        let mut made = HashSet::new();
        let mut new_block = |parts: &[u64], paragraph: Paragraph| {
            let is_taken = |id| made.contains(&id) || doc.place_of(BlockId(id)).is_some();
            let id = settled_id(parts, is_taken);
            made.insert(id);
            Block {
                id: BlockId(id),
                content: BlockContent::Paragraph(paragraph),
            }
        };
        for piece in pieces {
            let id = match piece {
                Piece::Block(block) => {
                    if block.is_boundary() {
                        end_story(&mut settled, &mut new_block);
                    }
                    settled.push(block);
                    continue;
                }
                Piece::Table(id) => id,
            };
            let Some(table) = doc.table(id) else { continue };
            // Text before any cell that is left goes into the first.
            let mut first = homeless.remove(&id).unwrap_or_default();
            for cell in table.cells(id) {
                let start = settled.len();
                let homeless = first.drain(..).map(|block| in_cell(&block, Some(cell)));
                settled.extend(homeless);
                settled.extend(cells.remove(&cell).unwrap_or_default());
                if settled.len() == start {
                    let parts = [1, id.0, cell.row, cell.column];
                    settled.push(new_block(&parts, crate::tx::cell_paragraph(cell, None)));
                }
            }
        }
        end_story(&mut settled, &mut new_block);
        settled
    }
}

/// Whether a story that ends in `last`, or is empty and starts with it,
/// lacks the paragraph it must end in.
fn lacks_end(last: Option<&Block>) -> bool {
    last.is_none_or(|last| match last.content {
        BlockContent::Paragraph(_) => cell_of(last).is_some(),
        BlockContent::Story(_) => true,
        // No story starts right after the body.
        BlockContent::End => false,
    })
}

/// Puts a paragraph at the end of a story that lacks one.
fn end_story(settled: &mut Vec<Block>, new_block: &mut impl FnMut(&[u64], Paragraph) -> Block) {
    if lacks_end(settled.last()) {
        let last = settled.last().map_or(0, |block| block.id.0);
        settled.push(new_block(&[2, last], Paragraph::new()));
    }
}

fn in_cell(block: &Block, cell: Option<CellRef>) -> Block {
    let mut block = block.clone();
    if let Some(paragraph) = block.as_paragraph_mut() {
        paragraph.cell = cell;
    }
    block
}
