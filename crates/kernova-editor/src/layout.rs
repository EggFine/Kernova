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

use crate::fonts::FontBook;
use gpui_kit::{Hsla, Pixels, WindowTextSystem, px};
use kernova_document::{BlockId, Color, Document, PageSetup, Paragraph, Styles, TableId};
use std::collections::HashMap;
use std::rc::Rc;

mod page_text;
mod pages;
mod paragraph;
mod places;
mod table;

pub use page_text::{PAGE_TEXT_PT, PageTextLine, page_texts};
use pages::paginate;
pub use pages::{PageGeometry, PlacedLine};
pub use paragraph::{Fragment, LineLayout, ParagraphLayout, PlacedImage, text_metrics};
pub(crate) use paragraph::{char_xs, slice_runs};
pub use places::Caret;
use table::{CELL_PADDING_PT, CELL_PADDING_VERTICAL_PT, Slot, column_edges, shifted};
pub use table::{CellBox, RepeatedCells};

/// Screen pixels per point at 100% zoom: 96 dpi, as Word on Windows shows.
pub const PX_PER_PT: f32 = 96.0 / 72.0;
/// Font size of text whose styles set none, in points.
pub const DEFAULT_FONT_SIZE_PT: f32 = 10.5;
/// Width drawn for a selected paragraph end, in points.
const PARAGRAPH_MARK_PT: f32 = 4.0;

/// Converts document points to screen pixels at a zoom factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale(pub f32);

impl Scale {
    pub fn pt(self, points: f32) -> Pixels {
        px(points * PX_PER_PT * self.0)
    }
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

#[derive(Clone, Copy)]
struct Context<'a> {
    doc: &'a Document,
    fonts: &'a FontBook,
    text_system: &'a WindowTextSystem,
    scale: Scale,
    content_width: Pixels,
    content_height: Pixels,
}

pub fn to_hsla(color: Color) -> Hsla {
    let rgb = (u32::from(color.r) << 16) | (u32::from(color.g) << 8) | u32::from(color.b);
    gpui_kit::rgb(rgb).into()
}
