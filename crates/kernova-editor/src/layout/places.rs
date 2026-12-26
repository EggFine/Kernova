//! Where things are in a layout: from positions in the document to places on
//! its pages, and back.

use super::pages::{Page, PlacedLine, Region};
use super::table::CellBox;
use super::{BlockLayout, DocumentLayout, LineLayout, PARAGRAPH_MARK_PT, pt};
use crate::breaking::LineEnd;
use gpui_kit::{Bounds, Pixels, Point, point, px, size};
use kernova_document::{BlockId, PageEdge, PageKind, Paragraph, Position, SectionStart, StoryId};
use std::ops::Range;

/// A line of the document: which of its page's lines it is. They are ordered
/// as they are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineRef {
    pub page: usize,
    pub line: usize,
}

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

impl PlacedLine {
    /// The line as its paragraph laid it out.
    pub fn layout(&self) -> &LineLayout {
        &self.paragraph.lines[self.line]
    }

    /// Whether it is its paragraph's last line.
    pub fn ends_paragraph(&self) -> bool {
        self.line + 1 == self.paragraph.lines.len()
    }

    fn start(&self) -> Position {
        Position::new(self.block, self.layout().range.start)
    }
}

/// Where positions in the document are in the text that is laid out, and
/// back. They are the same unless some of it is left out.
impl DocumentLayout {
    fn to_shown(&self, pos: Position) -> Position {
        (self.shown.as_ref()).map_or(pos, |shown| shown.to_shown(pos))
    }

    fn in_text(&self, pos: Position) -> Position {
        (self.shown.as_ref()).map_or(pos, |shown| shown.in_text(pos))
    }

    /// The paragraph a line's block is laid out from, if that is not the
    /// document's as it is.
    pub fn shown_paragraph(&self, block: BlockId) -> Option<&Paragraph> {
        let shown = self.shown.as_ref()?;
        shown.blocks[*self.index.get(&block)?].as_paragraph()
    }

    /// The block and the offset in its text that a position in the document
    /// shows at.
    pub fn shown_at(&self, pos: Position) -> Position {
        self.to_shown(pos)
    }

    /// The position in the document of a character of a line's block, right
    /// after the one before it.
    pub fn position_of(&self, block: BlockId, offset: usize) -> Position {
        self.in_text(Position::new(block, offset))
    }
}

impl DocumentLayout {
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The part of a page between its header and its footer.
    pub fn body(&self, page: usize) -> Bounds<Pixels> {
        self.starts[page].frame.body
    }

    /// The section whose paper and headers a page has: the one at its top,
    /// by its index.
    pub fn section_of_page(&self, page: usize) -> usize {
        self.sheets[page].section
    }

    /// Which of its section's headers and footers a page shows.
    pub fn page_kind(&self, page: usize) -> PageKind {
        self.sheets[page].kind
    }

    /// The number a page has, which is not always how many there are up to
    /// it.
    pub fn page_number(&self, page: usize) -> u32 {
        self.sheets[page].number
    }

    /// Whether an empty page comes before a page on paper: where a section
    /// starts on an odd or an even page and the one before is of the same
    /// kind, so that it would be on the back of a sheet.
    pub fn blank_before(&self, page: usize) -> bool {
        let Some(before) = page.checked_sub(1).map(|before| self.sheets[before]) else {
            return false;
        };
        let sheet = self.sheets[page];
        let starts_section = sheet.section != before.section
            && self.starts[page].from.block == self.sections[sheet.section].blocks.start;
        let start = self.sections[sheet.section].start;
        starts_section
            && matches!(start, SectionStart::EvenPage | SectionStart::OddPage)
            && sheet.number % 2 == before.number % 2
    }

    /// The story a page shows as its header or footer.
    pub fn page_story(&self, page: usize, edge: PageEdge) -> Option<StoryId> {
        let sheet = self.sheets[page];
        self.sections[sheet.section].edges(sheet.kind).get(edge)
    }

    /// The page nearest to page `near` that shows a story, and where.
    pub fn page_showing(&self, story: StoryId, near: usize) -> Option<(usize, PageEdge)> {
        let near = near.min(self.pages.len() - 1);
        let after = near..self.pages.len();
        let before = (0..near).rev();
        let on = |page: usize| {
            let edges = [PageEdge::Header, PageEdge::Footer];
            let edge = edges
                .into_iter()
                .find(|edge| self.page_story(page, *edge) == Some(story))?;
            Some((page, edge))
        };
        let (after, before) = (after.filter_map(on).next(), before.filter_map(on).next());
        [after, before]
            .into_iter()
            .flatten()
            .min_by_key(|(page, _)| page.abs_diff(near))
    }

    /// How tall the pages before page `page` are together.
    pub fn page_top(&self, page: usize) -> Pixels {
        self.tops[page]
    }

    /// The width of the widest page.
    pub fn width(&self) -> Pixels {
        self.widest
    }

    /// The height of all the pages together.
    pub fn height(&self) -> Pixels {
        let last = self.pages.len() - 1;
        self.tops[last] + self.pages[last].geometry.height
    }

    pub fn line(&self, at: LineRef) -> &PlacedLine {
        &self.pages[at.page].lines[at.line]
    }

    /// Which of the blocks laid out a block of the document is, or is in.
    pub fn block_index(&self, id: BlockId) -> Option<usize> {
        let shown = self.to_shown(Position::new(id, 0));
        self.index.get(&shown.block).copied()
    }

    /// Where the first line on a page starts, if the page has one.
    pub fn page_start(&self, page: usize) -> Option<Position> {
        let start = self.pages.get(page)?.lines.first()?.start();
        Some(self.in_text(start))
    }

    /// The place of one of a block's lines, which can go on over pages.
    pub(super) fn line_of(&self, block: &BlockLayout, line: usize) -> LineRef {
        let first = block.first_line;
        let on_page = self.pages[first.page].lines.len() - first.line;
        if line < on_page {
            return LineRef {
                line: first.line + line,
                ..first
            };
        }
        // The later pages it goes on on start with it.
        let mut page = first.page + 1;
        while let Some(next) = self.starts.get(page + 1) {
            if self.pages[page].lines.is_empty() {
                page += 1;
                continue;
            }
            let same = self.pages[page + 1].lines.first().map(|line| line.block) == Some(block.id);
            if !same || next.from.line > line {
                break;
            }
            page += 1;
        }
        LineRef {
            page,
            line: line - self.starts[page].from.line,
        }
    }

    /// The line holding a position. `upstream` picks the end of a wrapped
    /// line over the start of the next one when both are the same offset.
    pub fn placed_line(&self, pos: Position, upstream: bool) -> Option<LineRef> {
        self.line_at(self.to_shown(pos), upstream)
    }

    /// The same for a position in what is laid out.
    fn line_at(&self, pos: Position, upstream: bool) -> Option<LineRef> {
        let block = &self.blocks[self.block_index(pos.block)?];
        let lines = &block.paragraph.lines;
        let last = lines.len() - 1;
        // The first line that ends after the position, or the last one.
        let mut line = lines
            .partition_point(|line| line.range.end <= pos.offset)
            .min(last);
        if upstream
            && let Some(before) = line.checked_sub(1).map(|before| &lines[before])
            && before.ends_with == LineEnd::Wrap
            && before.range.end == pos.offset
            && pos.offset > before.range.start
        {
            line -= 1;
        }
        Some(self.line_of(block, line))
    }

    /// Where to draw the cursor for a position.
    pub fn caret(&self, pos: Position, upstream: bool) -> Option<Caret> {
        let pos = self.to_shown(pos);
        let at = self.line_at(pos, upstream)?;
        let placed = self.line(at);
        let line = placed.layout();
        let baseline = placed.at.y + line.baseline;
        Some(Caret {
            page: at.page,
            x: placed.at.x + line.left + line.x_of(pos.offset),
            top: baseline - line.ascent,
            height: line.ascent + line.descent,
            baseline,
        })
    }

    /// The page a position is on.
    pub fn page_of(&self, pos: Position) -> Option<usize> {
        self.placed_line(pos, false).map(|line| line.page)
    }

    /// The position nearest to a point on a page, relative to the page's
    /// top-left corner, and whether it is the upstream end of a wrapped line.
    /// A point in a table cell finds a position in that cell.
    pub fn hit(&self, page: usize, at: Point<Pixels>) -> Option<(Position, bool)> {
        let content = self.pages.get(page)?;
        let cell = content.cells.iter().find(|cell| cell.bounds.contains(&at));
        let lines = match cell {
            Some(cell) if !cell.lines.is_empty() => cell.lines.clone(),
            _ => content.region_near(at)?.lines.clone(),
        };
        let mut best = lines.start;
        let mut best_distance = (f32::MAX, f32::MAX);
        for index in lines {
            let placed = &content.lines[index];
            if cell.is_none()
                && placed
                    .cell
                    .and_then(|i| content.cells.get(i))
                    .is_some_and(|cell| cell.bounds.right() <= content.geometry.margin_left)
            {
                continue;
            }
            let dy = distance_outside(at.y, placed.at.y, placed.at.y + placed.layout().height);
            let (left, right) = span(content, placed);
            let dx = distance_outside(at.x, left, right);
            if (dy, dx) < best_distance {
                best = index;
                best_distance = (dy, dx);
            }
        }
        Some(self.hit_line(LineRef { page, line: best }, at.x))
    }

    fn next_line(&self, at: LineRef) -> Option<LineRef> {
        if at.line + 1 < self.pages[at.page].lines.len() {
            return Some(LineRef {
                line: at.line + 1,
                ..at
            });
        }
        // One or more pages can be occupied entirely by a drawing.
        let page =
            (at.page + 1..self.pages.len()).find(|&page| !self.pages[page].lines.is_empty())?;
        Some(LineRef { page, line: 0 })
    }

    fn line_before(&self, at: LineRef) -> Option<LineRef> {
        if let Some(line) = at.line.checked_sub(1) {
            return Some(LineRef { line, ..at });
        }
        let page = (0..at.page)
            .rev()
            .find(|&page| !self.pages[page].lines.is_empty())?;
        let line = self.pages[page].lines.len().checked_sub(1)?;
        Some(LineRef { page, line })
    }

    /// The first and the last line of the blocks `blocks`.
    fn ends(&self, blocks: Range<usize>) -> Option<(LineRef, LineRef)> {
        let blocks = self.blocks.get(blocks)?;
        let last = blocks.last()?;
        Some((
            blocks.first()?.first_line,
            self.line_of(last, last.paragraph.lines.len() - 1),
        ))
    }

    /// The line an arrow key moves to from the line `current`, below it or
    /// above it, nearest to `x` from the page's left edge. In a table it
    /// keeps to the column: from a cell's last line down is the cell below,
    /// and from the table's last row down is what follows the table.
    pub fn vertical(&self, current: LineRef, down: bool, x: Pixels) -> Option<LineRef> {
        let beside = |at: LineRef| {
            if down {
                self.next_line(at)
            } else {
                self.line_before(at)
            }
        };
        let block = self.block_index(self.line(current).block)?;
        let in_table = self.blocks[block]
            .cell
            .and_then(|place| Some((place, self.tables.get(&place.table)?)));
        let next = match in_table {
            Some((place, table)) => {
                let first = block - place.offset;
                let cell = &table.cells[place.cell];
                let at = |blocks: &Range<usize>| {
                    let (start, end) = self.ends(first + blocks.start..first + blocks.end)?;
                    Some(if down { (start, end) } else { (end, start) })
                };
                let (_, edge) = at(&cell.blocks)?;
                if current != edge {
                    return beside(current);
                }
                let row = if down {
                    Some(cell.row + cell.row_span)
                } else {
                    cell.row.checked_sub(1)
                };
                let beside_cell = row.and_then(|row| {
                    table.cells.iter().find(|other| {
                        (other.row..other.row + other.row_span).contains(&row)
                            && (other.column..other.column + other.column_span)
                                .contains(&cell.column)
                    })
                });
                if let Some(other) = beside_cell {
                    return Some(at(&other.blocks)?.0);
                }
                // Out of the table: past its first or last line.
                beside(at(&(0..table.blocks))?.1)?
            }
            None => beside(current)?,
        };
        // Into a table: the cell of its first or last row nearest to `x`.
        let block = self.block_index(self.line(next).block)?;
        let entered = self.blocks[block]
            .cell
            .and_then(|place| Some((place, self.tables.get(&place.table)?)));
        let Some((place, table)) = entered else {
            return Some(next);
        };
        let row = table.cells[place.cell].row;
        let x = x - self.line(next).at.x;
        let nearest = table
            .cells
            .iter()
            .filter(|cell| cell.row == row)
            .min_by(|a, b| {
                let da = distance_outside(x, a.left, a.left + a.width);
                let db = distance_outside(x, b.left, b.left + b.width);
                da.total_cmp(&db)
            })?;
        let first = block - place.offset;
        let (start, end) = self.ends(first + nearest.blocks.start..first + nearest.blocks.end)?;
        Some(if down { start } else { end })
    }

    /// The position on a line nearest to an x position from the page's left
    /// edge.
    pub fn hit_line(&self, at: LineRef, x: Pixels) -> (Position, bool) {
        let placed = self.line(at);
        let line = placed.layout();
        let is_last = placed.ends_paragraph();
        let local = x - placed.at.x - line.left;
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
        let pos = Position::new(placed.block, best.0);
        (self.in_text(pos), upstream)
    }

    /// The first and last cursor positions on a line. The end is upstream
    /// on a wrapped line.
    pub fn line_ends(&self, at: LineRef) -> ((Position, bool), (Position, bool)) {
        let placed = self.line(at);
        let line = placed.layout();
        let start = (placed.start(), false);
        let end = if placed.ends_paragraph() {
            (
                Position::new(placed.block, placed.paragraph.text.len()),
                false,
            )
        } else if line.ends_with == LineEnd::Wrap {
            (Position::new(placed.block, line.range.end), true)
        } else {
            let before_break = line
                .positions
                .iter()
                .rev()
                .nth(1)
                .map_or(line.range.start, |p| p.0);
            (Position::new(placed.block, before_break), false)
        };
        let [start, end] = [start, end].map(|(pos, upstream)| (self.in_text(pos), upstream));
        (start, end)
    }

    /// Rectangles covering the text between two positions in document order
    /// on the pages `pages`, with their pages, relative to each page's
    /// top-left corner.
    pub fn range_rects(
        &self,
        start: Position,
        end: Position,
        pages: Range<usize>,
    ) -> Vec<(usize, Bounds<Pixels>)> {
        let mut rects = Vec::new();
        let (start, end) = (self.to_shown(start), self.to_shown(end));
        let (Some(first), Some(last)) = (self.line_at(start, false), self.line_at(end, true))
        else {
            return rects;
        };
        let pages = pages.start.max(first.page)..pages.end.min(last.page + 1);
        for page in pages {
            for (index, placed) in self.pages[page].lines.iter().enumerate() {
                let at = LineRef { page, line: index };
                if at < first || at > last {
                    continue;
                }
                let line = placed.layout();
                let x0 = if at == first {
                    line.x_of(start.offset)
                } else {
                    px(0.)
                };
                let mut x1 = if at == last {
                    line.x_of(end.offset)
                } else {
                    line.end_x()
                };
                if at != last && (placed.ends_paragraph() || line.ends_with != LineEnd::Wrap) {
                    x1 += pt(PARAGRAPH_MARK_PT);
                }
                if x1 <= x0 {
                    continue;
                }
                let origin = placed.at + point(line.left + x0, px(0.));
                rects.push((page, Bounds::new(origin, size(x1 - x0, line.height))));
            }
        }
        rects
    }
}

impl Page {
    /// The region with text nearest to a point on the page.
    fn region_near(&self, at: Point<Pixels>) -> Option<&Region> {
        let distance = |region: &Region| {
            let bounds = region.bounds;
            let dx = distance_outside(at.x, bounds.left(), bounds.right());
            let dy = distance_outside(at.y, bounds.top(), bounds.bottom());
            dx.hypot(dy)
        };
        self.regions
            .iter()
            .filter(|region| !region.lines.is_empty())
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }
}

/// The left and right edges of what a line may fill on its page: its cell,
/// or anywhere.
fn span(page: &Page, line: &PlacedLine) -> (Pixels, Pixels) {
    let cell: Option<&CellBox> = line.cell.and_then(|cell| page.cells.get(cell));
    cell.map_or((px(f32::MIN), px(f32::MAX)), |cell| {
        (cell.bounds.left(), cell.bounds.right())
    })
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
