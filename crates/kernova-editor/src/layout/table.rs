//! Tables: the places of their cells across the page, and the heights of
//! their rows down it.

use super::markup::row_tint;
use super::pages::PlacedLine;
use super::{BlockLayout, ParagraphLayout, pt};
use gpui_kit::{Bounds, Hsla, Pixels, Point, point, px, size};
use kernova_document::{BlockId, CellRef, TableDef, TableId};
use std::ops::Range;
use std::rc::Rc;

/// Space between a table cell's left and right edges and its text: Word's
/// default of 0.19 cm.
const CELL_PADDING_PT: f32 = 5.4;
/// Space between a table cell's top and bottom edges and its text.
const CELL_PADDING_VERTICAL_PT: f32 = 1.0;

/// A table cell laid out on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct CellBox {
    /// The cell's edges, from the page's top-left corner.
    pub bounds: Bounds<Pixels>,
    pub table: TableId,
    pub row: usize,
    pub column: usize,
    /// How many rows and columns the cell takes: more than one for a merged
    /// cell.
    pub row_span: usize,
    pub column_span: usize,
    /// Whether the cell's right edge is drawn: it is in the last column.
    /// Others draw their top and left edges only, which are their
    /// neighbours' bottom and right edges.
    pub right_edge: bool,
    /// Whether the cell's bottom edge is drawn: it is in the last row on its
    /// page.
    pub bottom_edge: bool,
    /// Whether the table has borders; without them the editor draws faint
    /// grid lines.
    pub borders: bool,
    /// What is behind the cell, if its row was put in or taken out.
    pub tint: Option<Hsla>,
    /// The cell's lines, as indices into the lines of its page.
    pub lines: Range<usize>,
}

/// A table's cells and rows, before they are placed on pages.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TableLayout {
    pub margin: Option<kernova_document::MarginTable>,
    /// How many blocks the table's cells hold.
    pub blocks: usize,
    /// The cells that hold them, in reading order.
    pub cells: Vec<TableCell>,
    pub rows: Vec<TableRow>,
    /// How many heading rows the table starts with, if they repeat on the
    /// pages it runs onto.
    pub repeated: usize,
    pub borders: bool,
}

/// A cell of a table, merged or not.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TableCell {
    pub row: usize,
    pub column: usize,
    pub row_span: usize,
    pub column_span: usize,
    /// The cell's left edge and width, from the content area's left edge.
    pub left: Pixels,
    pub width: Pixels,
    pub last_column: bool,
    /// Its blocks, counted from the table's first.
    pub blocks: Range<usize>,
}

impl TableCell {
    /// The left edge and the width of its text, clear of its edges.
    pub fn text_place(&self, borders: bool) -> (Pixels, Pixels) {
        let padding = pt(CELL_PADDING_PT);
        if !borders {
            return (self.left, (self.width - padding).max(px(1.)));
        }
        (self.left + padding, (self.width - padding * 2.).max(px(1.)))
    }

    /// The rows it takes of a table of `rows` rows.
    pub fn rows(&self, rows: usize) -> Range<usize> {
        self.row..(self.row + self.row_span).min(rows)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TableRow {
    pub height: Pixels,
    /// Whether a merged cell joins it to the next row, so that they stay on
    /// one page.
    pub joined: bool,
    /// The first block of the row's own cells, counted from the table's.
    /// In a row whose cells are all part of cells above it, the block after
    /// theirs.
    pub first_block: usize,
    /// What is behind it, if it was put in or taken out.
    pub tint: Option<Hsla>,
}

impl TableLayout {
    /// Finds which cell each of the table's blocks is in, given the cells
    /// they name, and where the cells are across the page. The rows have no
    /// height until [`TableLayout::measure`].
    ///
    /// `None` if a block names a cell the table does not have.
    pub fn new(
        grid: &TableDef,
        blocks: impl Iterator<Item = (CellRef, bool)> + Clone,
        content_width: Pixels,
    ) -> Option<Self> {
        let areas = grid.area_grid();
        // Borderless forms sometimes extend past the right margin with
        // empty spacer columns. Let those give up width before wrapping
        // the labels and values, retaining room to edit every cell.
        let used = if !grid.borders && pt(grid.width()) > content_width && grid.merges.is_empty() {
            blocks
                .clone()
                .filter(|(_, filled)| *filled)
                .filter_map(|(cell, _)| areas.cell_index(cell).map(|(_, col)| col + 1))
                .max()
                .unwrap_or(grid.columns.len())
        } else {
            grid.columns.len()
        };
        let columns = column_edges(grid, content_width, used);
        let mut cells: Vec<TableCell> = Vec::new();
        let mut count = 0;
        for (cell, _) in blocks {
            let (row, column) = areas.cell_index(cell)?;
            match cells.last_mut() {
                Some(last) if (last.row, last.column) == (row, column) => last.blocks.end += 1,
                _ => {
                    let (rows, spanned) = areas.area_at(row, column);
                    let spanned = spanned.start..spanned.end.min(columns.len());
                    cells.push(TableCell {
                        row,
                        column,
                        row_span: rows.len(),
                        column_span: spanned.len(),
                        left: columns.get(column)?.0,
                        width: columns[spanned.clone()]
                            .iter()
                            .fold(px(0.), |sum, (_, width)| sum + *width),
                        last_column: spanned.end == columns.len(),
                        blocks: count..count + 1,
                    });
                }
            }
            count += 1;
        }
        let rows = grid.rows.len();
        let mut joined = vec![false; rows];
        for cell in &cells {
            let end = (cell.row + cell.row_span).saturating_sub(1).min(rows);
            for joins in joined.iter_mut().take(end).skip(cell.row) {
                *joins = true;
            }
        }
        let headings = grid.rows.iter().take_while(|row| row.header).count();
        // Heading rows repeat only if they stand apart from the rest.
        let apart = headings > 0 && headings < rows && !joined[headings - 1];
        Some(TableLayout {
            margin: grid.margin,
            blocks: count,
            rows: (0..rows)
                .map(|row| TableRow {
                    height: px(0.),
                    joined: joined[row],
                    first_block: cells
                        .get(cells.partition_point(|cell| cell.row < row))
                        .map_or(count, |cell| cell.blocks.start),
                    tint: None,
                })
                .collect(),
            repeated: if apart { headings } else { 0 },
            cells,
            borders: grid.borders,
        })
    }

    /// Shows which rows were put in or taken out.
    pub fn tint(&mut self, grid: &TableDef) {
        for (row, tracked) in self.rows.iter_mut().zip(&grid.rows) {
            row.tint = row_tint(tracked);
        }
    }

    /// Works out the rows' heights from the table's blocks, laid out.
    ///
    /// Each row is as tall as its tallest cell; a merged cell taller than
    /// the rows it covers makes the last of them taller.
    pub fn measure(&mut self, blocks: &[BlockLayout], page_height: Pixels) {
        let padding = pt(CELL_PADDING_VERTICAL_PT);
        for row in &mut self.rows {
            row.height = padding * 2.;
        }
        let mut by_span: Vec<&TableCell> = self.cells.iter().collect();
        by_span.sort_by_key(|cell| cell.row_span);
        for cell in by_span {
            let rows = cell.rows(self.rows.len());
            let have = sum_heights(&self.rows[rows.clone()]);
            let contents = &blocks[cell.blocks.clone()];
            let pictures = contents.iter().fold(px(0.), |height, block| {
                height.max(block.paragraph.cell_height)
            });
            let need = contents
                .iter()
                .map(|block| {
                    let paragraph = &block.paragraph;
                    let gaps: Pixels = paragraph.lines.iter().map(|line| line.cell_gap).sum();
                    paragraph.space_before + gaps + paragraph.lines_height() + paragraph.space_after
                })
                .fold(px(0.), |sum, height| sum + height)
                + padding * 2.;
            let need = need.max(pictures + padding);
            if need > have
                && let Some(last) = self.rows.get_mut(rows.end.saturating_sub(1))
            {
                last.height += need - have;
            }
        }
        // Heading rows that take half a page or more do not repeat.
        if self.repeated_height() >= page_height / 2. {
            self.repeated = 0;
        }
    }

    /// The height of the heading rows that repeat.
    pub fn repeated_height(&self) -> Pixels {
        sum_heights(&self.rows[..self.repeated])
    }

    pub fn height_of(&self, rows: Range<usize>) -> Pixels {
        sum_heights(&self.rows[rows])
    }

    /// The first block of a row's own cells, counted from the table's; past
    /// the last row, how many blocks there are.
    pub fn first_block(&self, row: usize) -> usize {
        self.rows
            .get(row)
            .map_or(self.blocks, |row| row.first_block)
    }

    /// The rows from `row` on that stay together.
    pub fn band(&self, row: usize) -> Range<usize> {
        let last = (row..self.rows.len())
            .find(|&r| !self.rows[r].joined)
            .unwrap_or(self.rows.len() - 1);
        row..last + 1
    }

    /// The cells whose first row is in `rows`.
    pub fn cells_in(&self, rows: Range<usize>) -> Range<usize> {
        let at = |row: usize| self.cells.partition_point(|cell| cell.row < row);
        at(rows.start)..at(rows.end)
    }

    /// Adds the cells of `rows` to a page, with the first row's top-left
    /// corner at `at`.
    /// `blocks` are the table's.
    pub fn place(
        &self,
        table: TableId,
        rows: Range<usize>,
        at: Point<Pixels>,
        blocks: &[BlockLayout],
        lines: &mut Vec<PlacedLine>,
        cells: &mut Vec<CellBox>,
    ) {
        for cell in &self.cells[self.cells_in(rows.clone())] {
            let top = at.y + sum_heights(&self.rows[rows.start..cell.row]);
            let height = sum_heights(&self.rows[cell.rows(self.rows.len())]);
            let first_line = lines.len();
            let mut y = top + pt(CELL_PADDING_VERTICAL_PT);
            for block in &blocks[cell.blocks.clone()] {
                y += block.paragraph.space_before;
                let at = point(at.x, y);
                y = place_lines(block.id, &block.paragraph, at, Some(cells.len()), lines);
                y += block.paragraph.space_after;
            }
            cells.push(CellBox {
                bounds: Bounds::new(point(at.x + cell.left, top), size(cell.width, height)),
                table,
                row: cell.row,
                column: cell.column,
                row_span: cell.row_span,
                column_span: cell.column_span,
                right_edge: cell.last_column,
                bottom_edge: false,
                borders: self.borders,
                tint: self.rows[cell.row].tint,
                lines: first_line..lines.len(),
            });
        }
    }
}

/// Adds all of a paragraph's lines from `at` down, and returns the height
/// they end at.
fn place_lines(
    block: BlockId,
    paragraph: &Rc<ParagraphLayout>,
    mut at: Point<Pixels>,
    cell: Option<usize>,
    lines: &mut Vec<PlacedLine>,
) -> Pixels {
    for (index, line) in paragraph.lines.iter().enumerate() {
        at.y += line.cell_gap;
        lines.push(PlacedLine {
            block,
            paragraph: paragraph.clone(),
            line: index,
            at,
            cell,
        });
        at.y += line.height;
    }
    at.y
}

fn sum_heights(rows: &[TableRow]) -> Pixels {
    rows.iter().fold(px(0.), |sum, row| sum + row.height)
}

/// The left edge and width of each column of a table, from the content
/// area's left edge. A table wider than the page's text shrinks to fit it.
fn column_edges(table: &TableDef, content_width: Pixels, used: usize) -> Vec<(Pixels, Pixels)> {
    let total = pt(table.width());
    let mut excess = (total - content_width).max(px(0.));
    let mut widths: Vec<_> = table
        .columns
        .iter()
        .map(|column| pt(column.width))
        .collect();
    for width in widths[used..].iter_mut().rev() {
        let cut = (*width - pt(CELL_PADDING_PT * 2. + 1.))
            .max(px(0.))
            .min(excess);
        *width -= cut;
        excess -= cut;
    }
    let fit = content_width / (content_width + excess);
    let mut x = px(0.);
    widths
        .into_iter()
        .map(|width| {
            let width = width * fit;
            let edge = (x, width);
            x += width;
            edge
        })
        .collect()
}
