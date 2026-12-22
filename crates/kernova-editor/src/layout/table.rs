//! Tables: the places of their cells across the page, and their rows down it.

use super::{
    Scale,
    pages::{Paginator, PlacedLine},
    paragraph::ParagraphLayout,
};
use gpui_kit::{Bounds, Pixels, point, px, size};
use kernova_document::{TableDef, TableId};
use std::ops::Range;

/// Space between a table cell's left and right edges and its text: Word's
/// default of 0.19 cm.
pub(super) const CELL_PADDING_PT: f32 = 5.4;
/// Space between a table cell's top and bottom edges and its text.
pub(super) const CELL_PADDING_VERTICAL_PT: f32 = 1.0;
/// A table cell laid out on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct CellBox {
    pub page: usize,
    /// The cell's edges, from the top-left corner of the page's content
    /// area.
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
    /// The cell's lines, as indices into [`DocumentLayout::placed`].
    pub lines: Range<usize>,
}

/// Cells drawn again on a later page: a table's heading rows, repeated at
/// the top of each page it runs onto.
#[derive(Clone, Debug, PartialEq)]
pub struct RepeatedCells {
    pub page: usize,
    /// The cells, as indices into [`DocumentLayout::cells`].
    pub cells: Range<usize>,
    /// How far down the page they move from where they first are.
    pub dy: Pixels,
}

/// Where a paragraph in a table cell goes across the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Slot {
    pub(super) table: TableId,
    pub(super) row: usize,
    pub(super) column: usize,
    pub(super) row_span: usize,
    pub(super) column_span: usize,
    /// The cell's left edge and width, from the content area's left edge.
    pub(super) x: Pixels,
    pub(super) width: Pixels,
    pub(super) last_column: bool,
    pub(super) borders: bool,
}

/// The left edge and width of each column of a table, from the content
/// area's left edge. A table wider than the page's text shrinks to fit it.
pub(super) fn column_edges(
    table: &TableDef,
    scale: Scale,
    content_width: Pixels,
) -> Vec<(Pixels, Pixels)> {
    let total = scale.pt(table.width());
    let fit = if total > content_width {
        content_width / total
    } else {
        1.0
    };
    let mut x = px(0.);
    table
        .columns
        .iter()
        .map(|column| {
            let width = scale.pt(column.width) * fit;
            let edge = (x, width);
            x += width;
            edge
        })
        .collect()
}

/// A paragraph layout moved right by `x`, as for a table cell.
pub(super) fn shifted(mut layout: ParagraphLayout, x: Pixels) -> ParagraphLayout {
    for line in &mut layout.lines {
        line.left += x;
    }
    if let Some(marker) = &mut layout.marker {
        marker.x += x;
    }
    layout
}

impl Paginator<'_> {
    /// Places the rows of the table `grid` whose paragraphs are `range`,
    /// with `slots` saying where each goes.
    ///
    /// Each row is as tall as its tallest cell; a merged cell taller than
    /// the rows it covers makes the last of them taller. Rows that a merged
    /// cell joins stay together: those that do not fit on the page start
    /// the next one, after the table's heading rows again, and those taller
    /// than a page run off its bottom.
    pub(super) fn table(
        &mut self,
        range: Range<usize>,
        slots: &[Option<Slot>],
        padding: Pixels,
        grid: &TableDef,
    ) {
        let slot = |index: usize| slots[index].expect("a table's paragraphs have slots");
        // Each cell holding paragraphs, in reading order.
        let mut cells: Vec<(Slot, Range<usize>)> = Vec::new();
        let mut start = range.start;
        while start < range.end {
            let first = slot(start);
            let end = (start..range.end)
                .find(|&index| {
                    let other = slot(index);
                    (other.row, other.column) != (first.row, first.column)
                })
                .unwrap_or(range.end);
            cells.push((first, start..end));
            start = end;
        }
        let rows = grid.rows.len();
        let content = |paragraphs: &Range<usize>| {
            paragraphs
                .clone()
                .map(|index| {
                    let paragraph = &self.paragraphs[index].1;
                    paragraph.space_before + paragraph.lines_height() + paragraph.space_after
                })
                .fold(px(0.), |sum, height| sum + height)
                + padding * 2.
        };
        let mut heights = vec![padding * 2.; rows];
        let mut by_span: Vec<&(Slot, Range<usize>)> = cells.iter().collect();
        by_span.sort_by_key(|(slot, _)| slot.row_span);
        for (slot, paragraphs) in by_span {
            let rows = slot.row..(slot.row + slot.row_span).min(heights.len());
            let have = heights[rows.clone()]
                .iter()
                .fold(px(0.), |sum, height| sum + *height);
            let need = content(paragraphs);
            if need > have
                && let Some(last) = heights.get_mut(rows.end.saturating_sub(1))
            {
                *last += need - have;
            }
        }
        // A row whose cells a merged cell joins to the next.
        let mut joined = vec![false; rows];
        for (slot, _) in &cells {
            let end = (slot.row + slot.row_span).saturating_sub(1).min(rows);
            for joins in joined.iter_mut().take(end).skip(slot.row) {
                *joins = true;
            }
        }
        // Heading rows repeat on later pages if they stand apart from the
        // rest of the table and take less than half a page.
        let header_rows = grid.rows.iter().take_while(|row| row.header).count();
        let header_height = heights[..header_rows]
            .iter()
            .fold(px(0.), |sum, height| sum + *height);
        let repeat = header_rows > 0
            && header_rows < rows
            && !joined[header_rows - 1]
            && header_height < self.page_height / 2.;
        let mut row_top = vec![px(0.); rows];
        let mut row_page = vec![0; rows];
        let mut repeats_at: Vec<(usize, Pixels)> = Vec::new();
        let mut row = 0;
        while row < rows {
            let band_end = (row..rows).find(|&r| !joined[r]).unwrap_or(rows - 1) + 1;
            let height = heights[row..band_end]
                .iter()
                .fold(px(0.), |sum, height| sum + *height);
            if self.y > px(0.) && self.y + height > self.page_height {
                self.new_page();
                if repeat && row >= header_rows {
                    repeats_at.push((self.page, self.y));
                    self.y += header_height;
                }
            }
            for r in row..band_end {
                row_top[r] = self.y;
                row_page[r] = self.page;
                self.y += heights[r];
            }
            row = band_end;
        }
        let first_cell = self.cells.len();
        for (slot, paragraphs) in cells {
            let top = row_top[slot.row];
            let page = row_page[slot.row];
            let end = (slot.row + slot.row_span).min(rows);
            let height = heights[slot.row..end]
                .iter()
                .fold(px(0.), |sum, height| sum + *height);
            let first_line = self.placed.len();
            let mut y = top + padding;
            for index in paragraphs {
                self.first_placed.push(self.placed.len());
                self.paragraph_cell[index] = Some(self.cells.len());
                let paragraph = &self.paragraphs[index].1;
                y += paragraph.space_before;
                for (line_index, line) in paragraph.lines.iter().enumerate() {
                    self.placed.push(PlacedLine {
                        paragraph: index,
                        line: line_index,
                        page,
                        y,
                    });
                    y += line.height;
                }
                y += paragraph.space_after;
            }
            self.cells.push(CellBox {
                page,
                bounds: Bounds::new(point(slot.x, top), size(slot.width, height)),
                table: slot.table,
                row: slot.row,
                column: slot.column,
                row_span: slot.row_span,
                column_span: slot.column_span,
                right_edge: slot.last_column,
                bottom_edge: end == rows || row_page[end] != page,
                borders: slot.borders,
                lines: first_line..self.placed.len(),
            });
        }
        let header_cells = self.cells[first_cell..]
            .iter()
            .take_while(|cell| cell.row < header_rows)
            .count();
        for (page, y) in repeats_at {
            self.repeats.push(RepeatedCells {
                page,
                cells: first_cell..first_cell + header_cells,
                dy: y - row_top[0],
            });
        }
    }
}
