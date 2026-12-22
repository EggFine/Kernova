//! Where things are in a layout: from positions in the document to places on
//! its pages, and back.

use super::{DocumentLayout, pages::PlacedLine, paragraph::LineLayout, table::CellBox};
use crate::breaking::LineEnd;
use gpui_kit::{Bounds, Pixels, Point, point, px, size};
use kernova_document::{BlockId, Position};
use std::ops::Range;

/// Where the cursor is drawn, relative to its page's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caret {
    pub page: usize,
    pub x: Pixels,
    pub top: Pixels,
    pub height: Pixels,
    /// The baseline of the caret's line, from the top of the page.
    pub baseline: Pixels,
}

impl DocumentLayout {
    pub fn paragraph_index(&self, block: BlockId) -> Option<usize> {
        self.block_index.get(&block).copied()
    }

    pub fn line(&self, placed: usize) -> (&PlacedLine, &LineLayout) {
        let placed = &self.placed[placed];
        let line = &self.paragraphs[placed.paragraph].1.lines[placed.line];
        (placed, line)
    }

    /// The lines on a page, as a range of indices into `placed`.
    pub fn lines_on_page(&self, page: usize) -> Range<usize> {
        let start = self
            .page_starts
            .get(page)
            .copied()
            .unwrap_or(self.placed.len());
        let end = self
            .page_starts
            .get(page + 1)
            .copied()
            .unwrap_or(self.placed.len());
        start..end
    }

    /// Where the first line on a page starts, if the page has one.
    pub fn page_start(&self, page: usize) -> Option<Position> {
        let first = self.lines_on_page(page).next()?;
        let (placed, line) = self.line(first);
        Some(Position {
            block: self.paragraphs[placed.paragraph].0,
            offset: line.range.start,
        })
    }

    /// The line holding a position. `upstream` picks the end of a wrapped
    /// line over the start of the next one when both are the same offset.
    pub fn placed_line(&self, pos: Position, upstream: bool) -> Option<usize> {
        let index = self.paragraph_index(pos.block)?;
        let lines = &self.paragraphs[index].1.lines;
        let last = lines.len() - 1;
        let line = lines
            .iter()
            .enumerate()
            .position(|(i, line)| {
                let wraps_here = upstream
                    && i < last
                    && line.ends_with == LineEnd::Wrap
                    && pos.offset == line.range.end
                    && pos.offset > line.range.start;
                wraps_here || pos.offset < line.range.end || i == last
            })
            .unwrap_or(last);
        Some(self.first_placed[index] + line)
    }

    /// Where to draw the cursor for a position.
    pub fn caret(&self, pos: Position, upstream: bool) -> Option<Caret> {
        let placed = self.placed_line(pos, upstream)?;
        let (placed, line) = self.line(placed);
        Some(Caret {
            page: placed.page,
            x: self.geometry.margin_left + line.left + line.x_of(pos.offset),
            top: self.geometry.margin_top + placed.y + line.baseline - line.ascent,
            height: line.ascent + line.descent,
            baseline: self.geometry.margin_top + placed.y + line.baseline,
        })
    }

    /// The page a position is on.
    pub fn page_of(&self, pos: Position) -> Option<usize> {
        self.placed_line(pos, false)
            .map(|placed| self.placed[placed].page)
    }

    /// The position nearest to a point on a page, relative to the page's
    /// top-left corner, and whether it is the upstream end of a wrapped line.
    /// A point in a table cell finds a position in that cell.
    pub fn hit(&self, page: usize, at: Point<Pixels>) -> Option<(Position, bool)> {
        let lines = self.lines_on_page(page);
        if lines.is_empty() {
            return None;
        }
        let local = point(
            at.x - self.geometry.margin_left,
            at.y - self.geometry.margin_top,
        );
        let lines = match self
            .cells
            .iter()
            .find(|cell| cell.page == page && cell.bounds.contains(&local))
        {
            Some(cell) if !cell.lines.is_empty() => cell.lines.clone(),
            _ => lines,
        };
        let mut best = lines.start;
        let mut best_distance = (f32::MAX, f32::MAX);
        for index in lines {
            let (placed, line) = self.line(index);
            let dy = distance_outside(local.y, placed.y, placed.y + line.height);
            let (left, right) = self.span(placed.paragraph);
            let dx = distance_outside(local.x, left, right);
            if (dy, dx) < best_distance {
                best = index;
                best_distance = (dy, dx);
            }
        }
        Some(self.hit_line(best, at.x))
    }

    /// The left and right edges of what a paragraph's lines may fill, from
    /// the content area's left edge: its cell, or anywhere.
    fn span(&self, paragraph: usize) -> (Pixels, Pixels) {
        match self.paragraph_cell[paragraph] {
            Some(cell) => {
                let bounds = self.cells[cell].bounds;
                (bounds.left(), bounds.right())
            }
            None => (px(f32::MIN), px(f32::MAX)),
        }
    }

    /// The line an arrow key moves to from the line `current`, below it or
    /// above it, nearest to `x` from the page's left edge. In a table it
    /// keeps to the column: from a cell's last line down is the cell below,
    /// and from the table's last row down is what follows the table.
    pub fn vertical(&self, current: usize, down: bool, x: Pixels) -> Option<usize> {
        let x = x - self.geometry.margin_left;
        let paragraph = self.placed[current].paragraph;
        let next = match self.paragraph_cell[paragraph].map(|cell| &self.cells[cell]) {
            Some(cell) => {
                let within = if down {
                    current + 1 < cell.lines.end
                } else {
                    current > cell.lines.start
                };
                if within {
                    return Some(if down { current + 1 } else { current - 1 });
                }
                let row = if down {
                    cell.row + cell.row_span
                } else {
                    match cell.row.checked_sub(1) {
                        Some(row) => row,
                        None => usize::MAX,
                    }
                };
                let beside = self.cells.iter().find(|other| {
                    other.table == cell.table
                        && (other.row..other.row + other.row_span).contains(&row)
                        && (other.column..other.column + other.column_span).contains(&cell.column)
                });
                if let Some(beside) = beside {
                    return Some(if down {
                        beside.lines.start
                    } else {
                        beside.lines.end - 1
                    });
                }
                // Out of the table: past its first or last line.
                let table: Vec<&CellBox> = self
                    .cells
                    .iter()
                    .filter(|other| other.table == cell.table)
                    .collect();
                if down {
                    table.last()?.lines.end
                } else {
                    table.first()?.lines.start.checked_sub(1)?
                }
            }
            None if down => current + 1,
            None => current.checked_sub(1)?,
        };
        if next >= self.placed.len() {
            return None;
        }
        // Into a table: the cell of its first or last row nearest to `x`.
        let entered =
            self.paragraph_cell[self.placed[next].paragraph].map(|cell| &self.cells[cell]);
        let Some(entered) = entered else {
            return Some(next);
        };
        let nearest = self
            .cells
            .iter()
            .filter(|cell| cell.table == entered.table && cell.row == entered.row)
            .min_by(|a, b| {
                let da = distance_outside(x, a.bounds.left(), a.bounds.right());
                let db = distance_outside(x, b.bounds.left(), b.bounds.right());
                da.total_cmp(&db)
            })?;
        Some(if down {
            nearest.lines.start
        } else {
            nearest.lines.end - 1
        })
    }

    /// The position on a line nearest to an x position from the page's left
    /// edge.
    pub fn hit_line(&self, placed: usize, x: Pixels) -> (Position, bool) {
        let (placed_line, line) = self.line(placed);
        let (block, paragraph) = &self.paragraphs[placed_line.paragraph];
        let is_last = placed_line.line + 1 == paragraph.lines.len();
        let local = x - self.geometry.margin_left - line.left;
        let mut candidates = line.positions.as_slice();
        if !is_last && line.ends_with != LineEnd::Wrap && candidates.len() > 1 {
            candidates = &candidates[..candidates.len() - 1];
        }
        let mut best = candidates[0];
        for &candidate in candidates {
            if (f32::from(candidate.1 - local)).abs() < (f32::from(best.1 - local)).abs() {
                best = candidate;
            }
        }
        let upstream = !is_last && line.ends_with == LineEnd::Wrap && best.0 == line.range.end;
        (Position::new(*block, best.0), upstream)
    }

    /// The first and last cursor positions on a line. The end is upstream
    /// on a wrapped line.
    pub fn line_ends(&self, placed: usize) -> ((Position, bool), (Position, bool)) {
        let (placed_line, line) = self.line(placed);
        let (block, paragraph) = &self.paragraphs[placed_line.paragraph];
        let is_last = placed_line.line + 1 == paragraph.lines.len();
        let start = (Position::new(*block, line.range.start), false);
        let end = if is_last {
            (Position::new(*block, paragraph.len), false)
        } else if line.ends_with == LineEnd::Wrap {
            (Position::new(*block, line.range.end), true)
        } else {
            let before_break = line
                .positions
                .iter()
                .rev()
                .nth(1)
                .map_or(line.range.start, |p| p.0);
            (Position::new(*block, before_break), false)
        };
        (start, end)
    }

    /// Rectangles covering the text between two positions in document order,
    /// with their pages, relative to each page's top-left corner.
    pub fn range_rects(&self, start: Position, end: Position) -> Vec<(usize, Bounds<Pixels>)> {
        let (Some(first), Some(last)) =
            (self.placed_line(start, false), self.placed_line(end, true))
        else {
            return Vec::new();
        };
        let mut rects = Vec::new();
        for index in first..=last {
            let (placed, line) = self.line(index);
            let paragraph = &self.paragraphs[placed.paragraph].1;
            let ends_paragraph = placed.line + 1 == paragraph.lines.len();
            let x0 = if index == first {
                line.x_of(start.offset)
            } else {
                px(0.)
            };
            let mut x1 = if index == last {
                line.x_of(end.offset)
            } else {
                line.end_x()
            };
            if index != last && (ends_paragraph || line.ends_with != LineEnd::Wrap) {
                x1 += self.paragraph_mark;
            }
            if x1 <= x0 {
                continue;
            }
            let origin = point(
                self.geometry.margin_left + line.left + x0,
                self.geometry.margin_top + placed.y,
            );
            rects.push((placed.page, Bounds::new(origin, size(x1 - x0, line.height))));
        }
        rects
    }
}

/// The distance from `value` to the nearest point of `start..end`, or zero
/// inside it.
fn distance_outside(value: Pixels, start: Pixels, end: Pixels) -> f32 {
    if value < start {
        f32::from(start - value)
    } else if value >= end {
        f32::from(value - end)
    } else {
        0.0
    }
}
