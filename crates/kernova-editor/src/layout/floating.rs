//! Floating drawings are attached to a character, but occupy space in page
//! coordinates. Resolve the anchor before wrapping, so a drawing cannot push
//! its own anchor down the page indefinitely.
use super::{ImageMark, LineLayout, Page, PageGeometry, pt};
use gpui_kit::{Bounds, Pixels, Point, point, px, size};
use kernova_document::{
    BlockId, Document, ImageId, InlineImage, PageEdge, PictureOffset, PictureReference,
    PictureWrap, WrapSide,
};
use kernova_ooxml::wrap::Contour;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct FloatingPicture {
    /// Column left and paragraph top before this picture displaced any text.
    pub(crate) anchor: Point<Pixels>,
    pub block: BlockId,
    pub offset: usize,
    pub image: ImageId,
    pub bounds: Bounds<Pixels>,
    pub wrap: PictureWrap,
    pub side: WrapSide,
    /// A drawing in a cell only displaces lines from the same cell. Its
    /// natural position follows the cell if a row moves to a new page.
    cell: Option<(usize, Point<Pixels>)>,
    pub layer: u32,
    pub mark: Option<ImageMark>,
    exclusion: Bounds<Pixels>,
    contour: Option<Arc<Contour>>,
}

impl FloatingPicture {
    pub fn behind(&self) -> bool {
        self.wrap == PictureWrap::Behind
    }

    fn exclude(&self, y: Pixels, height: Pixels, blocked: &mut Vec<Range<Pixels>>) {
        let b = self.bounds;
        let rect = self.exclusion;
        let Some(mask) = &self.contour else {
            blocked.push(rect.left()..rect.right());
            return;
        };
        // Expand occupied pixels by the four clearances, not the bitmap
        // envelope. The lower clearance affects the start of the query.
        let top = (y - b.top() - (rect.bottom() - b.bottom())) / b.size.height;
        let bottom = (y + height - rect.top()) / b.size.height;
        for run in mask.spans(top..bottom, self.wrap == PictureWrap::Through) {
            let x = rect.left() + b.size.width * run.start;
            let end = rect.right() - b.size.width * (1. - run.end);
            blocked.push(x..end);
        }
    }
}

#[derive(Debug)]
pub(super) struct Anchor {
    pub offset: usize,
    pub image: InlineImage,
    pub mark: Option<ImageMark>,
    pub outline: Option<Arc<Contour>>,
}

pub(super) type Anchors = Vec<Anchor>;
pub(super) type Drawings = BTreeMap<usize, Vec<FloatingPicture>>;
/// Available spans by visual line. Cells also reserve space above a line
/// blocked across its full width and below the text for tall pictures.
#[derive(Default, PartialEq)]
pub(super) struct Spans {
    pub rows: BTreeMap<usize, Vec<Range<Pixels>>>,
    pub gaps: BTreeMap<usize, Pixels>,
    pub cell_height: Pixels,
}

fn coordinate(
    axis: (PictureReference, PictureOffset),
    side: Pixels,
    paper: Pixels,
    margin: Range<Pixels>,
    column: Range<Pixels>,
    paragraph: Pixels,
    character: Pixels,
) -> Pixels {
    let range = match axis.0 {
        PictureReference::Page => px(0.)..paper,
        PictureReference::Margin => margin,
        PictureReference::Column => column,
        PictureReference::Paragraph => paragraph..paragraph,
        PictureReference::Line | PictureReference::Character => character..character,
    };
    let slack = range.end - range.start - side;
    let delta = match axis.1 {
        PictureOffset::Points(n) => pt(n),
        PictureOffset::Start => px(0.),
        PictureOffset::Center => slack / 2.,
        PictureOffset::End => slack,
    };
    (range.start + delta).clamp(px(0.), (paper - side).max(px(0.)))
}

pub(super) fn drawings(
    pages: &[Rc<Page>],
    doc: &Document,
    story: Option<(PageGeometry, PageEdge)>,
) -> Drawings {
    let mut pictures = Drawings::new();
    for (index, page) in pages.iter().enumerate() {
        // Headers and footers use a local text origin. Positioned pictures
        // still refer to the real sheet, including when used as watermarks.
        let (paper, origin) = match story {
            None => (page.geometry, Point::default()),
            Some((paper, edge)) => {
                let y = match edge {
                    PageEdge::Header => paper.header,
                    PageEdge::Footer => paper.height - paper.footer - page.geometry.height,
                };
                (paper, point(paper.margin_left, y))
            }
        };
        let body = paper.body();
        let mut start = px(0.);
        let mut previous = None;
        for placed in &page.lines {
            if previous != Some((placed.block, placed.at.x)) {
                previous = Some((placed.block, placed.at.x));
                start = placed.at.y;
            }
            let line = placed.layout();
            let column = placed.at.x + placed.paragraph.column_x + origin.x;
            for &Anchor {
                offset,
                image,
                mark,
                ref outline,
            } in &placed.paragraph.anchors
            {
                if !line.range.contains(&offset) {
                    continue;
                }
                let Some(pos) = image.placement else { continue };
                let (width, height) = (pt(image.width), pt(image.height));
                let scale = (paper.width / width.max(px(0.01)))
                    .min(paper.height / height.max(px(0.01)))
                    .min(1.);
                let dimensions = size(width * scale, height * scale);
                let x = coordinate(
                    pos.horizontal,
                    dimensions.width,
                    paper.width,
                    body.left()..body.right(),
                    column..column + placed.paragraph.column_width,
                    column,
                    placed.at.x + origin.x + line.left + line.x_of(offset),
                ) - origin.x;
                let y = coordinate(
                    pos.vertical,
                    dimensions.height,
                    paper.height,
                    body.top()..body.bottom(),
                    body.top()..body.bottom(),
                    start + origin.y,
                    placed.at.y + origin.y,
                ) - origin.y;
                let bounds = Bounds::new(point(x, y), dimensions);
                let [l, t, r, b] = pos.distances.map(|n| pt(n.max(0.)));
                let exclusion = Bounds::new(
                    point(x - l, y - t),
                    size(dimensions.width + l + r, dimensions.height + t + b),
                );
                pictures.entry(index).or_default().push(FloatingPicture {
                    anchor: point(column - origin.x, start),
                    cell: placed.cell.map(|i| (i, page.cells[i].bounds.origin)),
                    block: placed.block,
                    offset,
                    image: image.image,
                    bounds,
                    wrap: pos.wrap,
                    side: pos.side,
                    layer: pos.layer,
                    contour: if pos.wrap.uses_contour() {
                        outline.clone().or_else(|| {
                            doc.image(image.image)
                                .and_then(|data| Contour::of(&data.bytes))
                        })
                    } else {
                        None
                    },
                    mark,
                    exclusion,
                });
            }
        }
    }
    for page in pictures.values_mut() {
        page.sort_by_key(|pic| (!pic.behind(), pic.layer));
    }
    pictures
}

/// Reattach the initial cell-relative rectangles after table measurement.
/// Never use the displaced first text line as the new anchor.
pub(super) fn follow_cells(pages: &mut [Rc<Page>], drawings: &Drawings) {
    if !drawings.values().flatten().any(|pic| pic.cell.is_some()) {
        return;
    }
    let cells: HashMap<_, _> = pages
        .iter()
        .enumerate()
        .flat_map(|(i, page)| {
            page.lines.iter().filter_map(move |line| {
                let cell = line.cell?;
                Some((line.block, (i, cell, page.cells[cell].bounds.origin)))
            })
        })
        .collect();
    for page in pages
        .iter_mut()
        .filter(|p| p.floating.iter().any(|pic| pic.cell.is_some()))
    {
        Rc::make_mut(page).floating.retain(|pic| pic.cell.is_none());
    }
    for pic in drawings.values().flatten() {
        let (Some((_, old)), Some(&(page, cell, new))) = (pic.cell, cells.get(&pic.block)) else {
            continue;
        };
        let mut pic = pic.clone();
        let delta = new - old;
        pic.cell = Some((cell, new));
        pic.bounds.origin += delta;
        pic.exclusion.origin += delta;
        pic.anchor += delta;
        Rc::make_mut(&mut pages[page]).floating.push(pic);
    }
    for page in pages
        .iter_mut()
        .filter(|p| p.floating.iter().any(|pic| pic.cell.is_some()))
    {
        Rc::make_mut(page)
            .floating
            .sort_by_key(|pic| (!pic.behind(), pic.layer));
    }
}

impl Page {
    /// Find the first band with room for this line. Empty spans mean a
    /// normal full line, including the common case of no floating pictures.
    pub(super) fn line_room(
        &self,
        at: Point<Pixels>,
        line: &LineLayout,
        cell: Option<usize>,
    ) -> (Pixels, Vec<Range<Pixels>>) {
        let mut y = at.y;
        if self.floating.is_empty() || (line.pieces.is_empty() && line.images.is_empty()) {
            return (y, Vec::new());
        }
        let minimum = line
            .pieces
            .iter()
            .fold(pt(24.), |width, piece| width.max(piece.glyphs.font_size));
        let minimum = line
            .images
            .iter()
            .fold(minimum, |n, image| n.max(image.width));
        let left = at.x + line.indents.start;
        let right = at.x + line.indents.end;
        let mut blocked = Vec::new();
        loop {
            let mut below = None::<Pixels>;
            blocked.clear();
            for pic in &self.floating {
                let rect = pic.exclusion;
                if pic.cell.map(|(index, _)| index) != cell
                    || !pic.wrap.wraps_text()
                    || rect.top() >= y + line.height
                    || rect.bottom() <= y
                    || rect.right() <= left
                    || rect.left() >= right
                {
                    continue;
                }
                let before = blocked.len();
                if pic.wrap == PictureWrap::TopBottom {
                    blocked.push(left..right);
                } else {
                    pic.exclude(y, line.height, &mut blocked);
                    if pic.side != WrapSide::Both
                        && let Some(first) = blocked.get(before)
                    {
                        // Decide from the visible outline on this line, not
                        // the blank space in the neighbouring column.
                        let a = first.start;
                        let b = blocked.last().unwrap().end;
                        blocked.truncate(before);
                        if b <= left || a >= right {
                            continue;
                        }
                        let use_left = pic.side == WrapSide::Left
                            || (pic.side == WrapSide::Largest && a - left >= right - b);
                        blocked.push(if use_left { a..right } else { left..b });
                    }
                }
                if blocked.len() != before {
                    // A full-width silhouette can narrow again on its next row.
                    let end = if pic.contour.is_some() {
                        rect.bottom().min(y + line.height.max(px(1.)))
                    } else {
                        rect.bottom()
                    };
                    below = Some(below.map_or(end, |v| v.min(end)));
                }
            }
            let Some(next) = below else {
                return (y, Vec::new());
            };
            blocked.sort_by(|a, b| f32::from(a.start).total_cmp(&f32::from(b.start)));
            let mut slots = Vec::new();
            let mut x = left;
            for band in &blocked {
                // A silhouette spanning two columns can touch this one
                // with its transparent area alone.
                if band.end <= left || band.start >= right {
                    continue;
                }
                if band.start - x >= minimum {
                    slots.push((x - at.x)..(band.start - at.x));
                }
                x = x.max(band.end);
            }
            if x == left {
                return (y, Vec::new());
            }
            if right - x >= minimum {
                slots.push((x - at.x)..(right - at.x));
            }
            if !slots.is_empty() {
                return (y, slots);
            }
            y = next;
        }
    }

    pub(super) fn table_top(&self, at: Point<Pixels>, width: Pixels, height: Pixels) -> Pixels {
        let mut top = at.y;
        loop {
            let before = top;
            for pic in &self.floating {
                let rect = pic.exclusion;
                if pic.cell.is_none()
                    && pic.wrap.wraps_text()
                    && rect.top() < top + height
                    && rect.bottom() > top
                    && rect.left() < at.x + width
                    && rect.right() > at.x
                {
                    top = rect.bottom();
                }
            }
            if top == before {
                return top;
            }
        }
    }
}

pub(super) fn spans(pages: &[Rc<Page>]) -> HashMap<BlockId, Spans> {
    let mut result = HashMap::<BlockId, Spans>::new();
    for page in pages.iter().filter(|page| !page.floating.is_empty()) {
        for pic in &page.floating {
            if let Some((_, origin)) = pic.cell {
                let plan = result.entry(pic.block).or_default();
                plan.cell_height = plan
                    .cell_height
                    .max((pic.bounds.bottom() - origin.y).min(page.geometry.content_height));
            }
        }
        for placed in &page.lines {
            let mut at = placed.at;
            at.x += placed.paragraph.column_x;
            at.y -= placed.layout().cell_gap;
            let (top, spans) = page.line_room(at, placed.layout(), placed.cell);
            if placed.cell.is_some() && top > at.y {
                result
                    .entry(placed.block)
                    .or_default()
                    .gaps
                    .insert(placed.line, top - at.y);
            }
            if !spans.is_empty() {
                let plan = &mut result.entry(placed.block).or_default().rows;
                let line = placed.layout();
                // A narrow strip can turn a single line into dozens. Plan
                // the extra rows in one pass, then refine their heights
                // and indents from the actual broken lines on the next pass.
                let room: Pixels = spans.iter().map(|r| r.end - r.start).sum();
                if placed.ends_paragraph() && room * 4. < placed.paragraph.available_width {
                    for index in 1..=128 {
                        at.y += line.height.max(px(1.));
                        if at.y + line.height > page.geometry.body().bottom() {
                            break;
                        }
                        let (top, slots) = page.line_room(at, line, placed.cell);
                        if slots.is_empty() || top != at.y {
                            break;
                        }
                        plan.insert(placed.line + index, slots);
                    }
                }
                plan.insert(placed.line, spans);
            }
        }
    }
    result
}
