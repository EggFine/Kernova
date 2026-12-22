//! Placing lines and table rows on pages, one page at a time.

use super::table::{CellBox, TableLayout};
use super::{BlockLayout, ParagraphLayout, pt};
use crate::breaking::LineEnd;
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

struct Filling<'a> {
    flow: &'a Flow<'a>,
    filled: Filled,
    /// The part of the page being filled.
    region: Bounds<Pixels>,
    /// Where the next line goes, from the region's top.
    y: Pixels,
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
        let flow = self.flow;
        let first_line = self.filled.page.lines.len();
        let mut at = from;
        self.filled.next = loop {
            self.look_at(at.block);
            let Some(block) = flow.blocks.get(at.block) else {
                break None;
            };
            let table = block
                .cell
                .and_then(|cell| Some((cell, flow.tables.get(&cell.table)?)));
            let next = match table {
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
            self.y += paragraph.space_before;
            if paragraph.keep_with_next {
                self.look_at(at.block + 1);
                if let Some(next) = self.flow.blocks.get(at.block + 1) {
                    let needed = paragraph.lines_height()
                        + paragraph.space_after
                        + next.paragraph.space_before
                        + next.paragraph.lines[0].height;
                    if self.overflows(needed) && needed <= self.region.size.height {
                        return Next::Break(at);
                    }
                }
            }
        }
        for (index, line) in paragraph.lines.iter().enumerate().skip(at.line) {
            let here = FlowPoint { line: index, ..at };
            if self.overflows(line.height) {
                return Next::Break(here);
            }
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
            // A line always follows a page break, if only an empty one.
            if line.ends_with == LineEnd::PageBreak && index + 1 < paragraph.lines.len() {
                return self.end_page(FlowPoint {
                    line: index + 1,
                    ..at
                });
            }
        }
        self.y += paragraph.space_after;
        Next::Continue(FlowPoint {
            block: at.block + 1,
            line: 0,
        })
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
            let height = table.rows[band.clone()]
                .iter()
                .fold(px(0.), |sum, row| sum + row.height);
            let last = table
                .rows
                .get(band.end)
                .map_or(table.blocks, |next| next.first_block);
            self.look_at(first + last.max(1) - 1);
            if !starts_page && self.overflows(height) {
                ended = Some(FlowPoint {
                    block: first + table.rows[row].first_block,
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
            let mut block = first + table.rows[row].first_block;
            for (index, line) in page.lines.iter().enumerate().skip(first_line) {
                if line.line == 0 {
                    self.filled.first_lines.push((block, index));
                    block += 1;
                }
            }
            self.y += height;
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
}
