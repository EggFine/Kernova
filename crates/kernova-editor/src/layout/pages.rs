//! Placing lines and table rows on pages.

use super::{
    DocumentLayout, Scale,
    paragraph::ParagraphLayout,
    table::{CellBox, RepeatedCells, Slot},
};
use crate::breaking::LineEnd;
use gpui_kit::{Pixels, px};
use kernova_document::{BlockId, Document, PageSetup};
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
    pub(super) fn new(page: &PageSetup, scale: Scale) -> Self {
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

/// Places lines on pages as it goes down the document.
pub(super) struct Paginator<'a> {
    pub(super) paragraphs: &'a [(BlockId, Rc<ParagraphLayout>)],
    pub(super) page_height: Pixels,
    pub(super) placed: Vec<PlacedLine>,
    pub(super) first_placed: Vec<usize>,
    pub(super) cells: Vec<CellBox>,
    pub(super) repeats: Vec<RepeatedCells>,
    pub(super) paragraph_cell: Vec<Option<usize>>,
    pub(super) page: usize,
    pub(super) y: Pixels,
}

impl Paginator<'_> {
    pub(super) fn new_page(&mut self) {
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
}

pub(super) fn paginate(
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
