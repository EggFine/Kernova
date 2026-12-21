//! Laying out paragraphs into lines, and lines onto pages.
//!
//! Each paragraph is shaped once per stretch of text with one font size,
//! broken into lines by [`crate::breaking`], and the shaped text is split at
//! the line ends without being shaped again. Paragraph layouts are cached by
//! content, so an edit lays out only the paragraph it touched; pagination
//! then runs over the cached line heights.
//!
//! A table cell's paragraphs are laid out in the cell's width, with their
//! lines moved to the cell's place across the page. Pagination stacks a
//! table's rows, each as tall as its tallest cell, and moves a row that does
//! not fit to the next page whole.

use crate::breaking::{self, BreakWidths, Item, LineEnd, can_break_between, is_east_asian};
use crate::fonts::FontBook;
use gpui_kit::{
    Bounds, Font, FontFeatures, FontStyle, FontWeight, Hsla, Pixels, Point, ShapedLine,
    SharedString, StrikethroughStyle, TextRun, UnderlineStyle, WindowTextSystem, point, px, size,
};
use kernova_document::{
    Alignment, BlockId, Color, Document, ImageId, LineSpacing, PageSetup, Paragraph, Position,
    RunProps, StyleId, Styles, TableDef, TableId, VerticalAlign,
};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// Screen pixels per point at 100% zoom: 96 dpi, as Word on Windows shows.
pub const PX_PER_PT: f32 = 96.0 / 72.0;
/// Indent of each list level, matching the DOCX export.
const LIST_INDENT_PT: f32 = 21.0;
/// Distance between default tab stops: two Chinese characters at 10.5 pt.
const TAB_INTERVAL_PT: f32 = 21.0;
/// Font size of text whose styles set none, in points.
pub const DEFAULT_FONT_SIZE_PT: f32 = 10.5;
/// Width drawn for a selected paragraph end, in points.
const PARAGRAPH_MARK_PT: f32 = 4.0;
/// Space between a table cell's left and right edges and its text: Word's
/// default of 0.19 cm.
const CELL_PADDING_PT: f32 = 5.4;
/// Space between a table cell's top and bottom edges and its text.
const CELL_PADDING_VERTICAL_PT: f32 = 1.0;
/// Font size of headers and footers: 小五, as Chinese Word's Header style.
pub const PAGE_TEXT_PT: f32 = 9.0;

/// Converts document points to screen pixels at a zoom factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale(pub f32);

impl Scale {
    pub fn pt(self, points: f32) -> Pixels {
        px(points * PX_PER_PT * self.0)
    }
}

/// A shaped piece of a line, painted as a unit.
#[derive(Clone, Debug)]
pub struct Fragment {
    /// Start, relative to the line's left edge.
    pub x: Pixels,
    pub shaped: ShapedLine,
    /// Raises the fragment above the baseline (superscript) or below it.
    pub baseline_shift: Pixels,
    /// The fragment's text runs: their colors, highlights and lines, for
    /// drawing it other than on screen, as in a PDF.
    pub runs: Vec<TextRun>,
}

impl Fragment {
    pub fn ascent(&self) -> Pixels {
        self.shaped.ascent
    }

    pub fn descent(&self) -> Pixels {
        self.shaped.descent
    }
}

/// An inline image laid out on a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedImage {
    pub image: ImageId,
    /// Distance from the line's start to the image's left edge.
    pub x: Pixels,
    pub width: Pixels,
    pub height: Pixels,
}

/// One visual line of a paragraph.
#[derive(Clone, Debug)]
pub struct LineLayout {
    /// Bytes of the paragraph on this line, including a break character
    /// that ends it.
    pub range: Range<usize>,
    /// Distance from the content area's left edge to the line's start.
    pub left: Pixels,
    /// Each character boundary on the line and its x position from `left`,
    /// ending with `range.end`.
    pub positions: Vec<(usize, Pixels)>,
    pub fragments: Vec<Fragment>,
    /// The inline images on the line, standing on its baseline.
    pub images: Vec<PlacedImage>,
    pub ascent: Pixels,
    pub descent: Pixels,
    /// Height including line spacing.
    pub height: Pixels,
    /// Distance from the line's top to its baseline.
    pub baseline: Pixels,
    pub ends_with: LineEnd,
}

impl LineLayout {
    /// The x position of a character boundary, from `left`.
    pub fn x_of(&self, offset: usize) -> Pixels {
        match self
            .positions
            .binary_search_by_key(&offset, |&(offset, _)| offset)
        {
            Ok(index) => self.positions[index].1,
            Err(0) => self.positions.first().map_or(px(0.), |p| p.1),
            Err(index) => self.positions[index - 1].1,
        }
    }

    /// The x position after the line's last character.
    pub fn end_x(&self) -> Pixels {
        self.positions.last().map_or(px(0.), |p| p.1)
    }
}

/// A paragraph laid out into lines.
#[derive(Clone, Debug)]
pub struct ParagraphLayout {
    pub lines: Vec<LineLayout>,
    pub space_before: Pixels,
    pub space_after: Pixels,
    pub page_break_before: bool,
    pub keep_with_next: bool,
    /// The list marker, placed on the first line's baseline. Its `x` is from
    /// the content area's left edge.
    pub marker: Option<Fragment>,
    /// Drawn as a horizontal rule across the content width.
    pub rule: bool,
    /// Length of the paragraph's text in bytes.
    pub len: usize,
}

impl ParagraphLayout {
    fn lines_height(&self) -> Pixels {
        self.lines.iter().map(|line| line.height).sum()
    }
}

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
    fn new(page: &PageSetup, scale: Scale) -> Self {
        PageGeometry {
            width: scale.pt(page.width),
            height: scale.pt(page.height),
            margin_top: scale.pt(page.margins.top),
            margin_left: scale.pt(page.margins.left),
            content_width: scale.pt(page.content_width()).max(px(1.)),
            content_height: scale.pt(page.content_height()).max(px(1.)),
            header: scale.pt(page.margins.header),
            footer: scale.pt(page.margins.footer),
        }
    }
}

/// A line's place on a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedLine {
    /// Index of the paragraph in [`DocumentLayout::paragraphs`].
    pub paragraph: usize,
    /// Index of the line within the paragraph.
    pub line: usize,
    pub page: usize,
    /// Top of the line, from the top of the page's content area.
    pub y: Pixels,
}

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

/// A page's header or footer, shaped.
#[derive(Clone, Debug)]
pub struct PageTextLine {
    /// Where the text starts, from the page's left edge.
    pub x: Pixels,
    /// Its baseline, from the page's top edge.
    pub baseline: Pixels,
    pub shaped: ShapedLine,
    pub runs: Vec<TextRun>,
    /// Whether it is the footer rather than the header.
    pub footer: bool,
}

/// The header and footer of page `page` (from 0) of `pages`, shaped, in
/// the text of the Normal style at the size of Chinese Word's Header style.
pub fn page_texts(
    doc: &Document,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
    scale: Scale,
    page: usize,
    pages: usize,
) -> Vec<PageTextLine> {
    let geometry = PageGeometry::new(doc.page(), scale);
    let context = Context {
        doc,
        fonts,
        text_system,
        scale,
        content_width: geometry.content_width,
        content_height: geometry.content_height,
    };
    let props = RunProps {
        font_size: Some(PAGE_TEXT_PT),
        ..RunProps::default()
    };
    let style = context.text_style(&Paragraph::new(), &props);
    let (header, footer) = doc.header_footer().on_page(page);
    let mut lines = Vec::new();
    for (text, at_top) in [(header, true), (footer, false)] {
        let Some(text) = text else { continue };
        let shown = text.render(page + 1, pages);
        if shown.trim().is_empty() {
            continue;
        }
        let (shaped, runs) = context.shape_plain(&shown, &style);
        let width = shaped.width();
        let x = geometry.margin_left
            + match text.alignment {
                Alignment::Center => (geometry.content_width - width) / 2.,
                Alignment::Right => geometry.content_width - width,
                _ => px(0.),
            };
        let baseline = if at_top {
            geometry.header + shaped.ascent
        } else {
            geometry.height - geometry.footer - shaped.descent
        };
        lines.push(PageTextLine {
            x,
            baseline,
            shaped,
            runs,
            footer: !at_top,
        });
    }
    lines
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

/// The whole document laid out on pages.
#[derive(Clone, Debug)]
pub struct DocumentLayout {
    pub geometry: PageGeometry,
    pub page_count: usize,
    /// Paragraph layouts in document order.
    pub paragraphs: Vec<(BlockId, Rc<ParagraphLayout>)>,
    /// Every line in reading order.
    pub placed: Vec<PlacedLine>,
    block_index: HashMap<BlockId, usize>,
    /// For each paragraph, the index of its first line in `placed`.
    first_placed: Vec<usize>,
    /// For each page, the index of its first line in `placed`.
    page_starts: Vec<usize>,
    paragraph_mark: Pixels,
    /// Every table cell, in reading order.
    pub cells: Vec<CellBox>,
    /// Heading rows repeated on the pages their tables run onto.
    pub repeats: Vec<RepeatedCells>,
    /// For each paragraph, the index in `cells` of the cell it is in.
    paragraph_cell: Vec<Option<usize>>,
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

/// Paragraph layouts kept between frames.
#[derive(Default)]
pub struct LayoutCache {
    styles: Option<Styles>,
    page: Option<PageSetup>,
    scale: Option<Scale>,
    entries: HashMap<BlockId, CacheEntry>,
}

struct CacheEntry {
    paragraph: Paragraph,
    marker: Option<String>,
    /// The left edge and width of the cell the paragraph was laid out in.
    frame: Option<(Pixels, Pixels)>,
    layout: Rc<ParagraphLayout>,
}

impl LayoutCache {
    /// Forgets every layout, as when fonts change.
    pub fn clear(&mut self) {
        *self = LayoutCache::default();
    }
}

/// The ascent and descent of text with `props` in `paragraph`, as a line of
/// it would measure: for the caret before such text is typed.
pub fn text_metrics(
    doc: &Document,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
    scale: Scale,
    paragraph: &Paragraph,
    props: &RunProps,
) -> (Pixels, Pixels) {
    let context = Context {
        doc,
        fonts,
        text_system,
        scale,
        content_width: px(0.),
        content_height: px(0.),
    };
    context.font_metrics(&context.text_style(paragraph, props))
}

/// Lays out the whole document, reusing cached paragraphs that have not
/// changed.
pub fn layout_document(
    doc: &Document,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
    scale: Scale,
    cache: &mut LayoutCache,
) -> DocumentLayout {
    if cache.styles.as_ref() != Some(doc.styles())
        || cache.page.as_ref() != Some(doc.page())
        || cache.scale != Some(scale)
    {
        cache.entries.clear();
        cache.styles = Some(doc.styles().clone());
        cache.page = Some(*doc.page());
        cache.scale = Some(scale);
    }
    let geometry = PageGeometry::new(doc.page(), scale);
    let markers = crate::numbering::list_markers(doc);
    let context = Context {
        doc,
        fonts,
        text_system,
        scale,
        content_width: geometry.content_width,
        content_height: geometry.content_height,
    };
    let padding = scale.pt(CELL_PADDING_PT);

    let mut paragraphs = Vec::with_capacity(doc.blocks().len());
    let mut slots = Vec::with_capacity(doc.blocks().len());
    let mut columns: HashMap<TableId, Vec<(Pixels, Pixels)>> = HashMap::new();
    for (id, paragraph) in doc.paragraphs() {
        let marker = markers.get(&id).cloned();
        let slot = paragraph.cell.and_then(|cell| {
            let table = doc.table(cell.table)?;
            let (row, column) = table.cell_index(cell)?;
            let edges = columns
                .entry(cell.table)
                .or_insert_with(|| column_edges(table, scale, geometry.content_width));
            let (rows, spanned) = table.area_at(row, column);
            let spanned = spanned.start..spanned.end.min(edges.len());
            let (x, _) = edges[column];
            let width = edges[spanned.clone()]
                .iter()
                .fold(px(0.), |sum, (_, width)| sum + *width);
            Some(Slot {
                table: cell.table,
                row,
                column,
                row_span: rows.len(),
                column_span: spanned.len(),
                x,
                width,
                last_column: spanned.end == edges.len(),
                borders: table.borders,
            })
        });
        // A cell's text keeps clear of its edges.
        let frame = slot.map(|slot| (slot.x + padding, (slot.width - padding * 2.).max(px(1.))));
        let layout = match cache.entries.get(&id) {
            Some(entry)
                if entry.paragraph == *paragraph
                    && entry.marker == marker
                    && entry.frame == frame =>
            {
                entry.layout.clone()
            }
            _ => {
                let layout = match frame {
                    Some((x, width)) => {
                        let cell = Context {
                            content_width: width,
                            ..context
                        };
                        shifted(cell.layout_paragraph(paragraph, marker.as_deref()), x)
                    }
                    None => context.layout_paragraph(paragraph, marker.as_deref()),
                };
                let layout = Rc::new(layout);
                cache.entries.insert(
                    id,
                    CacheEntry {
                        paragraph: paragraph.clone(),
                        marker,
                        frame,
                        layout: layout.clone(),
                    },
                );
                layout
            }
        };
        paragraphs.push((id, layout));
        slots.push(slot);
    }
    if cache.entries.len() > paragraphs.len() {
        let present: std::collections::HashSet<BlockId> =
            paragraphs.iter().map(|(id, _)| *id).collect();
        cache.entries.retain(|id, _| present.contains(id));
    }

    paginate(
        paragraphs,
        &slots,
        doc,
        geometry,
        scale.pt(PARAGRAPH_MARK_PT),
        scale.pt(CELL_PADDING_VERTICAL_PT),
    )
}

/// Where a paragraph in a table cell goes across the page.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slot {
    table: TableId,
    row: usize,
    column: usize,
    row_span: usize,
    column_span: usize,
    /// The cell's left edge and width, from the content area's left edge.
    x: Pixels,
    width: Pixels,
    last_column: bool,
    borders: bool,
}

/// The left edge and width of each column of a table, from the content
/// area's left edge. A table wider than the page's text shrinks to fit it.
fn column_edges(table: &TableDef, scale: Scale, content_width: Pixels) -> Vec<(Pixels, Pixels)> {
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
fn shifted(mut layout: ParagraphLayout, x: Pixels) -> ParagraphLayout {
    for line in &mut layout.lines {
        line.left += x;
    }
    if let Some(marker) = &mut layout.marker {
        marker.x += x;
    }
    layout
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

/// Places lines on pages as it goes down the document.
struct Paginator<'a> {
    paragraphs: &'a [(BlockId, Rc<ParagraphLayout>)],
    page_height: Pixels,
    placed: Vec<PlacedLine>,
    first_placed: Vec<usize>,
    cells: Vec<CellBox>,
    repeats: Vec<RepeatedCells>,
    paragraph_cell: Vec<Option<usize>>,
    page: usize,
    y: Pixels,
}

impl Paginator<'_> {
    fn new_page(&mut self) {
        self.page += 1;
        self.y = px(0.);
    }

    fn paragraph(&mut self, index: usize) {
        let paragraph = &self.paragraphs[index].1;
        let page_height = self.page_height;
        if paragraph.page_break_before && self.y > px(0.) {
            self.new_page();
        }
        if self.y > px(0.) {
            self.y += paragraph.space_before;
        }
        if paragraph.keep_with_next
            && self.y > px(0.)
            && let Some((_, next)) = self.paragraphs.get(index + 1)
        {
            let needed = paragraph.lines_height()
                + paragraph.space_after
                + next.space_before
                + next.lines[0].height;
            if self.y + needed > page_height && needed <= page_height {
                self.new_page();
            }
        }
        self.first_placed.push(self.placed.len());
        for (line_index, line) in paragraph.lines.iter().enumerate() {
            if self.y + line.height > page_height && self.y > px(0.) {
                self.new_page();
            }
            self.placed.push(PlacedLine {
                paragraph: index,
                line: line_index,
                page: self.page,
                y: self.y,
            });
            self.y += line.height;
            if line.ends_with == LineEnd::PageBreak {
                self.new_page();
            }
        }
        self.y += paragraph.space_after;
    }

    /// Places the rows of the table `grid` whose paragraphs are `range`,
    /// with `slots` saying where each goes.
    ///
    /// Each row is as tall as its tallest cell; a merged cell taller than
    /// the rows it covers makes the last of them taller. Rows that a merged
    /// cell joins stay together: those that do not fit on the page start
    /// the next one, after the table's heading rows again, and those taller
    /// than a page run off its bottom.
    fn table(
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

fn paginate(
    paragraphs: Vec<(BlockId, Rc<ParagraphLayout>)>,
    slots: &[Option<Slot>],
    doc: &Document,
    geometry: PageGeometry,
    paragraph_mark: Pixels,
    cell_padding: Pixels,
) -> DocumentLayout {
    let mut paginator = Paginator {
        paragraphs: &paragraphs,
        page_height: geometry.content_height,
        placed: Vec::new(),
        first_placed: Vec::with_capacity(paragraphs.len()),
        cells: Vec::new(),
        repeats: Vec::new(),
        paragraph_cell: vec![None; paragraphs.len()],
        page: 0,
        y: px(0.),
    };
    let mut index = 0;
    while index < paragraphs.len() {
        match slots[index] {
            Some(slot) => {
                let end = (index..paragraphs.len())
                    .find(|&i| slots[i].is_none_or(|other| other.table != slot.table))
                    .unwrap_or(paragraphs.len());
                match doc.table(slot.table) {
                    Some(grid) => paginator.table(index..end, slots, cell_padding, grid),
                    None => (index..end).for_each(|i| paginator.paragraph(i)),
                }
                index = end;
            }
            None => {
                paginator.paragraph(index);
                index += 1;
            }
        }
    }
    let Paginator {
        placed,
        first_placed,
        cells,
        repeats,
        paragraph_cell,
        page,
        ..
    } = paginator;

    let page_count = page + 1;
    let mut page_starts = Vec::with_capacity(page_count);
    let mut next = 0;
    for page in 0..page_count {
        while next < placed.len() && placed[next].page < page {
            next += 1;
        }
        page_starts.push(next);
    }
    let block_index = paragraphs
        .iter()
        .enumerate()
        .map(|(index, (id, _))| (*id, index))
        .collect();

    DocumentLayout {
        geometry,
        page_count,
        paragraphs,
        placed,
        block_index,
        first_placed,
        page_starts,
        paragraph_mark,
        cells,
        repeats,
        paragraph_cell,
    }
}

/// Resolved character formatting, ready for shaping.
#[derive(Clone, Debug, PartialEq)]
struct TextStyle {
    size: Pixels,
    latin: Font,
    east_asian: Font,
    color: Hsla,
    background: Option<Hsla>,
    underline: bool,
    strikethrough: bool,
    baseline_shift: Pixels,
}

impl TextStyle {
    fn run(&self, font: &Font, len: usize) -> TextRun {
        TextRun {
            len,
            font: font.clone(),
            color: self.color,
            background_color: self.background,
            underline: self.underline.then_some(UnderlineStyle {
                thickness: px(1.),
                color: Some(self.color),
                wavy: false,
            }),
            strikethrough: self.strikethrough.then_some(StrikethroughStyle {
                thickness: px(1.),
                color: Some(self.color),
            }),
        }
    }

    fn same_look(&self, other: &TextStyle) -> bool {
        self.color == other.color
            && self.background == other.background
            && self.underline == other.underline
            && self.strikethrough == other.strikethrough
    }
}

/// A stretch of a paragraph shaped in one call: same font size, no control
/// characters.
struct Segment {
    range: Range<usize>,
    size: Pixels,
    baseline_shift: Pixels,
    runs: Vec<TextRun>,
    /// The style of the last run, to decide whether the next character joins
    /// it.
    last_style: TextStyle,
    last_font: Font,
}

#[derive(Clone, Copy)]
struct Context<'a> {
    doc: &'a Document,
    fonts: &'a FontBook,
    text_system: &'a WindowTextSystem,
    scale: Scale,
    content_width: Pixels,
    content_height: Pixels,
}

impl Context<'_> {
    fn text_style(&self, paragraph: &Paragraph, run: &RunProps) -> TextStyle {
        let props = self.doc.effective_run_props(paragraph, run);
        let full_size = self
            .scale
            .pt(props.font_size.unwrap_or(DEFAULT_FONT_SIZE_PT));
        let (size, baseline_shift) = match props.vertical_align {
            Some(VerticalAlign::Superscript) => (full_size * 0.65, full_size * 0.35),
            Some(VerticalAlign::Subscript) => (full_size * 0.65, full_size * -0.15),
            _ => (full_size, px(0.)),
        };
        let weight = if props.bold == Some(true) {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        };
        let style = if props.italic == Some(true) {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        let font = |family: SharedString| Font {
            family,
            features: FontFeatures::default(),
            fallbacks: None,
            weight,
            style,
        };
        TextStyle {
            size,
            latin: font(self.fonts.latin(props.font_family.as_deref())),
            east_asian: font(
                self.fonts
                    .east_asian(props.font_family_east_asia.as_deref()),
            ),
            color: props.color.map_or(gpui_kit::black(), to_hsla),
            background: props.highlight.map(to_hsla),
            underline: props.underline == Some(true),
            strikethrough: props.strikethrough == Some(true),
            baseline_shift,
        }
    }

    fn layout_paragraph(&self, paragraph: &Paragraph, marker: Option<&str>) -> ParagraphLayout {
        let props = self.doc.effective_paragraph_props(paragraph);
        let scale = self.scale;
        let mut left = scale.pt(props.indent_left.unwrap_or(0.0));
        let right = scale.pt(props.indent_right.unwrap_or(0.0));
        let mut first_line = scale.pt(props.first_line_indent.unwrap_or(0.0));
        let (segments, styles) = self.segments(paragraph);

        // A list item's marker sits in the hanging indent before `left`, and
        // its text starts at `left` on every line, as Word lays it out. A
        // marker wider than the indent pushes the first line's text right.
        let mut marker_fragment = None;
        if let Some(list) = paragraph.list {
            left += scale.pt(LIST_INDENT_PT * (f32::from(list.level) + 1.0));
            let hanging = match paragraph.props.first_line_indent {
                Some(indent) if indent < 0.0 => scale.pt(-indent),
                _ => scale.pt(LIST_INDENT_PT),
            };
            first_line = px(0.);
            if let Some(marker) = marker {
                let (shaped, runs) =
                    self.shape_marker(marker, &styles[style_index_at(&styles, 0)].1);
                let gap = shaped.font_size * 0.4;
                let needed = shaped.width() + gap;
                if needed > hanging {
                    first_line = needed - hanging;
                }
                marker_fragment = Some(Fragment {
                    x: left - hanging,
                    shaped,
                    baseline_shift: px(0.),
                    runs,
                });
            }
        }
        let available = (self.content_width - left - right).max(px(1.));
        let alignment = props.alignment.unwrap_or_default();

        let text = paragraph.text();
        // Images too large for the page shrink to fit, keeping their shape.
        let images: Vec<(usize, PlacedImage)> = paragraph
            .images()
            .map(|(offset, image)| {
                let (mut width, mut height) = (scale.pt(image.width), scale.pt(image.height));
                let fit = (available / width.max(px(0.01)))
                    .min(self.content_height.max(px(1.)) / height.max(px(0.01)))
                    .min(1.0);
                width *= fit;
                height *= fit;
                (
                    offset,
                    PlacedImage {
                        image: image.image,
                        x: px(0.),
                        width,
                        height,
                    },
                )
            })
            .collect();
        let image_at = |offset: usize| {
            images
                .binary_search_by_key(&offset, |(at, _)| *at)
                .ok()
                .map(|ix| images[ix].1)
        };
        let shaped: Vec<ShapedLine> = segments
            .iter()
            .map(|segment| {
                self.text_system.shape_line(
                    SharedString::from(text[segment.range.clone()].to_owned()),
                    segment.size,
                    &segment.runs,
                    None,
                )
            })
            .collect();

        // One item per character, and each character's byte offset.
        let mut items = Vec::with_capacity(text.len());
        let mut offsets = Vec::with_capacity(text.len() + 1);
        let mut segment_index = 0;
        let mut segment_xs: Vec<f32> = Vec::new();
        let mut segment_char = 0;
        for (offset, ch) in text.char_indices() {
            offsets.push(offset);
            while segment_index < segments.len() && segments[segment_index].range.end <= offset {
                segment_index += 1;
                segment_xs.clear();
            }
            let in_segment = segments
                .get(segment_index)
                .is_some_and(|segment| segment.range.contains(&offset));
            let advance = if in_segment {
                let segment = &segments[segment_index];
                if segment_xs.is_empty() {
                    segment_xs = char_xs(&shaped[segment_index], &text[segment.range.clone()]);
                    segment_char = 0;
                }
                let advance = segment_xs[segment_char + 1] - segment_xs[segment_char];
                segment_char += 1;
                advance
            } else {
                image_at(offset).map_or(0.0, |image| f32::from(image.width))
            };
            items.push(Item { ch, advance });
        }
        offsets.push(text.len());

        let widths = BreakWidths {
            first: f32::from(available - first_line),
            rest: f32::from(available),
            first_offset: f32::from(first_line),
            tab_interval: f32::from(scale.pt(TAB_INTERVAL_PT)),
        };
        let broken = breaking::break_lines(&items, widths);
        let line_count = broken.len();

        let mut cursors: Vec<_> = shaped.iter().map(ShapedLine::cursor).collect();
        let mut cursor_at = vec![0usize; shaped.len()];
        let line_spacing = props.line_spacing.unwrap_or(LineSpacing::Multiple(1.0));
        let mut lines = Vec::with_capacity(line_count);

        for (line_index, line) in broken.iter().enumerate() {
            let is_first = line_index == 0;
            let is_last = line_index + 1 == line_count;
            let byte_range = offsets[line.start]..offsets[line.end];
            let line_available = if is_first {
                available - first_line
            } else {
                available
            };
            let width = px(line.width);
            let slack = (line_available - width).max(px(0.));
            let justify =
                alignment == Alignment::Justify && line.ends_with == LineEnd::Wrap && !is_last;
            let shift = match alignment {
                Alignment::Center => slack / 2.,
                Alignment::Right => slack,
                _ => px(0.),
            };
            let line_left = left + if is_first { first_line } else { px(0.) } + shift;

            // Justification spreads the slack over the places a line could
            // break, which in Chinese text is between every two characters.
            let mut gaps = Vec::new();
            if justify {
                let content_end = (line.start..line.end)
                    .rev()
                    .find(|&k| {
                        let ch = items[k].ch;
                        breaking::classify(ch) != breaking::CharClass::Space && !ch.is_control()
                    })
                    .map_or(line.start, |k| k + 1);
                for k in line.start + 1..content_end {
                    if can_break_between(items[k - 1].ch, items[k].ch) {
                        gaps.push(k);
                    }
                }
            }
            let per_gap = if gaps.is_empty() {
                0.0
            } else {
                f32::from(slack) / gaps.len() as f32
            };
            let mut gap_count = 0;
            let mut positions = Vec::with_capacity(line.end - line.start + 1);
            for k in line.start..=line.end {
                while gap_count < gaps.len() && gaps[gap_count] <= k {
                    gap_count += 1;
                }
                let x = line.xs[k - line.start] + per_gap * gap_count as f32;
                positions.push((offsets[k], px(x)));
            }
            let x_at = |offset: usize| {
                positions
                    .binary_search_by_key(&offset, |&(o, _)| o)
                    .map_or_else(
                        |i| positions[i.min(positions.len() - 1)].1,
                        |i| positions[i].1,
                    )
            };

            let gap_offsets: Vec<usize> = gaps.iter().map(|&k| offsets[k]).collect();
            let mut fragments = Vec::new();
            for (index, segment) in segments.iter().enumerate() {
                let from = segment.range.start.max(byte_range.start);
                let to = segment.range.end.min(byte_range.end);
                if from >= to {
                    continue;
                }
                let mut cuts: Vec<usize> = vec![from];
                cuts.extend(gap_offsets.iter().copied().filter(|&g| g > from && g < to));
                cuts.push(to);
                if cursor_at[index] < from - segment.range.start {
                    cursors[index].take_until(from - segment.range.start);
                    cursor_at[index] = from - segment.range.start;
                }
                for pair in cuts.windows(2) {
                    let piece = cursors[index].take_until(pair[1] - segment.range.start);
                    cursor_at[index] = pair[1] - segment.range.start;
                    let start = segment.range.start;
                    fragments.push(Fragment {
                        x: x_at(pair[0]),
                        shaped: piece,
                        baseline_shift: segment.baseline_shift,
                        runs: slice_runs(&segment.runs, pair[0] - start..pair[1] - start),
                    });
                }
            }

            let line_images: Vec<PlacedImage> = images
                .iter()
                .filter(|(offset, _)| byte_range.contains(offset))
                .map(|(offset, image)| PlacedImage {
                    x: x_at(*offset),
                    ..*image
                })
                .collect();
            let (ascent, descent) = if fragments.is_empty() {
                let style = &styles[style_index_at(&styles, byte_range.start)].1;
                self.font_metrics(style)
            } else {
                fragments
                    .iter()
                    .fold((px(0.), px(0.)), |(ascent, descent), f| {
                        (
                            ascent.max(f.ascent() + f.baseline_shift.max(px(0.))),
                            descent.max(f.descent() - f.baseline_shift.min(px(0.))),
                        )
                    })
            };
            let ascent = line_images
                .iter()
                .fold(ascent, |ascent, image| ascent.max(image.height));
            let natural = ascent + descent;
            let height = match line_spacing {
                LineSpacing::Multiple(multiple) => natural * multiple.max(0.1),
                LineSpacing::Exact(points) => scale.pt(points),
                LineSpacing::AtLeast(points) => natural.max(scale.pt(points)),
            };
            lines.push(LineLayout {
                range: byte_range,
                left: line_left,
                positions,
                fragments,
                images: line_images,
                ascent,
                descent,
                height,
                baseline: (height - natural) / 2. + ascent,
                ends_with: line.ends_with,
            });
        }

        ParagraphLayout {
            lines,
            space_before: scale.pt(props.space_before.unwrap_or(0.0)),
            space_after: scale.pt(props.space_after.unwrap_or(0.0)),
            page_break_before: props.page_break_before == Some(true),
            keep_with_next: props.keep_with_next == Some(true),
            marker: marker_fragment,
            rule: paragraph.style == StyleId::HORIZONTAL_RULE,
            len: text.len(),
        }
    }

    /// Splits a paragraph into shaping segments, and returns the style of
    /// each run with the offset it starts at.
    fn segments(&self, paragraph: &Paragraph) -> (Vec<Segment>, Vec<(usize, TextStyle)>) {
        let mut segments: Vec<Segment> = Vec::new();
        let mut styles = Vec::new();
        let mut offset = 0;
        for run in &paragraph.runs {
            let style = self.text_style(paragraph, &run.props);
            styles.push((offset, style.clone()));
            // Images are drawn, not shaped.
            if run.props.image.is_some() {
                offset += run.text.len();
                continue;
            }
            for (index, ch) in run.text.char_indices() {
                let at = offset + index;
                let len = ch.len_utf8();
                if ch.is_control() {
                    continue;
                }
                let font = if is_east_asian(ch) {
                    &style.east_asian
                } else {
                    &style.latin
                };
                let joins = segments.last().is_some_and(|segment| {
                    segment.range.end == at
                        && segment.size == style.size
                        && segment.baseline_shift == style.baseline_shift
                });
                if joins {
                    let segment = segments.last_mut().expect("checked above");
                    segment.range.end += len;
                    if segment.last_font == *font && segment.last_style.same_look(&style) {
                        if let Some(run) = segment.runs.last_mut() {
                            run.len += len;
                        }
                    } else {
                        segment.runs.push(style.run(font, len));
                        segment.last_font = font.clone();
                        segment.last_style = style.clone();
                    }
                } else {
                    segments.push(Segment {
                        range: at..at + len,
                        size: style.size,
                        baseline_shift: style.baseline_shift,
                        runs: vec![style.run(font, len)],
                        last_style: style.clone(),
                        last_font: font.clone(),
                    });
                }
            }
            offset += run.text.len();
        }
        if styles.is_empty() {
            styles.push((0, self.text_style(paragraph, &RunProps::default())));
        }
        (segments, styles)
    }

    /// Text in one style, each character in the font for its script, and
    /// its runs.
    fn shape_plain(&self, text: &str, style: &TextStyle) -> (ShapedLine, Vec<TextRun>) {
        let mut runs: Vec<TextRun> = Vec::new();
        let mut last_font: Option<&Font> = None;
        for ch in text.chars() {
            let font = if is_east_asian(ch) {
                &style.east_asian
            } else {
                &style.latin
            };
            match runs.last_mut() {
                Some(run) if last_font == Some(font) => run.len += ch.len_utf8(),
                _ => {
                    runs.push(style.run(font, ch.len_utf8()));
                    last_font = Some(font);
                }
            }
        }
        let shaped = self.text_system.shape_line(
            SharedString::from(text.to_owned()),
            style.size,
            &runs,
            None,
        );
        (shaped, runs)
    }

    fn shape_marker(&self, marker: &str, style: &TextStyle) -> (ShapedLine, Vec<TextRun>) {
        let run = TextRun {
            underline: None,
            strikethrough: None,
            background_color: None,
            ..style.run(&style.latin, marker.len())
        };
        let shaped = self.text_system.shape_line(
            SharedString::from(marker.to_owned()),
            style.size,
            std::slice::from_ref(&run),
            None,
        );
        (shaped, vec![run])
    }

    /// The ascent and descent of a line of text in `style`, measured as
    /// lines of text measure theirs: by shaping a Chinese character. The
    /// font's own metrics would not do, since platforms differ in their sign
    /// and in what they include.
    fn font_metrics(&self, style: &TextStyle) -> (Pixels, Pixels) {
        const SAMPLE: &str = "国";
        let run = TextRun {
            underline: None,
            strikethrough: None,
            background_color: None,
            ..style.run(&style.east_asian, SAMPLE.len())
        };
        let shaped = self
            .text_system
            .shape_line(SAMPLE.into(), style.size, &[run], None);
        (shaped.ascent, shaped.descent)
    }
}

/// The runs covering `range` of the text that `runs` cover.
pub(crate) fn slice_runs(runs: &[TextRun], range: Range<usize>) -> Vec<TextRun> {
    let mut sliced = Vec::new();
    let mut at = 0;
    for run in runs {
        let (from, to) = (at.max(range.start), (at + run.len).min(range.end));
        if from < to {
            sliced.push(TextRun {
                len: to - from,
                ..run.clone()
            });
        }
        at += run.len;
    }
    sliced
}

/// The index of the style in effect at an offset.
fn style_index_at(styles: &[(usize, TextStyle)], offset: usize) -> usize {
    styles
        .iter()
        .rposition(|(start, _)| *start <= offset)
        .unwrap_or(0)
}

/// The x position of each character boundary in a shaped segment, ending
/// with its width.
pub(crate) fn char_xs(shaped: &ShapedLine, text: &str) -> Vec<f32> {
    let mut glyphs: Vec<(usize, f32)> = shaped
        .runs
        .iter()
        .flat_map(|run| {
            run.glyphs
                .iter()
                .map(|glyph| (glyph.index, f32::from(glyph.position.x)))
        })
        .collect();
    glyphs.sort_by_key(|glyph| glyph.0);
    let width = f32::from(shaped.width());
    let mut xs = Vec::with_capacity(text.len() + 1);
    let mut next = 0;
    for (offset, _) in text.char_indices() {
        while next < glyphs.len() && glyphs[next].0 < offset {
            next += 1;
        }
        xs.push(glyphs.get(next).map_or(width, |glyph| glyph.1));
    }
    xs.push(width);
    // Keep positions from going backwards when glyphs overlap.
    for i in 1..xs.len() {
        if xs[i] < xs[i - 1] {
            xs[i] = xs[i - 1];
        }
    }
    xs
}

pub fn to_hsla(color: Color) -> Hsla {
    let rgb = (u32::from(color.r) << 16) | (u32::from(color.g) << 8) | u32::from(color.b);
    gpui_kit::rgb(rgb).into()
}
