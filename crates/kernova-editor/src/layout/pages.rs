//! Placing lines and table rows on pages, one page at a time.

use super::sections::{PageFrame, SectionLayout, Sheet};
use super::table::{CellBox, TableLayout};
use super::{BlockLayout, CellPlace, ParagraphLayout, pt};
use gpui_kit::{Bounds, Pixels, Point, point, px, size};
use kernova_document::{BlockId, PageSetup, SectionStart, TableId};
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
    pub fn new(page: &PageSetup) -> Self {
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
    /// In drawing order within each layer, in unzoomed page coordinates.
    pub floating: Vec<super::FloatingPicture>,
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

/// How far left of the text the lines beside what changed are, in points.
const CHANGE_BAR_PT: f32 = 9.0;

impl Page {
    /// Where the lines beside what changed go, left of the text: how far
    /// from the page's left edge they are, and from where to where they go
    /// down it.
    pub fn change_bars(&self) -> (Pixels, Vec<Range<Pixels>>) {
        let repeated = self.repeated.iter().flat_map(|rows| &rows.lines);
        let changed = (self.lines.iter().chain(repeated)).filter(|line| line.layout().is_changed);
        let mut bars: Vec<Range<Pixels>> = changed
            .map(|line| line.at.y..line.at.y + line.layout().height)
            .collect();
        bars.sort_by(|a, b| f32::from(a.start).total_cmp(&f32::from(b.start)));
        bars.dedup_by(|next, last| {
            let goes_on = next.start <= last.end + px(1.);
            if goes_on {
                last.end = last.end.max(next.end);
            }
            goes_on
        });
        let left = self.regions[0].bounds.left() - pt(CHANGE_BAR_PT);
        (left, bars)
    }

    /// Cuts the page off below its text.
    pub(super) fn end_at(&mut self, bottom: Pixels) {
        self.geometry.height = bottom;
        self.geometry.content_height = bottom;
        for region in &mut self.regions {
            region.bounds.size.height = bottom - region.bounds.origin.y;
        }
    }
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
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PageStart {
    pub from: FlowPoint,
    pub frame: PageFrame,
    /// Whether the space above its first paragraph shows.
    pub keeps_space: bool,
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
    /// How far down the page its text goes.
    pub bottom: Pixels,
}

/// The text to place on pages.
pub(super) struct Flow<'a> {
    pub floating: &'a [super::FloatingPicture],
    pub blocks: &'a [BlockLayout],
    pub tables: &'a HashMap<TableId, Rc<TableLayout>>,
    pub sections: &'a [SectionLayout],
}

impl Flow<'_> {
    /// The cell a block is in, and its table.
    fn table_at(&self, block: usize) -> Option<(CellPlace, &TableLayout)> {
        let cell = self.blocks[block].cell?;
        Some((cell, self.tables.get(&cell.table)?))
    }

    /// Whether the document, a section or the paragraph itself has a page
    /// start at `from`, rather than only that the page before was full. Then
    /// the space above the paragraph shows, as in Word.
    pub fn keeps_space(&self, from: FlowPoint, sheet: Sheet) -> bool {
        let FlowPoint { block, line } = from;
        let starts_section = self.sections[sheet.section].blocks.start == block;
        let breaks = |block: &BlockLayout| block.paragraph.page_break_before;
        line == 0 && (starts_section || self.blocks.get(block).is_some_and(breaks))
    }

    /// Fills the page that starts at `from`, on the sheet that is for it.
    pub fn page(&self, from: FlowPoint, sheet: Sheet) -> Filled {
        self.page_until(from, sheet, None)
    }

    pub fn page_until(&self, from: FlowPoint, sheet: Sheet, bottom: Option<Pixels>) -> Filled {
        let geometry = self.sections[sheet.section].geometry;
        let mut body = self.sections[sheet.section].body(sheet.kind);
        if let Some(bottom) = bottom {
            body.size.height = body.size.height.min((bottom - body.top()).max(px(20.)));
        }
        let mut filling = Filling {
            flow: self,
            filled: Filled {
                page: Page {
                    floating: self.floating.to_vec(),
                    geometry,
                    regions: Vec::new(),
                    lines: Vec::new(),
                    cells: Vec::new(),
                    repeated: Vec::new(),
                },
                reach: from.block,
                next: Some(from),
                first_lines: Vec::new(),
                bottom: body.top(),
            },
            region: body,
            y: px(0.),
            top: px(0.),
            keeps_space: self.keeps_space(from, sheet),
            kept: false,
            section_end: 0,
        };
        let mut from = from;
        // One section after the other, each below the one before.
        filling.filled.next = 'page: {
            for (index, section) in self.sections.iter().enumerate().skip(sheet.section) {
                let begins = index > sheet.section;
                let same_paper = (section.geometry.width, section.geometry.height)
                    == (geometry.width, geometry.height);
                if begins && !(section.start == SectionStart::Continuous && same_paper) {
                    break 'page Some(from);
                }
                match filling.section(section, body, from) {
                    Ended::Page(next) => break 'page next,
                    Ended::Region(next) | Ended::Section(next) => from = next,
                }
            }
            None
        };
        filling.filled.bottom += filling.y;
        filling.filled
    }
}

/// What ended a part of a page.
enum Ended {
    /// It is full, and the text goes on in the next part.
    Region(FlowPoint),
    /// The section, with the next one starting at this place.
    Section(FlowPoint),
    /// The page, by a page break, or for want of more text.
    Page(Option<FlowPoint>),
}

/// A paragraph, or rows of a table that stay together.
struct Unit {
    /// The space above it, unless a full page put it at the top of the next.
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
    /// Where the first line at the top of the page goes: something is above
    /// `y` if that is further down.
    top: Pixels,
    /// Whether what comes next is at the top of the page and keeps the space
    /// above it.
    keeps_space: bool,
    /// Whether what is above in the region is kept on one page with what
    /// goes next, so that the page cannot break between them.
    kept: bool,
    /// The first block of the next section.
    section_end: usize,
}

/// Where to go on after some text: on in the same region, or, on a break, in
/// the next one, or whatever comes after what ended.
type Next = ControlFlow<Ended, FlowPoint>;

impl Filling<'_> {
    /// Fills the page from `y` down with the text of a section from `from`
    /// on, column by column.
    fn section(
        &mut self,
        section: &SectionLayout,
        body: Bounds<Pixels>,
        mut from: FlowPoint,
    ) -> Ended {
        let top = self.y;
        let mut bottom = top;
        self.section_end = section.blocks.end;
        for column in section.columns.iter() {
            self.region = Bounds::new(
                point(section.geometry.margin_left + column.start, body.top()),
                size(column.end - column.start, body.size.height),
            );
            self.y = top;
            self.top = px(0.);
            self.kept = false;
            let first_line = self.filled.page.lines.len();
            let ended = self.region(from);
            bottom = bottom.max(self.y);
            let end = match ended {
                Ended::Section(_) => bottom,
                _ => body.size.height,
            };
            self.filled.page.regions.push(Region {
                bounds: Bounds::new(
                    self.region.origin + point(px(0.), top),
                    size(self.region.size.width, end - top),
                ),
                lines: first_line..self.filled.page.lines.len(),
            });
            match ended {
                Ended::Region(next) => from = next,
                Ended::Section(_) => {
                    self.y = bottom;
                    return ended;
                }
                Ended::Page(_) => return ended,
            }
        }
        Ended::Page(Some(from))
    }

    /// Fills a region with the text from `from` on.
    fn region(&mut self, from: FlowPoint) -> Ended {
        let flow = self.flow;
        let mut at = from;
        loop {
            self.look_at(at.block);
            if at.block >= self.section_end {
                return match at.block < flow.blocks.len() {
                    true => Ended::Section(at),
                    false => Ended::Page(None),
                };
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
                Next::Break(ended) => return ended,
            }
        }
    }

    /// Where the next line goes on the page.
    fn here(&self) -> Point<Pixels> {
        self.region.origin + point(px(0.), self.y)
    }

    /// Notes that what is in `block` decides what is on the page.
    fn look_at(&mut self, block: usize) {
        self.filled.reach = self.filled.reach.max(block);
    }

    /// Whether something `height` tall no longer fits. Something always
    /// goes in a region, however tall.
    fn overflows(&self, height: Pixels) -> bool {
        self.y > self.top && self.y + height > self.region.size.height
    }

    /// Places a paragraph from one of its lines on.
    fn paragraph(&mut self, at: FlowPoint) -> Next {
        let block = &self.flow.blocks[at.block];
        let paragraph = &block.paragraph;
        let starts = at.line == 0;
        if starts && paragraph.page_break_before && !self.filled.page.lines.is_empty() {
            return Next::Break(Ended::Page(Some(at)));
        }
        if starts && self.y > px(0.) {
            if !self.kept && !self.has_room_to_keep(at.block) {
                return Next::Break(Ended::Region(at));
            }
            self.y += paragraph.space_before;
        } else if starts && std::mem::take(&mut self.keeps_space) {
            // As far down as leaves room for a line.
            let line = paragraph.lines.first().map_or(px(0.), |line| line.height);
            let room = (self.region.size.height - line).max(px(0.));
            self.y = paragraph.space_before.min(room);
            self.top = self.y;
        }
        let unbroken = paragraph.unbroken(at.line);
        let end = self.lines_here(paragraph, unbroken.clone());
        for (index, line) in paragraph.lines[..end].iter().enumerate().skip(at.line) {
            self.y = self.line_top(self.y, line);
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
            return Next::Break(Ended::Region(next));
        }
        if end < paragraph.lines.len() {
            if paragraph.lines[end - 1].ends_with == crate::breaking::LineEnd::ColumnBreak {
                return Next::Break(Ended::Region(next));
            }
            return Next::Break(Ended::Page(Some(next)));
        }
        self.y += paragraph.space_after;
        self.kept = paragraph.keep_with_next;
        Next::Continue(FlowPoint {
            block: at.block + 1,
            line: 0,
        })
    }

    fn line_top(&self, y: Pixels, line: &super::LineLayout) -> Pixels {
        if self.flow.floating.is_empty() {
            return y;
        }
        let at = self.region.origin + point(px(0.), y);
        let (top, _) = self.filled.page.line_room(at, line, None);
        if top == at.y {
            y
        } else {
            top - self.region.top()
        }
    }

    /// Up to which of a paragraph's lines go here: as many as fit, unless
    /// the paragraph has rules against breaking there. A page that has no
    /// place to break by the rules breaks where it is full.
    fn lines_here(&self, paragraph: &ParagraphLayout, lines: Range<usize>) -> usize {
        let mut y = self.y;
        let fit = (paragraph.lines[lines.clone()].iter())
            .take_while(|line| {
                y = self.line_top(y, line);
                let fits = y == self.top || y + line.height <= self.region.size.height;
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
        if end <= lines.start && self.y == self.top {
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
            // What another section starts with is not kept with this one.
            if unit.next >= self.section_end {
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
        if row == 0
            && let Some(margin) = table.margin
        {
            let page = &mut self.filled.page;
            let paper = page.geometry;
            let at = point(
                paper.margin_left + pt(margin.x),
                paper.margin_top + pt(margin.y),
            );
            let height = table.height_of(0..table.rows.len());
            // Out-of-range anchors (or a note that has grown too long)
            // flow as an ordinary table so its contents remain reachable.
            if at.x >= px(0.)
                && at.y >= px(0.)
                && at.y + height <= paper.height
                && table
                    .cells
                    .iter()
                    .all(|cell| at.x + cell.left + cell.width <= paper.margin_left)
            {
                let first_line = page.lines.len();
                table.place(
                    id,
                    0..table.rows.len(),
                    at,
                    blocks,
                    &mut page.lines,
                    &mut page.cells,
                );
                let mut block = first;
                for (index, line) in page.lines.iter().enumerate().skip(first_line) {
                    if line.line == 0 {
                        self.filled.first_lines.push((block, index));
                        block += 1;
                    }
                }
                self.look_at(first + table.blocks - 1);
                return Next::Continue(FlowPoint {
                    block: first + table.blocks,
                    line: 0,
                });
            }
        }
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
            if !self.flow.floating.is_empty() {
                let here = self.here();
                let top = self
                    .filled
                    .page
                    .table_top(here, self.region.size.width, height);
                if top > here.y {
                    self.y += top - here.y;
                    if self.overflows(height) {
                        ended = Some(FlowPoint {
                            block: start,
                            line: 0,
                        });
                        break;
                    }
                }
            }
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
            Some(next) => Next::Break(Ended::Region(next)),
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
            cell_gap: px(0.),
            indents: px(0.)..px(400.),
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
            is_changed: false,
        };
        BlockLayout {
            id: BlockId(id),
            paragraph: Rc::new(ParagraphLayout {
                lines: (0..lines).map(line).collect(),
                ..ParagraphLayout::default()
            }),
            item: None,
            cell: None,
            room: size(px(400.), px(400.)),
            fields: Vec::new(),
            first_line: LineRef { page: 0, line: 0 },
            state: State::Clean,
        }
    }

    /// A section of all the blocks whose pages hold `height` lines in each
    /// of its columns.
    fn section(blocks: Range<usize>, columns: &[f32], height: f32) -> SectionLayout {
        let mut page = PageSetup::a4();
        page.margins.top = 50.0 / crate::layout::PX_PER_PT;
        page.margins.left = 40.0 / crate::layout::PX_PER_PT;
        let mut section = SectionLayout::new(blocks, PageGeometry::new(&page));
        section.columns = columns.iter().map(|x| px(*x)..px(*x + 100.)).collect();
        for body in &mut section.bodies {
            body.size.height = px(LINE * height);
        }
        section
    }

    /// The first page from `from` on.
    fn fill(blocks: &[BlockLayout], sections: &[SectionLayout], from: FlowPoint) -> Filled {
        let flow = Flow {
            floating: &[],
            blocks,
            tables: &HashMap::new(),
            sections,
        };
        flow.page(from, Sheet::at(sections, false, from, None))
    }

    /// Fills a page of two columns that hold three lines each.
    fn two_columns(blocks: &[BlockLayout], from: FlowPoint) -> Filled {
        fill(blocks, &[section(0..blocks.len(), &[0., 120.], 3.)], from)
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
        pages_of(blocks, &[section(0..blocks.len(), &[0.], height)])
    }

    fn pages_of(
        blocks: &[BlockLayout],
        sections: &[SectionLayout],
    ) -> Vec<Vec<(u64, Range<usize>)>> {
        let mut pages = Vec::new();
        let mut next = Some(start());
        while let Some(from) = next {
            assert!(pages.len() < 20, "pages that get nowhere: {pages:?}");
            let filled = fill(blocks, sections, from);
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

    #[test]
    fn space_above_shows_where_a_page_is_meant_to_start() {
        let spaced = |id, lines: usize| ruled(id, lines, |p| p.space_before = px(LINE * 2.0));
        let tops = |blocks: &[BlockLayout], sections: &[SectionLayout]| -> Vec<f32> {
            let mut from = Some(start());
            let mut before = None;
            let tables = HashMap::new();
            let flow = Flow {
                floating: &[],
                blocks,
                tables: &tables,
                sections,
            };
            let mut tops = Vec::new();
            while let Some(at) = from {
                let sheet = Sheet::at(sections, false, at, before);
                let filled = flow.page(at, sheet);
                let top = filled.page.lines[0].at.y - filled.page.regions[0].bounds.top();
                tops.push(f32::from(top) / LINE);
                (from, before) = (filled.next, Some(sheet));
            }
            tops
        };
        // At the start of the text, but not where a page is full.
        let blocks = [spaced(1, 3), spaced(2, 1), spaced(3, 2)];
        assert_eq!(tops(&blocks, &[section(0..3, &[0.], 5.)]), [2., 0.]);
        // At the start of a section and of what starts a page itself.
        let sections = [section(0..1, &[0.], 5.), section(1..3, &[0.], 5.)];
        assert_eq!(tops(&blocks, &sections), [2., 2., 0.]);
        let breaks = ruled(2, 1, |p| {
            p.space_before = px(LINE * 2.0);
            p.page_break_before = true;
        });
        let blocks = [spaced(1, 1), breaks];
        assert_eq!(tops(&blocks, &[section(0..2, &[0.], 5.)]), [2., 2.]);
        // More than the page has room for leaves room for a line.
        let far = ruled(1, 2, |p| p.space_before = px(LINE * 9.0));
        assert_eq!(tops(&[far], &[section(0..1, &[0.], 5.)]), [4., 0.]);
    }

    #[test]
    fn sections_start_a_page_or_go_on_below() {
        let blocks = [
            paragraph(1, 2, None),
            paragraph(2, 2, None),
            paragraph(3, 4, None),
        ];
        let mut sections = [section(0..1, &[0.], 5.), section(1..3, &[10.], 5.)];
        assert_eq!(
            pages_of(&blocks, &sections),
            [vec![(1, 0..2)], vec![(2, 0..2), (3, 0..3)], vec![(3, 3..4)]]
        );
        sections[1].start = SectionStart::Continuous;
        assert_eq!(
            pages_of(&blocks, &sections),
            [vec![(1, 0..2), (2, 0..2), (3, 0..1)], vec![(3, 1..4)]]
        );
        let filled = fill(&blocks, &sections, start());
        // Below the first, in its own margins.
        assert_eq!(
            filled.page.lines[2].at,
            point(px(50.), px(50. + LINE * 2.0))
        );
        let regions: Vec<_> = (filled.page.regions.iter())
            .map(|region| {
                (
                    region.bounds.top(),
                    region.bounds.bottom(),
                    region.lines.clone(),
                )
            })
            .collect();
        let line = |lines: f32| px(50. + LINE * lines);
        assert_eq!(
            regions,
            [(line(0.), line(2.), 0..2), (line(2.), line(5.), 2..5)]
        );
        // On other paper it cannot go on.
        sections[1].geometry.width = px(1000.);
        assert_eq!(pages_of(&blocks, &sections).len(), 3);
        // Nothing is kept with the text of another section.
        let blocks = [kept(1, 2), paragraph(2, 9, None)];
        let mut sections = [section(0..1, &[0.], 2.), section(1..2, &[0.], 2.)];
        sections[1].start = SectionStart::Continuous;
        assert_eq!(pages_of(&blocks, &sections)[0], [(1, 0..2)]);
    }
}
