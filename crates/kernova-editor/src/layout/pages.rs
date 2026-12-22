//! Placing lines and table rows on pages, one page at a time.

use super::table::{CellBox, TableLayout};
use super::{BlockLayout, ParagraphLayout, pt};
use crate::breaking::LineEnd;
use gpui_kit::{Pixels, px};
use kernova_document::{BlockId, PageSetup, TableId};
use std::collections::HashMap;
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
}

/// What is on a page. It holds the layouts it shows, so that it stays as it
/// is while the document changes around it.
#[derive(Clone, Debug, Default)]
pub struct Page {
    /// The page's lines, in reading order.
    pub lines: Vec<PlacedLine>,
    /// The page's table cells, in reading order.
    pub cells: Vec<CellBox>,
    /// Tables' heading rows drawn again on this page, which they run onto.
    pub repeated: Vec<RepeatedRows>,
}

/// A line's place on a page.
#[derive(Clone, Debug)]
pub struct PlacedLine {
    pub block: BlockId,
    pub paragraph: Rc<ParagraphLayout>,
    /// Index of the line within the paragraph.
    pub line: usize,
    /// Top of the line, from the top of the page's content area.
    pub y: Pixels,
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
    pub height: Pixels,
}

impl Flow<'_> {
    /// Fills the page that starts at `from`.
    pub fn page(&self, from: FlowPoint) -> Filled {
        let mut filling = Filling {
            flow: self,
            filled: Filled {
                page: Page::default(),
                reach: from.block,
                next: None,
                first_lines: Vec::new(),
            },
            y: px(0.),
        };
        let mut at = Some(from);
        while let Some(point) = at {
            filling.look_at(point.block);
            let Some(block) = self.blocks.get(point.block) else {
                break;
            };
            let table = block
                .cell
                .and_then(|cell| Some((cell, self.tables.get(&cell.table)?)));
            at = match table {
                Some((cell, table)) => {
                    let first = point.block - cell.offset;
                    let row = table.cells[cell.cell].row;
                    filling.table(cell.table, table, first, row)
                }
                None => filling.paragraph(point),
            };
        }
        filling.filled
    }
}

struct Filling<'a> {
    flow: &'a Flow<'a>,
    filled: Filled,
    /// Where the next line goes, from the top of the page's text.
    y: Pixels,
}

impl Filling<'_> {
    /// Notes that what is in `block` decides what is on the page.
    fn look_at(&mut self, block: usize) {
        self.filled.reach = self.filled.reach.max(block);
    }

    /// Ends the page: the next one starts at `next`.
    fn end(&mut self, next: FlowPoint) -> Option<FlowPoint> {
        self.filled.next = Some(next);
        None
    }

    /// Whether something `height` tall no longer fits. Something always
    /// goes on a page, however tall.
    fn overflows(&self, height: Pixels) -> bool {
        self.y > px(0.) && self.y + height > self.flow.height
    }

    /// Places a paragraph from one of its lines on. Returns where to go on,
    /// or `None` if the page ended.
    fn paragraph(&mut self, at: FlowPoint) -> Option<FlowPoint> {
        let block = &self.flow.blocks[at.block];
        let paragraph = &block.paragraph;
        if at.line == 0 && self.y > px(0.) {
            if paragraph.page_break_before {
                return self.end(at);
            }
            self.y += paragraph.space_before;
            if paragraph.keep_with_next {
                self.look_at(at.block + 1);
                if let Some(next) = self.flow.blocks.get(at.block + 1) {
                    let needed = paragraph.lines_height()
                        + paragraph.space_after
                        + next.paragraph.space_before
                        + next.paragraph.lines[0].height;
                    if self.overflows(needed) && needed <= self.flow.height {
                        return self.end(at);
                    }
                }
            }
        }
        for (index, line) in paragraph.lines.iter().enumerate().skip(at.line) {
            let here = FlowPoint { line: index, ..at };
            if self.overflows(line.height) {
                return self.end(here);
            }
            if index == 0 {
                let place = (at.block, self.filled.page.lines.len());
                self.filled.first_lines.push(place);
            }
            self.filled.page.lines.push(PlacedLine {
                block: block.id,
                paragraph: paragraph.clone(),
                line: index,
                y: self.y,
                cell: None,
            });
            self.y += line.height;
            // A line always follows a page break, if only an empty one.
            if line.ends_with == LineEnd::PageBreak && index + 1 < paragraph.lines.len() {
                return self.end(FlowPoint {
                    line: index + 1,
                    ..at
                });
            }
        }
        self.y += paragraph.space_after;
        Some(FlowPoint {
            block: at.block + 1,
            line: 0,
        })
    }

    /// Places the rows of a table from `row` on. Its blocks start at
    /// `first`. Returns where to go on after the table, or `None` if the
    /// page ended.
    ///
    /// Rows that a merged cell joins stay together: those that do not fit
    /// on the page start the next one, after the table's heading rows again,
    /// and those taller than a page run off its bottom.
    fn table(
        &mut self,
        id: TableId,
        table: &TableLayout,
        first: usize,
        mut row: usize,
    ) -> Option<FlowPoint> {
        let blocks = &self.flow.blocks[first..first + table.blocks];
        if row > 0 && row >= table.repeated && table.repeated > 0 {
            let mut repeated = RepeatedRows::default();
            table.place(
                id,
                0..table.repeated,
                self.y,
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
            let page = &mut self.filled.page;
            let first_line = page.lines.len();
            table.place(
                id,
                band.clone(),
                self.y,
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
            Some(next) => self.end(next),
            None => Some(FlowPoint {
                block: first + table.blocks,
                line: 0,
            }),
        }
    }
}
