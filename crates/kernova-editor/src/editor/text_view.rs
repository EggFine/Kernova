//! The text the cursor is in, as it shows on the pages: the body or, while
//! one is being edited, a page's header or footer.

use crate::layout::{Caret, CellBox, DocumentLayout, LineRef, PageStory};
use gpui_kit::{Bounds, Pixels, Point, point, px, size};
use kernova_document::{BlockId, Position};
use std::ops::Range;
use std::rc::Rc;

/// A text laid out, and where it shows. What it says of places counts from
/// the corners of the document's pages, whichever text it is.
#[derive(Clone)]
pub(crate) struct TextView {
    layout: Rc<DocumentLayout>,
    /// For a header or footer, the page it is on and its corner there.
    on: Option<(usize, Point<Pixels>)>,
}

/// A caret's position, with whether it is at the end of a wrapped line.
type Head = (Position, bool);

impl TextView {
    pub fn body(layout: Rc<DocumentLayout>) -> Self {
        TextView { layout, on: None }
    }

    pub fn story(page: usize, story: &PageStory) -> Self {
        TextView {
            layout: story.layout.clone(),
            on: Some((page, story.at)),
        }
    }

    /// The layout of the text, with its places from its own corner.
    pub fn layout(&self) -> &DocumentLayout {
        &self.layout
    }

    /// Where the layout's pages have their corners on the document's.
    pub fn corner(&self) -> Point<Pixels> {
        self.on.map_or(Point::default(), |(_, corner)| corner)
    }

    /// The active story's own page for this sheet of the document.
    pub(super) fn sheet(&self, page: usize) -> Option<&crate::layout::Page> {
        let page = match self.on {
            Some((on, _)) => (on == page).then_some(0),
            None => Some(page),
        };
        self.layout.pages.get(page?).map(Rc::as_ref)
    }

    /// Pictures in page coordinates, including the offset of a header or
    /// footer. Two copies of the same image can be next to each other.
    pub(super) fn pictures_on(
        &self,
        page: usize,
    ) -> impl Iterator<Item = (Position, Bounds<Pixels>)> + '_ {
        let corner = self.corner();
        let page = self.sheet(page);
        let floating = move |behind| {
            page.into_iter().flat_map(move |page| {
                page.floating
                    .iter()
                    .rev()
                    .filter(move |pic| pic.behind() == behind)
                    .map(move |pic| {
                        (
                            self.layout.position_of(pic.block, pic.offset),
                            Bounds::new(pic.bounds.origin + corner, pic.bounds.size),
                        )
                    })
            })
        };
        let inline = page
            .into_iter()
            .flat_map(|page| &page.lines)
            .flat_map(move |placed| {
                let line = placed.layout();
                line.images.iter().map(move |image| {
                    let pos = self.layout.position_of(placed.block, image.offset);
                    let at = corner
                        + placed.at
                        + point(line.left + image.x, line.baseline - image.height);
                    (pos, Bounds::new(at, size(image.width, image.height)))
                })
            });
        // Hit testing goes from the frontmost layer towards the paper.
        floating(false).chain(inline).chain(floating(true))
    }

    fn page(&self, page: usize) -> usize {
        self.on.map_or(page, |(on, _)| on + page)
    }

    pub fn block_index(&self, block: BlockId) -> Option<usize> {
        self.layout.block_index(block)
    }

    pub fn page_of(&self, pos: Position) -> Option<usize> {
        self.layout.page_of(pos).map(|page| self.page(page))
    }

    pub fn caret(&self, pos: Position, upstream: bool) -> Option<Caret> {
        let caret = self.layout.caret(pos, upstream)?;
        let corner = self.corner();
        Some(Caret {
            page: self.page(caret.page),
            x: corner.x + caret.x,
            top: corner.y + caret.top,
            baseline: corner.y + caret.baseline,
            ..caret
        })
    }

    pub fn placed_line(&self, pos: Position, upstream: bool) -> Option<LineRef> {
        self.layout.placed_line(pos, upstream)
    }

    pub fn line_ends(&self, at: LineRef) -> (Head, Head) {
        self.layout.line_ends(at)
    }

    /// The line an arrow key moves to; `x` is from the page's left edge.
    pub fn vertical(&self, current: LineRef, down: bool, x: Pixels) -> Option<LineRef> {
        self.layout.vertical(current, down, x - self.corner().x)
    }

    pub fn hit_line(&self, at: LineRef, x: Pixels) -> Head {
        self.layout.hit_line(at, x - self.corner().x)
    }

    /// The position nearest to a point on a page.
    pub fn hit(&self, page: usize, at: Point<Pixels>) -> Option<Head> {
        let Some((on, corner)) = self.on else {
            return self.layout.hit(page, at);
        };
        // On another page, it is above or below all of the text.
        let y = match page.cmp(&on) {
            std::cmp::Ordering::Less => px(-1.),
            std::cmp::Ordering::Equal => at.y - corner.y,
            std::cmp::Ordering::Greater => self.layout.height(),
        };
        self.layout.hit(0, point(at.x - corner.x, y))
    }

    /// The table cells on a page, and the corner their places count from.
    pub fn cells(&self, page: usize) -> (&[CellBox], Point<Pixels>) {
        let page = match self.on {
            Some((on, _)) if on == page => 0,
            Some(_) => return (&[], Point::default()),
            None => page,
        };
        (&self.layout.pages[page].cells, self.corner())
    }

    /// The first paragraph of the cell at a point on a page, if its row shows
    /// as one that was put in or taken out.
    pub fn tracked_cell_at(&self, page: usize, at: Point<Pixels>) -> Option<BlockId> {
        let (cells, corner) = self.cells(page);
        let at = at - corner;
        let cell = cells.iter().find(|cell| cell.bounds.contains(&at))?;
        cell.tint?;
        let page = if self.on.is_some() { 0 } else { page };
        let line = self.layout.pages[page].lines.get(cell.lines.start)?;
        Some(line.block)
    }

    /// Rectangles covering the text between two positions in the order of
    /// the text, on the pages `pages`.
    pub fn range_rects(
        &self,
        start: Position,
        end: Position,
        pages: Range<usize>,
    ) -> Vec<(usize, Bounds<Pixels>)> {
        let Some((on, corner)) = self.on else {
            return self.layout.range_rects(start, end, pages);
        };
        if !pages.contains(&on) {
            return Vec::new();
        }
        let rects = self.layout.range_rects(start, end, 0..1).into_iter();
        rects
            .map(|(_, rect)| (on, Bounds::new(rect.origin + corner, rect.size)))
            .collect()
    }
}
