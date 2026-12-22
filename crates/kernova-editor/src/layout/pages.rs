//! Placing lines and table rows on pages, one page at a time.

use super::table::{CellBox, TableLayout};
use super::{BlockLayout, CellPlace, ParagraphLayout, pt};
use gpui_kit::{Bounds, Pixels, Point, point, px, size};
use kernova_document::{BlockId, PageSetup, TableId};
use std::collections::HashMap;
use std::ops::{ControlFlow, Range};
use std::rc::Rc;

/// Page size and margins in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageGeometry {
    pub width: Pixels,
    pub height: Pixels,
    pub margin_top: Pixels,
    pub margin_left: Pixels,
    pub content_width: Pixels,
    pub content_height: Pixels,
    /// From the page's top edge to the header's top.
    pub header: Pixels,
    /// From the page's bottom edge to the footer's bottom.
    pub footer: Pixels,
}

impl PageGeometry {
    pub(super) fn new(page: &PageSetup) -> Self {
        PageGeometry {
            width: pt(page.width),
            height: pt(page.height),
            margin_top: pt(page.margins.top),
            margin_left: pt(page.margins.left),
            content_width: pt(page.content_width()).max(px(1.)),
            content_height: pt(page.content_height()).max(px(1.)),
            header: pt(page.margins.header),
            footer: pt(page.margins.footer),
        }
    }

    /// The part between the margins.
    pub fn body(&self) -> Bounds<Pixels> {
        Bounds::new(
            point(self.margin_left, self.margin_top),
            size(self.content_width, self.content_height),
        )
    }
}

/// What is on a page. It holds the layouts it shows, so that it stays as it
/// is while the document changes around it.
#[derive(Clone, Debug)]
pub struct Page {
    /// Its paper and margins.
    pub geometry: PageGeometry,
    /// The parts of the page that text runs down, in reading order. There is
    /// at least one.
    pub regions: Vec<Region>,
    /// The page's lines, in reading order: one region's after another's.
    pub lines: Vec<PlacedLine>,
    /// The page's table cells, in reading order.
    pub cells: Vec<CellBox>,
    /// Tables' heading rows drawn again on this page, which they run onto.
    pub repeated: Vec<RepeatedRows>,
}

/// A part of a page that text runs down, such as the one between its
/// margins.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    /// Its edges, from the page's top-left corner.
    pub bounds: Bounds<Pixels>,
    /// Its lines, as indices into the page's.
    pub lines: Range<usize>,
}

/// A line's place on a page.
#[derive(Clone, Debug)]
pub struct PlacedLine {
    pub block: BlockId,
    pub paragraph: Rc<ParagraphLayout>,
    /// Index of the line within the paragraph.
    pub line: usize,
    /// The top of the line, at the left edge of the region it is in, from
    /// the page's top-left corner. The line itself starts at its layout's
    /// `left` from here.
    pub at: Point<Pixels>,
    /// The index in [`Page::cells`] of the cell it is in.
    pub cell: Option<usize>,
}

/// Rows drawn again on a later page than the one they are on. They show and
/// print but cannot be edited there.
#[derive(Clone, Debug, Default)]
pub struct RepeatedRows {
    pub lines: Vec<PlacedLine>,
    pub cells: Vec<CellBox>,
}

/// A place where a page can start: a line of a block, or the row of a table
/// that starts with the block. Every page starts at the top of its text
/// with nothing left over from the page before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FlowPoint {
    pub block: usize,
    pub line: usize,
}

/// Where a page starts and what decided what is on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PageStart {
    pub from: FlowPoint,
    /// The last block that was looked at, which is often the first on the
    /// next page. It is one past the last block if the page took them all:
    /// blocks added there would be on this page.
    pub reach: usize,
}

/// A page as it is filled.
pub(super) struct Filled {
    pub page: Page,
    pub reach: usize,
    /// Where the next page starts, if there is more.
    pub next: Option<FlowPoint>,
    /// The blocks whose first line is on the page, with that line's index.
    pub first_lines: Vec<(usize, usize)>,
}

/// The text to place on pages.
pub(super) struct Flow<'a> {
    pub blocks: &'a [BlockLayout],
    pub tables: &'a HashMap<TableId, Rc<TableLayout>>,
    pub geometry: PageGeometry,
    /// The parts of each page that the text runs down, one after another.
    pub regions: &'a [Bounds<Pixels>],
}

impl Flow<'_> {
    /// The cell a block is in, and its table.
    fn table_at(&self, block: usize) -> Option<(CellPlace, &TableLayout)> {
        let cell = self.blocks[block].cell?;
        Some((cell, self.tables.get(&cell.table)?))
    }

    /// Fills the page that starts at `from`.
    pub fn page(&self, from: FlowPoint) -> Filled {
        let mut filling = Filling {
            flow: self,
            filled: Filled {
                page: Page {
                    geometry: self.geometry,
                    regions: Vec::new(),
                    lines: Vec::new(),
                    cells: Vec::new(),
                    repeated: Vec::new(),
                },
                reach: from.block,
                next: Some(from),
                first_lines: Vec::new(),
            },
            region: Bounds::default(),
            y: px(0.),
            kept: false,
            page_ended: false,
        };
        for &region in self.regions {
            if let Some(from) = filling.filled.next
                && !filling.page_ended
            {
                filling.region(region, from);
            }
        }
        filling.filled
    }
}

/// A paragraph, or rows of a table that stay together.
struct Unit {
    /// The space above it, unless it is at the top of a page.
    space_before: Pixels,
    height: Pixels,
    /// The height of the least of it that can be at the bottom of a page.
    first_part: Pixels,
    /// Whether it goes on a new page whatever is before it.
    starts_page: bool,
    keeps_with_next: bool,
    /// The block after it.
    next: usize,
}

struct Filling<'a> {
    flow: &'a Flow<'a>,
    filled: Filled,
    /// The part of the page being filled.
    region: Bounds<Pixels>,
    /// Where the next line goes, from the region's top.
    y: Pixels,
    /// Whether what is above in the region is kept on one page with what
    /// goes next, so that the page cannot break between them.
    kept: bool,
    /// Whether a page break leaves the rest of the page empty.
    page_ended: bool,
}

/// Where to go on after some text: on in the same region, or, on a break, in
/// the next one.
type Next = ControlFlow<FlowPoint, FlowPoint>;

impl Filling<'_> {
    /// Fills a region with the text from `from` on.
    fn region(&mut self, region: Bounds<Pixels>, from: FlowPoint) {
        self.region = region;
        self.y = px(0.);
        self.kept = false;
        let flow = self.flow;
        let first_line = self.filled.page.lines.len();
        let mut at = from;
        self.filled.next = loop {
            self.look_at(at.block);
            if at.block >= flow.blocks.len() {
                break None;
            }
            let next = match flow.table_at(at.block) {
                Some((cell, table)) => {
                    let first = at.block - cell.offset;
                    let row = table.cells[cell.cell].row;
                    self.table(cell.table, table, first, row)
                }
                None => self.paragraph(at),
            };
            match next {
                Next::Continue(next) => at = next,
                Next::Break(next) => break Some(next),
            }
        };
        self.filled.page.regions.push(Region {
            bounds: region,
            lines: first_line..self.filled.page.lines.len(),
        });
    }

    /// Where the next line goes on the page.
    fn here(&self) -> Point<Pixels> {
        self.region.origin + point(px(0.), self.y)
    }

    /// Notes that what is in `block` decides what is on the page.
    fn look_at(&mut self, block: usize) {
        self.filled.reach = self.filled.reach.max(block);
    }

    /// Ends the page: the next one starts at `next`.
    fn end_page(&mut self, next: FlowPoint) -> Next {
        self.page_ended = true;
        Next::Break(next)
    }

    /// Whether something `height` tall no longer fits. Something always
    /// goes in a region, however tall.
    fn overflows(&self, height: Pixels) -> bool {
        self.y > px(0.) && self.y + height > self.region.size.height
    }

    /// Places a paragraph from one of its lines on.
    fn paragraph(&mut self, at: FlowPoint) -> Next {
        let block = &self.flow.blocks[at.block];
        let paragraph = &block.paragraph;
        let starts = at.line == 0;
        if starts && paragraph.page_break_before && !self.filled.page.lines.is_empty() {
            return self.end_page(at);
        }
        if starts && self.y > px(0.) {
            if !self.kept && !self.has_room_to_keep(at.block) {
                return Next::Break(at);
            }
            self.y += paragraph.space_before;
        }
        let unbroken = paragraph.unbroken(at.line);
        let end = self.lines_here(paragraph, unbroken.clone());
        for (index, line) in paragraph.lines[..end].iter().enumerate().skip(at.line) {
            if index == 0 {
                let place = (at.block, self.filled.page.lines.len());
                self.filled.first_lines.push(place);
            }
            self.filled.page.lines.push(PlacedLine {
                block: block.id,
                paragraph: paragraph.clone(),
                line: index,
                at: self.here(),
                cell: None,
            });
            self.y += line.height;
        }
        let next = FlowPoint { line: end, ..at };
        if end < unbroken.end {
            return Next::Break(next);
        }
        if end < paragraph.lines.len() {
            return self.end_page(next);
        }
        self.y += paragraph.space_after;
        self.kept = paragraph.keep_with_next;
        Next::Continue(FlowPoint {
            block: at.block + 1,
            line: 0,
        })
    }

    /// Up to which of a paragraph's lines go here: as many as fit, unless
    /// the paragraph has rules against breaking there. A page that has no
    /// place to break by the rules breaks where it is full.
    fn lines_here(&self, paragraph: &ParagraphLayout, lines: Range<usize>) -> usize {
        let mut y = self.y;
        let fit = (paragraph.lines[lines.clone()].iter())
            .take_while(|line| {
                let fits = y == px(0.) || y + line.height <= self.region.size.height;
                y += line.height;
                fits
            })
            .count();
        let fit = lines.start + fit;
        if fit == lines.end {
            return fit;
        }
        let mut end = fit;
        if paragraph.keep_lines {
            end = lines.start;
        } else if paragraph.widow_control && fit > lines.start {
            if end + 1 == lines.end {
                end -= 1;
            }
            if end == 1 {
                end = 0;
            }
        }
        // At the top of a page there is no better place to go to.
        if end <= lines.start && self.y == px(0.) {
            fit
        } else {
            end.max(lines.start)
        }
    }

    /// Whether what starts with `block`, and what it is kept on one page
    /// with, fits on the rest of this one.
    fn has_room_to_keep(&mut self, block: usize) -> bool {
        let mut unit = self.unit(block);
        let mut needed = px(0.);
        while unit.keeps_with_next {
            self.look_at(unit.next);
            if unit.next == self.flow.blocks.len() {
                break;
            }
            let next = self.unit(unit.next);
            if next.starts_page {
                break;
            }
            needed += unit.space_before + unit.height;
            if self.overflows(needed) {
                return false;
            }
            unit = next;
        }
        if needed == px(0.) {
            return true;
        }
        self.look_at(unit.next - 1);
        !self.overflows(needed + unit.space_before + unit.first_part)
    }

    /// The paragraph, or the rows of a table, that start with a block.
    fn unit(&self, block: usize) -> Unit {
        let flow = self.flow;
        let paragraph = &flow.blocks[block].paragraph;
        if let Some((cell, table)) = flow.table_at(block) {
            let band = table.band(table.cells[cell.cell].row);
            let height = table.height_of(band.clone());
            return Unit {
                space_before: px(0.),
                height,
                first_part: height,
                starts_page: false,
                keeps_with_next: paragraph.keep_with_next,
                next: block - cell.offset + table.first_block(band.end),
            };
        }
        let lines = paragraph.unbroken(0);
        let height = paragraph.height_of(lines.clone());
        let first_lines = match lines.len() {
            count if paragraph.keep_lines => count,
            // Two of three lines would leave the last one alone.
            count @ ..=3 if paragraph.widow_control => count,
            _ if paragraph.widow_control => 2,
            _ => 1,
        };
        Unit {
            space_before: paragraph.space_before,
            height: height + paragraph.space_after,
            first_part: paragraph.height_of(0..first_lines),
            starts_page: paragraph.page_break_before,
            keeps_with_next: paragraph.keep_with_next && lines.end == paragraph.lines.len(),
            next: block + 1,
        }
    }

    /// Places the rows of a table from `row` on. Its blocks start at
    /// `first`.
    ///
    /// Rows that a merged cell joins stay together: those that do not fit
    /// on the page start the next one, after the table's heading rows again,
    /// and those taller than a page run off its bottom.
    fn table(&mut self, id: TableId, table: &TableLayout, first: usize, mut row: usize) -> Next {
        let flow = self.flow;
        let blocks = &flow.blocks[first..first + table.blocks];
        if row > 0 && row >= table.repeated && table.repeated > 0 {
            let mut repeated = RepeatedRows::default();
            table.place(
                id,
                0..table.repeated,
                self.here(),
                blocks,
                &mut repeated.lines,
                &mut repeated.cells,
            );
            self.y += table.repeated_height();
            self.filled.page.repeated.push(repeated);
        }
        let first_cell = self.filled.page.cells.len();
        let mut starts_page = row > 0;
        let mut ended = None;
        while row < table.rows.len() {
            let band = table.band(row);
            let height = table.height_of(band.clone());
            let start = first + table.first_block(row);
            self.look_at(first + table.first_block(band.end).max(1) - 1);
            if !starts_page
                && (self.overflows(height) || !self.kept && !self.has_room_to_keep(start))
            {
                ended = Some(FlowPoint {
                    block: start,
                    line: 0,
                });
                break;
            }
            starts_page = false;
            let here = self.here();
            let page = &mut self.filled.page;
            let first_line = page.lines.len();
            table.place(
                id,
                band.clone(),
                here,
                blocks,
                &mut page.lines,
                &mut page.cells,
            );
            // The band's lines are those of its blocks, in order.
            let mut block = start;
            for (index, line) in page.lines.iter().enumerate().skip(first_line) {
                if line.line == 0 {
                    self.filled.first_lines.push((block, index));
                    block += 1;
                }
            }
            self.y += height;
            self.kept = flow.blocks[start].paragraph.keep_with_next;
            row = band.end;
        }
        // The last row on the page draws its bottom edge itself.
        for cell in &mut self.filled.page.cells[first_cell..] {
            cell.bottom_edge = cell.row + cell.row_span >= row;
        }
        match ended {
            Some(next) => Next::Break(next),
            None => Next::Continue(FlowPoint {
                block: first + table.blocks,
                line: 0,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{LineLayout, LineRef, State};
    use super::*;
    use crate::breaking::LineEnd;
    use kernova_document::PageSetup;

    const LINE: f32 = 20.0;

    /// A paragraph of lines 20 pixels tall, with a page break after the
    /// `broken`th.
    fn paragraph(id: u64, lines: usize, broken: Option<usize>) -> BlockLayout {
        let line = |index| LineLayout {
            range: index..index + 1,
            left: px(0.),
            positions: vec![(index, px(0.)), (index + 1, px(10.))],
            pieces: Vec::new(),
            images: Vec::new(),
            ascent: px(15.),
            descent: px(5.),
            height: px(LINE),
            baseline: px(15.),
            ends_with: match broken {
                Some(broken) if broken == index => LineEnd::PageBreak,
                _ => LineEnd::Wrap,
            },
        };
        BlockLayout {
            id: BlockId(id),
            paragraph: Rc::new(ParagraphLayout {
                lines: (0..lines).map(line).collect(),
                ..ParagraphLayout::default()
            }),
            item: None,
            cell: None,
            first_line: LineRef { page: 0, line: 0 },
            state: State::Clean,
        }
    }

    /// Fills a page of two columns that hold three lines each.
    fn two_columns(blocks: &[BlockLayout], from: FlowPoint) -> Filled {
        let column = |x: f32| Bounds::new(point(px(x), px(50.)), size(px(100.), px(LINE * 3.0)));
        Flow {
            blocks,
            tables: &HashMap::new(),
            geometry: PageGeometry::new(&PageSetup::a4()),
            regions: &[column(40.), column(160.)],
        }
        .page(from)
    }

    fn start() -> FlowPoint {
        FlowPoint { block: 0, line: 0 }
    }

    #[test]
    fn text_goes_on_in_the_next_region() {
        let blocks = [paragraph(1, 2, None), paragraph(2, 7, None)];
        let filled = two_columns(&blocks, start());
        let lines = &filled.page.lines;
        let places: Vec<_> = lines.iter().map(|line| (line.block.0, line.line)).collect();
        assert_eq!(places, [(1, 0), (1, 1), (2, 0), (2, 1), (2, 2), (2, 3)]);
        assert_eq!(lines[2].at, point(px(40.), px(50. + LINE * 2.0)));
        assert_eq!(lines[3].at, point(px(160.), px(50.)));
        let regions: Vec<_> = filled
            .page
            .regions
            .iter()
            .map(|r| r.lines.clone())
            .collect();
        assert_eq!(regions, [0..3, 3..6]);
        assert_eq!(filled.next, Some(FlowPoint { block: 1, line: 4 }));
        assert_eq!(
            (filled.reach, filled.first_lines),
            (1, vec![(0, 0), (1, 2)])
        );

        // The rest leaves the second column empty, with nothing after it.
        let rest = two_columns(&blocks, filled.next.unwrap());
        assert_eq!(rest.page.lines.len(), 3);
        assert_eq!((rest.next, rest.reach), (None, 2));
    }

    #[test]
    fn a_page_break_leaves_the_other_regions_empty() {
        let blocks = [paragraph(1, 3, Some(0)), paragraph(2, 1, None)];
        let filled = two_columns(&blocks, start());
        assert_eq!(filled.page.lines.len(), 1);
        assert_eq!(filled.next, Some(FlowPoint { block: 0, line: 1 }));
    }

    /// Which lines of which paragraphs each page holds, on pages that are
    /// `height` lines tall.
    fn pages(blocks: &[BlockLayout], height: f32) -> Vec<Vec<(u64, Range<usize>)>> {
        let body = Bounds::new(point(px(0.), px(0.)), size(px(100.), px(LINE * height)));
        let flow = Flow {
            blocks,
            tables: &HashMap::new(),
            geometry: PageGeometry::new(&PageSetup::a4()),
            regions: &[body],
        };
        let mut pages = Vec::new();
        let mut next = Some(start());
        while let Some(from) = next {
            assert!(pages.len() < 20, "pages that get nowhere: {pages:?}");
            let filled = flow.page(from);
            let mut page: Vec<(u64, Range<usize>)> = Vec::new();
            for line in &filled.page.lines {
                match page.last_mut() {
                    Some((id, lines)) if *id == line.block.0 => lines.end = line.line + 1,
                    _ => page.push((line.block.0, line.line..line.line + 1)),
                }
            }
            pages.push(page);
            next = filled.next;
        }
        pages
    }

    /// A paragraph with rules on where a page can break.
    fn ruled(id: u64, lines: usize, rules: impl Fn(&mut ParagraphLayout)) -> BlockLayout {
        let mut block = paragraph(id, lines, None);
        rules(Rc::get_mut(&mut block.paragraph).unwrap());
        block
    }

    fn widows(id: u64, lines: usize) -> BlockLayout {
        ruled(id, lines, |p| p.widow_control = true)
    }

    fn kept(id: u64, lines: usize) -> BlockLayout {
        ruled(id, lines, |p| p.keep_with_next = true)
    }

    #[test]
    fn neither_the_first_nor_the_last_line_is_left_alone() {
        let above = |lines| paragraph(1, lines, None);
        assert_eq!(
            pages(&[above(4), paragraph(2, 3, None)], 5.0),
            [vec![(1, 0..4), (2, 0..1)], vec![(2, 1..3)]]
        );
        assert_eq!(
            pages(&[above(4), widows(2, 3)], 5.0),
            [vec![(1, 0..4)], vec![(2, 0..3)]]
        );
        // Neither one line nor two of three can stay.
        assert_eq!(
            pages(&[above(3), widows(2, 3)], 5.0),
            [vec![(1, 0..3)], vec![(2, 0..3)]]
        );
        assert_eq!(
            pages(&[above(1), widows(2, 5)], 5.0),
            [vec![(1, 0..1), (2, 0..3)], vec![(2, 3..5)]]
        );
        assert_eq!(
            pages(&[widows(1, 11)], 5.0),
            [vec![(1, 0..5)], vec![(1, 5..9)], vec![(1, 9..11)]]
        );
        // Pages with room for one line only.
        assert_eq!(
            pages(&[widows(1, 2)], 1.0),
            [vec![(1, 0..1)], vec![(1, 1..2)]]
        );
    }

    #[test]
    fn a_paragraphs_lines_keep_together() {
        let whole = |lines| ruled(2, lines, |p| p.keep_lines = true);
        assert_eq!(
            pages(&[paragraph(1, 3, None), whole(4)], 5.0),
            [vec![(1, 0..3)], vec![(2, 0..4)]]
        );
        assert_eq!(
            pages(&[paragraph(1, 3, None), whole(6)], 5.0),
            [vec![(1, 0..3)], vec![(2, 0..5)], vec![(2, 5..6)]]
        );
    }

    #[test]
    fn paragraphs_kept_with_the_next_go_with_it() {
        let above = paragraph(1, 2, None);
        assert_eq!(
            pages(&[above.clone(), kept(2, 1), kept(3, 1), widows(4, 4)], 5.0),
            [
                vec![(1, 0..2)],
                vec![(2, 0..1), (3, 0..1), (4, 0..2)],
                vec![(4, 2..4)]
            ]
        );
        // One line of an ordinary paragraph is enough.
        assert_eq!(
            pages(
                &[above.clone(), kept(2, 1), kept(3, 1), paragraph(4, 4, None)],
                5.0
            ),
            [
                vec![(1, 0..2), (2, 0..1), (3, 0..1), (4, 0..1)],
                vec![(4, 1..4)]
            ]
        );
        // More than fits on a page starts one and breaks where it is full.
        let many: Vec<_> = (2..9).map(|id| kept(id, 1)).collect();
        let lines = |ids: Range<u64>| ids.map(|id| (id, 0..1)).collect::<Vec<_>>();
        assert_eq!(pages(&many, 5.0), [lines(2..7), lines(7..9)]);
        let many: Vec<_> = [above.clone()].into_iter().chain(many).collect();
        assert_eq!(
            pages(&many, 5.0),
            [vec![(1, 0..2)], lines(2..7), lines(7..9)]
        );
        // Nothing is kept with what starts a page or is not there.
        let new_page = ruled(3, 1, |p| p.page_break_before = true);
        assert_eq!(
            pages(&[above.clone(), kept(2, 4), new_page], 5.0),
            [vec![(1, 0..2), (2, 0..3)], vec![(2, 3..4)], vec![(3, 0..1)]]
        );
        assert_eq!(
            pages(&[above, kept(2, 4)], 5.0),
            [vec![(1, 0..2), (2, 0..3)], vec![(2, 3..4)]]
        );
    }

    #[test]
    fn the_space_above_a_paragraph_goes_at_the_top_of_a_page() {
        let spaced = |id, lines| {
            ruled(id, lines, |p| {
                p.space_before = px(LINE);
                p.keep_with_next = true;
            })
        };
        // Together they fill a page, with no space above the first.
        assert_eq!(
            pages(
                &[paragraph(1, 1, None), spaced(2, 4), paragraph(3, 1, None)],
                5.0
            ),
            [vec![(1, 0..1)], vec![(2, 0..4), (3, 0..1)]]
        );
        assert_eq!(
            pages(
                &[paragraph(1, 1, None), spaced(2, 2), paragraph(3, 1, None)],
                5.0
            ),
            [vec![(1, 0..1), (2, 0..2), (3, 0..1)]]
        );
    }
}
