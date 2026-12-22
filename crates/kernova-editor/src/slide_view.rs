//! Drawing a slide on the screen, as the PDF draws it
//! ([`crate::slide_draw`]): for a presentation window's slide and the
//! thumbnails in its slide pane.
//!
//! Shapes turn and mirror as their frames say, and so does their text:
//! its glyphs are painted under a transformation (GPUI Fast's
//! `ShapedLine::paint_transformed`), and its underlines and strikethroughs,
//! which that paints upright, are drawn here as turned bars. A picture
//! carries no transformation on the screen, so a turned or mirrored one is
//! drawn turned here first, into a bitmap as large as it shows, which is
//! kept until it turns again.

use crate::drawing::screen::{ScreenCanvas, ScreenPictures};
use crate::fonts::FontBook;
use crate::layout::PX_PER_PT;
use crate::slide_draw::{SlideCanvas, SlidePainter, emu};
use crate::text_box::BoxStyle;
use crate::text_box::TextBox;
use gpui_kit::{
    App, Bounds, ContentMask, Hsla, Image, PathBuilder, Pixels, Point, RenderImage, Window, fill,
    point, px, size,
};
use kernova_document::ImageFormat;
use kernova_drawing::{Affine, Bitmap, Canvas, Paint, Path, Rect, Segment};
use kernova_slides::{
    Alignment, Frame, ImageId, Presentation, RunFormat, ShapeId, ShapeKind, VerticalAnchor,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

/// A presentation's pictures, ready for the screen: each made once, and
/// kept while the presentation keeps it, so that it is decoded once.
#[derive(Clone, Default)]
pub struct SlidePictures {
    images: HashMap<ImageId, Arc<Image>>,
    /// Their dots, for those drawn turned or mirrored.
    dots: Rc<RefCell<HashMap<ImageId, Arc<Bitmap>>>>,
    /// What the window keeps of the shapes drawn beside them.
    shapes: ScreenPictures,
}

impl SlidePictures {
    pub fn new(presentation: &Presentation) -> Self {
        let mut pictures = SlidePictures::default();
        pictures.update(presentation);
        pictures
    }

    /// Takes in the pictures `presentation` has now: new ones are made,
    /// gone ones let go of.
    pub fn update(&mut self, presentation: &Presentation) {
        let pictures = presentation.images();
        self.images.retain(|id, image| {
            pictures
                .get(id)
                .is_some_and(|data| image.bytes() == &data.bytes[..])
        });
        let images = &self.images;
        self.dots
            .borrow_mut()
            .retain(|id, _| images.contains_key(id));
        for (id, data) in pictures {
            self.images.entry(*id).or_insert_with(|| {
                Arc::new(Image::from_bytes(
                    gpui_format(data.format),
                    data.bytes.to_vec(),
                ))
            });
        }
    }

    /// The dots of a picture the window has decoded.
    fn bitmap(&self, id: ImageId, decoded: &RenderImage) -> Option<Arc<Bitmap>> {
        if let Some(bitmap) = self.dots.borrow().get(&id) {
            return Some(bitmap.clone());
        }
        let size = decoded.size(0);
        let mut dots = decoded.as_bytes(0)?.to_vec();
        for dot in dots.as_chunks_mut::<4>().0 {
            dot.swap(0, 2);
        }
        let (width, height) = (size.width.0.max(0) as u32, size.height.0.max(0) as u32);
        let bitmap = Arc::new(Bitmap::from_straight(width, height, dots)?);
        self.dots.borrow_mut().insert(id, bitmap.clone());
        Some(bitmap)
    }
}

fn gpui_format(format: ImageFormat) -> gpui_kit::ImageFormat {
    match format {
        ImageFormat::Png => gpui_kit::ImageFormat::Png,
        ImageFormat::Jpeg => gpui_kit::ImageFormat::Jpeg,
        ImageFormat::Gif => gpui_kit::ImageFormat::Gif,
        ImageFormat::Bmp => gpui_kit::ImageFormat::Bmp,
        ImageFormat::Webp => gpui_kit::ImageFormat::Webp,
        ImageFormat::Tiff => gpui_kit::ImageFormat::Tiff,
        ImageFormat::Svg => gpui_kit::ImageFormat::Svg,
    }
}

/// The slide's size in points.
pub fn slide_points(presentation: &Presentation) -> (f32, f32) {
    let size = presentation.slide_size().clamped();
    (emu(size.width), emu(size.height))
}

/// Draws the slide at `index` of `presentation` filling `bounds`, which
/// should have the slide's shape; nothing it draws goes outside them.
pub fn paint_slide(
    presentation: &Presentation,
    index: usize,
    bounds: Bounds<Pixels>,
    fonts: &FontBook,
    pictures: &SlidePictures,
    window: &mut Window,
    cx: &mut App,
) {
    paint_slide_with(
        presentation,
        index,
        bounds,
        fonts,
        pictures,
        SlideOptions::default(),
        window,
        cx,
    );
}

/// How the slide being edited is drawn, beyond the slide itself.
#[derive(Clone, Copy, Default)]
pub struct SlideOptions<'a> {
    /// Frames to draw shapes in instead of their own: where a drag has
    /// them before it is let go.
    pub moved: Option<&'a HashMap<ShapeId, Frame>>,
    /// Empty placeholders show their dashed outline and their prompt, as
    /// PowerPoint's normal view does.
    pub prompts: bool,
    /// The shape whose text is being edited, which shows no prompt.
    pub editing: Option<ShapeId>,
}

/// [`paint_slide`], as `options` say.
#[allow(clippy::too_many_arguments)]
pub fn paint_slide_with(
    presentation: &Presentation,
    index: usize,
    bounds: Bounds<Pixels>,
    fonts: &FontBook,
    pictures: &SlidePictures,
    options: SlideOptions<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(slide) = presentation.slides().get(index) else {
        return;
    };
    let (width, height) = slide_points(presentation);
    if width <= 0.0 || f32::from(bounds.size.width) <= 0.0 {
        return;
    }
    let scale = f32::from(bounds.size.width) / width;
    let text_system = window.text_system().clone();
    let painter = SlidePainter {
        presentation,
        fonts,
        text_system: &text_system,
        moved: options.moved,
        prompts: options.prompts,
        editing: options.editing,
        kept: Some(&pictures.shapes.made),
    };
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let mut canvas = SlideScreen::new(bounds.origin, scale, fonts, pictures, window, cx);
        painter.slide(&mut canvas, slide, index + 1, (width, height));
    });
}

/// Draws a printed page, as [`crate::slides_print`] lays it out, filling
/// `bounds`, which should have the page's shape: the paper, its slides,
/// then its frames, notes, lines and number. For 打印's preview.
pub fn paint_print_page(
    presentation: &Presentation,
    page: &crate::slides_print::PrintPage,
    bounds: Bounds<Pixels>,
    fonts: &FontBook,
    pictures: &SlidePictures,
    window: &mut Window,
    cx: &mut App,
) {
    let (width, _) = page.size;
    if width <= 0.0 || f32::from(bounds.size.width) <= 0.0 {
        return;
    }
    let scale = f32::from(bounds.size.width) / width;
    window.paint_quad(fill(bounds, gpui_kit::white()));
    for placed in &page.slides {
        let (x, y, w, h) = placed.rect;
        let slide = Bounds::new(
            point(
                bounds.origin.x + px(x * scale),
                bounds.origin.y + px(y * scale),
            ),
            size(px(w * scale), px(h * scale)),
        );
        paint_slide(
            presentation,
            placed.index,
            slide,
            fonts,
            pictures,
            window,
            cx,
        );
    }
    let text_system = window.text_system().clone();
    let painter = SlidePainter {
        presentation,
        fonts,
        text_system: &text_system,
        moved: None,
        prompts: false,
        editing: None,
        kept: None,
    };
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let mut canvas = SlideScreen::new(bounds.origin, scale, fonts, pictures, window, cx);
        painter.shapes(&mut canvas, &page.marks, 0);
    });
}

/// Where a shape's text lies on its slide, for editing it: each line, and
/// each place between its characters, in the slide's points. Places are
/// counted as a paragraph and a byte offset in the paragraph's text (its
/// runs' text one after another).
pub struct ShapeText {
    lines: Vec<TextLine>,
    /// From the text box's own coordinates to the slide's.
    transform: Affine,
    origin: (f32, f32),
    /// How many times larger than its points the text was laid out.
    scale: f32,
    /// For each paragraph, where its runs are in its text and in the laid
    /// out text, which differ for a field such as the slide number.
    runs: Vec<Vec<(Range<usize>, Range<usize>)>>,
    height: f32,
}

struct TextLine {
    paragraph: usize,
    x: f32,
    top: f32,
    height: f32,
    stops: Vec<(usize, f32)>,
}

/// A place in a shape's text: a paragraph, and a byte offset in its text.
pub type TextSpot = (usize, usize);

/// Where the text of the shape `shape` on the slide at `index` lies, laid
/// out as a slide drawn `pixels_per_point` pixels a point lays it out.
pub fn shape_text(
    presentation: &Presentation,
    index: usize,
    shape: ShapeId,
    fonts: &FontBook,
    pixels_per_point: f32,
    window: &Window,
) -> Option<ShapeText> {
    let slide = presentation.slides().get(index)?;
    let shape = slide.shapes.iter().find(|each| each.id == shape)?;
    let body = shape.text()?;
    let text_system = window.text_system().clone();
    let painter = SlidePainter {
        presentation,
        fonts,
        text_system: &text_system,
        moved: None,
        prompts: false,
        editing: Some(shape.id),
        kept: None,
    };
    let scale = (pixels_per_point / PX_PER_PT).max(f32::EPSILON);
    let placed = painter.shape_text(scale, slide, shape, index + 1)?;
    Some(laid_out(placed, body, index + 1, scale))
}

/// Where the text of a table cell lies on its slide, for editing it, as
/// [`shape_text`] gives a shape's; `None` when the shape is no table or the
/// cell is not in it.
#[allow(clippy::too_many_arguments)]
pub fn cell_text(
    presentation: &Presentation,
    index: usize,
    shape: ShapeId,
    cell: (usize, usize),
    fonts: &FontBook,
    pixels_per_point: f32,
    window: &Window,
) -> Option<ShapeText> {
    let slide = presentation.slides().get(index)?;
    let shape = slide.shapes.iter().find(|each| each.id == shape)?;
    let ShapeKind::Table(table) = &shape.kind else {
        return None;
    };
    let body = &table.cell(cell.0, cell.1)?.text;
    let text_system = window.text_system().clone();
    let painter = SlidePainter {
        presentation,
        fonts,
        text_system: &text_system,
        moved: None,
        prompts: false,
        editing: Some(shape.id),
        kept: None,
    };
    let scale = (pixels_per_point / PX_PER_PT).max(f32::EPSILON);
    let placed = painter.cell_text(scale, shape, cell, index + 1)?;
    Some(laid_out(placed, body, index + 1, scale))
}

/// The row and column of the cell of the table `shape` under a point of
/// the slide at `index`, in the slide's points; `None` outside it.
pub fn cell_at(
    presentation: &Presentation,
    index: usize,
    shape: ShapeId,
    at: (f32, f32),
    fonts: &FontBook,
    window: &Window,
) -> Option<(usize, usize)> {
    let slide = presentation.slides().get(index)?;
    let shape = slide.shapes.iter().find(|each| each.id == shape)?;
    let ShapeKind::Table(table) = &shape.kind else {
        return None;
    };
    let text_system = window.text_system().clone();
    let painter = SlidePainter {
        presentation,
        fonts,
        text_system: &text_system,
        moved: None,
        prompts: false,
        editing: None,
        kept: None,
    };
    painter
        .table_grid(1.0, shape, table, index + 1)
        .cell_at(table, at)
}

/// How tall each row of the table `shape` on the slide at `index` is
/// drawn, in points: as tall as its height, or as its cells' text.
pub fn table_heights(
    presentation: &Presentation,
    index: usize,
    shape: ShapeId,
    fonts: &FontBook,
    window: &Window,
) -> Option<Vec<f32>> {
    let slide = presentation.slides().get(index)?;
    let shape = slide.shapes.iter().find(|each| each.id == shape)?;
    let ShapeKind::Table(table) = &shape.kind else {
        return None;
    };
    let text_system = window.text_system().clone();
    let painter = SlidePainter {
        presentation,
        fonts,
        text_system: &text_system,
        moved: None,
        prompts: false,
        editing: None,
        kept: None,
    };
    Some(painter.table_grid(1.0, shape, table, index + 1).heights())
}

/// What a cell's text shows as once Kernova's table style fills in what
/// `format` leaves unset: a header row's text is white and bold.
pub fn cell_defaults(
    presentation: &Presentation,
    index: usize,
    shape: ShapeId,
    row: usize,
    format: &RunFormat,
) -> Option<BoxStyle> {
    let slide = presentation.slides().get(index)?;
    let shape = slide.shapes.iter().find(|each| each.id == shape)?;
    let ShapeKind::Table(table) = &shape.kind else {
        return None;
    };
    Some(crate::slide_draw::cell_defaults(
        presentation.theme(),
        table,
        row,
        format,
    ))
}

/// Text laid out by the painter, as the places between its characters.
fn laid_out(
    placed: crate::slide_draw::PlacedText,
    body: &kernova_slides::TextBody,
    number: usize,
    scale: f32,
) -> ShapeText {
    let number = number.to_string();
    let runs = body
        .paragraphs
        .iter()
        .map(|paragraph| {
            let (mut model, mut laid) = (0usize, 0usize);
            paragraph
                .runs
                .iter()
                .map(|run| {
                    let length = run.text.len();
                    let shown = match run.field.as_deref() {
                        Some("slidenum") => number.len(),
                        _ => length,
                    };
                    let pair = (model..model + length, laid..laid + shown);
                    model += length;
                    laid += shown;
                    pair
                })
                .collect()
        })
        .collect();
    ShapeText {
        lines: placed
            .laid
            .lines
            .iter()
            .map(|line| TextLine {
                paragraph: line.paragraph,
                x: line.x,
                top: line.top,
                height: line.height,
                stops: line.stops.clone(),
            })
            .collect(),
        transform: placed.transform,
        origin: (placed.x, placed.y),
        scale,
        runs,
        height: placed.laid.height / scale,
    }
}

/// The address of the link under a point of the slide at `index`, in the
/// slide's points: of the frontmost shape whose linked text lies under it,
/// as a slide show opens it on a click. Text in tables is not looked at.
pub fn link_at(
    presentation: &Presentation,
    index: usize,
    (x, y): (f32, f32),
    fonts: &FontBook,
    window: &Window,
) -> Option<String> {
    let slide = presentation.slides().get(index)?;
    slide.shapes.iter().rev().find_map(|shape| {
        let body = shape.text()?;
        let linked = body
            .paragraphs
            .iter()
            .any(|paragraph| paragraph.runs.iter().any(|run| run.format.link.is_some()));
        if !linked {
            return None;
        }
        let text = shape_text(presentation, index, shape.id, fonts, PX_PER_PT, window)?;
        body.paragraphs
            .iter()
            .enumerate()
            .find_map(|(at, paragraph)| {
                let mut start = 0;
                paragraph.runs.iter().find_map(|run| {
                    let end = start + run.text.len();
                    let range = ((at, start), (at, end));
                    start = end;
                    let link = run.format.link.as_ref()?;
                    text.highlight(range.0, range.1)
                        .iter()
                        .any(|quad| inside(quad, (x, y)))
                        .then(|| link.clone())
                })
            })
    })
}

/// Whether a point lies in a four-cornered shape whose corners go round it
/// one way.
fn inside(quad: &[(f32, f32); 4], (x, y): (f32, f32)) -> bool {
    let side =
        |(ax, ay): (f32, f32), (bx, by): (f32, f32)| (bx - ax) * (y - ay) - (by - ay) * (x - ax);
    let sides: Vec<f32> = (0..4).map(|i| side(quad[i], quad[(i + 1) % 4])).collect();
    sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0)
}

/// How a run of the shape `shape`'s text shows, at a paragraph's `level`,
/// once the master fills in what `format` leaves unset; and the alignment
/// and anchor its paragraphs and text box get when they leave theirs unset.
pub fn shape_defaults(
    presentation: &Presentation,
    index: usize,
    shape: ShapeId,
    level: u8,
    format: &RunFormat,
) -> Option<(BoxStyle, Alignment, VerticalAnchor)> {
    let slide = presentation.slides().get(index)?;
    let shape = slide.shapes.iter().find(|each| each.id == shape)?;
    Some(crate::slide_draw::shape_defaults(
        presentation.theme(),
        slide,
        shape,
        level,
        format,
    ))
}

impl ShapeText {
    /// How tall the text is, in points.
    pub fn height(&self) -> f32 {
        self.height
    }

    fn to_slide(&self, x: f32, y: f32) -> (f32, f32) {
        self.transform.apply(self.origin.0 + x, self.origin.1 + y)
    }

    fn to_box(&self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.transform.0;
        let determinant = a * d - b * c;
        if determinant.abs() < 1e-9 {
            return (0.0, 0.0);
        }
        let (x, y) = (x - e, y - f);
        (
            (d * x - c * y) / determinant - self.origin.0,
            (-b * x + a * y) / determinant - self.origin.1,
        )
    }

    fn laid_offset(&self, (paragraph, offset): TextSpot) -> usize {
        let Some(runs) = self.runs.get(paragraph) else {
            return offset;
        };
        for (model, laid) in runs {
            if offset >= model.start && offset <= model.end {
                return if model.len() == laid.len() {
                    laid.start + (offset - model.start)
                } else if offset == model.start {
                    laid.start
                } else {
                    laid.end
                };
            }
        }
        runs.last().map_or(offset, |(_, laid)| laid.end)
    }

    fn model_offset(&self, paragraph: usize, laid_at: usize) -> usize {
        let Some(runs) = self.runs.get(paragraph) else {
            return laid_at;
        };
        for (model, laid) in runs {
            if laid_at >= laid.start && laid_at <= laid.end {
                return if model.len() == laid.len() {
                    model.start + (laid_at - laid.start)
                } else if laid_at == laid.start {
                    model.start
                } else {
                    model.end
                };
            }
        }
        runs.last().map_or(laid_at, |(model, _)| model.end)
    }

    /// The line a place is on: the one it starts or lies inside, or the
    /// paragraph's last at its end.
    fn line_of(&self, spot: TextSpot) -> Option<usize> {
        let at = self.laid_offset(spot);
        let mut last = None;
        for (index, line) in self.lines.iter().enumerate() {
            if line.paragraph != spot.0 {
                continue;
            }
            let (first, end) = match (line.stops.first(), line.stops.last()) {
                (Some(first), Some(end)) => (first.0, end.0),
                _ => (0, 0),
            };
            if at >= first && at < end {
                return Some(index);
            }
            last = Some(index);
        }
        last
    }

    /// How far into its line a place is, in points from the box's left.
    fn x_in(&self, line: &TextLine, at: usize) -> f32 {
        let stop = line
            .stops
            .iter()
            .rev()
            .find(|(offset, _)| *offset <= at)
            .or(line.stops.first())
            .map_or(0.0, |(_, x)| *x);
        (line.x + stop / PX_PER_PT) / self.scale
    }

    fn nearest(&self, line: &TextLine, x: f32) -> usize {
        line.stops
            .iter()
            .min_by(|a, b| {
                let da = ((line.x + a.1 / PX_PER_PT) / self.scale - x).abs();
                let db = ((line.x + b.1 / PX_PER_PT) / self.scale - x).abs();
                da.total_cmp(&db)
            })
            .map_or(0, |(offset, _)| *offset)
    }

    /// The caret at a place: its top and its bottom on the slide.
    pub fn caret(&self, spot: TextSpot) -> Option<((f32, f32), (f32, f32))> {
        let line = &self.lines[self.line_of(spot)?];
        let x = self.x_in(line, self.laid_offset(spot));
        let (top, bottom) = (line.top / self.scale, (line.top + line.height) / self.scale);
        Some((self.to_slide(x, top), self.to_slide(x, bottom)))
    }

    /// The place nearest a point of the slide.
    pub fn spot_at(&self, x: f32, y: f32) -> TextSpot {
        let (x, y) = self.to_box(x, y);
        let line = self
            .lines
            .iter()
            .find(|line| y < (line.top + line.height) / self.scale)
            .or(self.lines.last());
        let Some(line) = line else {
            return (0, 0);
        };
        let nearest = self.nearest(line, x);
        (line.paragraph, self.model_offset(line.paragraph, nearest))
    }

    /// The start and end of the line a place is on.
    pub fn line_ends(&self, spot: TextSpot) -> (TextSpot, TextSpot) {
        let Some(line) = self.line_of(spot).map(|index| &self.lines[index]) else {
            return (spot, spot);
        };
        let first = line.stops.first().map_or(0, |stop| stop.0);
        let end = line.stops.last().map_or(0, |stop| stop.0);
        // A wrapped line goes on to the next: its end is where that starts,
        // which is the next line's place, so End stops before it.
        let wrapped = self
            .lines
            .iter()
            .any(|other| other.paragraph == line.paragraph && other.top > line.top);
        let end = if wrapped && end > first {
            line.stops
                .iter()
                .rev()
                .nth(1)
                .map_or(end, |stop| stop.0)
                .max(first)
        } else {
            end
        };
        (
            (line.paragraph, self.model_offset(line.paragraph, first)),
            (line.paragraph, self.model_offset(line.paragraph, end)),
        )
    }

    /// The place on the line above or below, nearest `x` (in points from
    /// the box's left; the caret's own when `None`), and that `x`; `None`
    /// at the first or last line.
    pub fn vertical(&self, spot: TextSpot, x: Option<f32>, down: bool) -> Option<(TextSpot, f32)> {
        let index = self.line_of(spot)?;
        let line = &self.lines[index];
        let x = x.unwrap_or_else(|| self.x_in(line, self.laid_offset(spot)));
        let next = if down {
            index + 1
        } else {
            index.checked_sub(1)?
        };
        let other = self.lines.get(next)?;
        let nearest = self.nearest(other, x);
        Some((
            (other.paragraph, self.model_offset(other.paragraph, nearest)),
            x,
        ))
    }

    /// The selection from `from` to `to` as a quadrilateral for each line
    /// it covers, corners on the slide.
    pub fn highlight(&self, from: TextSpot, to: TextSpot) -> Vec<[(f32, f32); 4]> {
        let (from, to) = if from <= to { (from, to) } else { (to, from) };
        let mut shapes = Vec::new();
        for line in &self.lines {
            let (first, end) = match (line.stops.first(), line.stops.last()) {
                (Some(first), Some(end)) => (first.0, end.0),
                _ => continue,
            };
            let starts = (line.paragraph, self.model_offset(line.paragraph, first));
            let ends = (line.paragraph, self.model_offset(line.paragraph, end));
            if ends < from || starts >= to {
                continue;
            }
            let left = if from > starts {
                self.x_in(line, self.laid_offset(from))
            } else {
                self.x_in(line, first)
            };
            let mut right = if to < ends {
                self.x_in(line, self.laid_offset(to))
            } else {
                self.x_in(line, end)
            };
            // A selection going on past a paragraph's end shows a little
            // of the end, as a space would.
            if to.0 > line.paragraph && to > ends {
                right += 4.0;
            }
            if right <= left {
                continue;
            }
            let (top, bottom) = (line.top / self.scale, (line.top + line.height) / self.scale);
            shapes.push([
                self.to_slide(left, top),
                self.to_slide(right, top),
                self.to_slide(right, bottom),
                self.to_slide(left, bottom),
            ]);
        }
        shapes
    }
}

/// A window's canvas with a presentation's pictures.
struct SlideScreen<'a> {
    canvas: ScreenCanvas<'a>,
    pictures: &'a SlidePictures,
}

impl<'a> SlideScreen<'a> {
    /// The window from `origin`, points drawn `scale` pixels large.
    fn new(
        origin: Point<Pixels>,
        scale: f32,
        fonts: &'a FontBook,
        pictures: &'a SlidePictures,
        window: &'a mut Window,
        cx: &'a mut App,
    ) -> Self {
        SlideScreen {
            canvas: ScreenCanvas::new(origin, scale, fonts, &pictures.shapes, window, cx),
            pictures,
        }
    }
}

impl SlideCanvas for SlideScreen<'_> {
    fn canvas(&mut self) -> &mut dyn Canvas {
        &mut self.canvas
    }

    fn text_scale(&self) -> f32 {
        self.canvas.scale() / PX_PER_PT
    }

    fn picture(&mut self, image: ImageId, (width, height): (f32, f32), whole: Rect, _: bool) {
        let canvas = &mut self.canvas;
        let decoded = self
            .pictures
            .images
            .get(&image)
            .and_then(|image| image.clone().use_render_image(canvas.window, canvas.cx));
        let shown = canvas.upright(0.0, 0.0, width, height);
        let Some(decoded) = decoded else {
            // While it decodes, or if it cannot be, a grey box holds its
            // place.
            let grey = gpui_kit::hsla(0.0, 0.0, 0.85, 1.0);
            canvas.masked(|window, _| window.paint_quad(fill(shown, grey)));
            return;
        };
        if canvas.current().is_upright() {
            let grow = canvas.current().uniform_scale() * canvas.scale();
            let whole = Bounds::new(
                shown.origin + point(px(whole.x * grow), px(whole.y * grow)),
                size(px(whole.width * grow), px(whole.height * grow)),
            );
            canvas.masked(|window, _| {
                let _ = window.paint_image(shown, whole, Default::default(), decoded, 0, false);
            });
            return;
        }
        // The window draws pictures upright only.
        if let Some(bitmap) = self.pictures.bitmap(image, &decoded) {
            let place = Affine::translate(whole.x, whole.y).then(Affine::scale(
                whole.width / bitmap.width() as f32,
                whole.height / bitmap.height() as f32,
            ));
            let paint = Paint::Picture {
                bitmap,
                place,
                tiled: false,
                smooth: true,
                alpha: 1.0,
            };
            let shown = Rect::new(0.0, 0.0, width, height);
            canvas.fill(&Path::rect(shown), &paint);
        }
    }

    fn text(&mut self, text: &TextBox, x: f32, y: f32) {
        self.canvas.text_box(text, x, y);
    }
}

/// Draws a preset shape's outline filling `bounds`, as 插入's 形状 gallery
/// shows it, with arrowheads at a line's start and end when `arrows` says
/// so.
pub fn paint_preset_icon(
    preset: &str,
    arrows: (bool, bool),
    bounds: Bounds<Pixels>,
    color: Hsla,
    window: &mut Window,
) {
    let geometry = kernova_slides::Geometry {
        preset: preset.into(),
        ..kernova_slides::Geometry::default()
    };
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let drawn = crate::slide_draw::drawn(&geometry, (w, h));
    let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
    for part in drawn.paths.iter().filter(|part| part.outlined) {
        let mut builder = PathBuilder::stroke(px(1.0));
        for segment in &part.path.segments {
            match *segment {
                Segment::MoveTo(x, y) => builder.move_to(at(x, y)),
                Segment::LineTo(x, y) => builder.line_to(at(x, y)),
                Segment::CubicTo(x1, y1, x2, y2, x, y) => {
                    builder.cubic_bezier_to(at(x, y), at(x1, y1), at(x2, y2))
                }
                Segment::Close => builder.close(),
            }
        }
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    }
    if !(arrows.0 || arrows.1) {
        return;
    }
    let line: Vec<(f32, f32)> = drawn
        .paths
        .iter()
        .flat_map(|part| part.path.flatten(0.1))
        .flat_map(|(points, _)| points)
        .collect();
    let [start, after_start, .., before_end, end] = line[..] else {
        if let [start, end] = line[..] {
            arrow_heads(arrows, [start, end, end, start], at, color, window);
        }
        return;
    };
    arrow_heads(
        arrows,
        [start, after_start, end, before_end],
        at,
        color,
        window,
    );
}

/// Small arrowheads at a line's start and end, each given with the point
/// it comes from.
fn arrow_heads(
    arrows: (bool, bool),
    [start, after_start, end, before_end]: [(f32, f32); 4],
    at: impl Fn(f32, f32) -> Point<Pixels>,
    color: Hsla,
    window: &mut Window,
) {
    for (on, tip, from) in [(arrows.0, start, after_start), (arrows.1, end, before_end)] {
        if !on {
            continue;
        }
        let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
        let length = dx.hypot(dy).max(0.01);
        let (ux, uy) = (dx / length, dy / length);
        let (size, half) = (6.0, 3.0);
        let base = (tip.0 - ux * size, tip.1 - uy * size);
        let mut head = PathBuilder::fill();
        head.move_to(at(tip.0, tip.1));
        head.line_to(at(base.0 - uy * half, base.1 + ux * half));
        head.line_to(at(base.0 + uy * half, base.1 - ux * half));
        head.close();
        if let Ok(path) = head.build() {
            window.paint_path(path, color);
        }
    }
}
