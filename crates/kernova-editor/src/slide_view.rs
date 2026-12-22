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

use crate::fonts::FontBook;
use crate::layout::PX_PER_PT;
use crate::slide_draw::{
    Affine, Canvas, Segment, ShapePath, SlidePainter, dash_pattern, emu, line_width,
};
use crate::text_box::BoxStyle;
use crate::text_box::TextBox;
use gpui_kit::{
    App, Bounds, ContentMask, Hsla, Image, PathBuilder, Pixels, Point, RenderImage, ShapedLine,
    TextAlign, TextRun, TransformationMatrix, Window, fill, point, px, size,
};
use kernova_document::ImageFormat;
use kernova_slides::{
    Alignment, Color, Frame, ImageId, Outline, Presentation, RunFormat, ShapeId, ShapeKind,
    VerticalAnchor,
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
    /// Pictures drawn turned or mirrored, as they last showed.
    turned: Rc<RefCell<HashMap<TurnedKey, Arc<RenderImage>>>>,
}

/// A turned picture: which, how it is turned (the transform's numbers in
/// thousandths), which part of it shows, and how many pixels it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TurnedKey {
    image: ImageId,
    turn: [i32; 4],
    part: [i32; 6],
    pixels: (u32, u32),
}

/// The most turned pictures kept, and the most pixels one is drawn.
const TURNED_KEPT: usize = 24;
const TURNED_MOST: f32 = 1600.0;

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
        for (id, data) in pictures {
            self.images.entry(*id).or_insert_with(|| {
                Arc::new(Image::from_bytes(
                    gpui_format(data.format),
                    data.bytes.to_vec(),
                ))
            });
        }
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
    };
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let mut canvas = ScreenCanvas {
            origin: bounds.origin,
            scale,
            stack: Vec::new(),
            current: Affine::translate(0.0, 0.0),
            pictures,
            window,
            cx,
        };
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
    };
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let mut canvas = ScreenCanvas {
            origin: bounds.origin,
            scale,
            stack: Vec::new(),
            current: Affine::translate(0.0, 0.0),
            pictures,
            window,
            cx,
        };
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

/// The screen, for [`SlidePainter`]: points are drawn `scale` pixels
/// large from `origin`.
struct ScreenCanvas<'a> {
    origin: Point<Pixels>,
    scale: f32,
    stack: Vec<Affine>,
    current: Affine,
    pictures: &'a SlidePictures,
    window: &'a mut Window,
    cx: &'a mut App,
}

impl ScreenCanvas<'_> {
    /// Where a point in the present coordinates is on the screen.
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        let (x, y) = self.current.apply(x, y);
        self.origin + point(px(x * self.scale), px(y * self.scale))
    }

    fn build(&self, mut builder: PathBuilder, path: &ShapePath) -> Option<gpui_kit::Path> {
        for segment in &path.segments {
            match *segment {
                Segment::MoveTo(x, y) => builder.move_to(self.at(x, y)),
                Segment::LineTo(x, y) => builder.line_to(self.at(x, y)),
                Segment::CubicTo(x1, y1, x2, y2, x, y) => {
                    builder.cubic_bezier_to(self.at(x, y), self.at(x1, y1), self.at(x2, y2))
                }
                Segment::Close => builder.close(),
            }
        }
        builder.build().ok()
    }

    /// Where a box `(x, y, width, height)` in the present coordinates goes
    /// upright on the screen: in place, or, when the coordinates turn or
    /// mirror, around the same centre.
    fn upright(&self, x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        let grow = self.current.uniform_scale() * self.scale;
        let size = size(px(width * grow), px(height * grow));
        if self.current.is_upright() {
            return Bounds::new(self.at(x, y), size);
        }
        let centre = self.at(x + width / 2.0, y + height / 2.0);
        Bounds::new(centre - point(size.width / 2.0, size.height / 2.0), size)
    }
}

impl Canvas for ScreenCanvas<'_> {
    fn text_scale(&self) -> f32 {
        self.scale / PX_PER_PT
    }

    fn push_transform(&mut self, transform: Affine) {
        self.stack.push(self.current);
        self.current = self.current.then(transform);
    }

    fn pop_transform(&mut self) {
        if let Some(previous) = self.stack.pop() {
            self.current = previous;
        }
    }

    fn fill_path(&mut self, path: &ShapePath, color: Color) {
        if let Some(path) = self.build(PathBuilder::fill(), path) {
            self.window.paint_path(path, hsla(color));
        }
    }

    /// The screen draws a gradient from its first colour to its last:
    /// DrawingML's angle runs clockwise from left to right, the screen's
    /// from the top.
    fn fill_gradient(
        &mut self,
        path: &ShapePath,
        gradient: &kernova_slides::Gradient,
        _: (f32, f32),
    ) {
        let (Some(first), Some(last)) = (gradient.stops.first(), gradient.stops.last()) else {
            return;
        };
        if let Some(path) = self.build(PathBuilder::fill(), path) {
            let angle = (gradient.angle + 90.0).rem_euclid(360.0);
            let turned = self.current.turn_degrees();
            self.window.paint_path(
                path,
                gpui_kit::linear_gradient(
                    (angle + turned).rem_euclid(360.0),
                    gpui_kit::linear_color_stop(hsla(first.color), first.position),
                    gpui_kit::linear_color_stop(hsla(last.color), last.position),
                ),
            );
        }
    }

    fn stroke_path(&mut self, path: &ShapePath, outline: &Outline) {
        // As thin as a pixel at the least, so that a hairline shows.
        let width = (line_width(outline) * self.scale * self.current.uniform_scale()).max(1.0);
        let dashes: Vec<Pixels> = dash_pattern(outline.dash)
            .iter()
            .map(|length| px(length * width))
            .collect();
        let mut builder = PathBuilder::stroke(px(width));
        if !dashes.is_empty() {
            builder = builder.dash_array(&dashes);
        }
        if let Some(path) = self.build(builder, path) {
            self.window.paint_path(path, hsla(outline.color));
        }
    }

    fn picture(
        &mut self,
        image: ImageId,
        (shown_width, shown_height): (f32, f32),
        (x, y, width, height): (f32, f32, f32, f32),
        _clipped: bool,
    ) {
        if !self.current.is_upright()
            && let Some((bounds, turned)) =
                self.turned_picture(image, (shown_width, shown_height), (x, y, width, height))
        {
            let _ = self
                .window
                .paint_image(bounds, bounds, Default::default(), turned, 0, false);
            return;
        }
        let shown = self.upright(0.0, 0.0, shown_width, shown_height);
        let grow = self.current.uniform_scale() * self.scale;
        let whole = Bounds::new(
            shown.origin + point(px(x * grow), px(y * grow)),
            size(px(width * grow), px(height * grow)),
        );
        let decoded = self
            .pictures
            .images
            .get(&image)
            .and_then(|image| image.clone().use_render_image(self.window, self.cx));
        match decoded {
            Some(decoded) => {
                let _ =
                    self.window
                        .paint_image(shown, whole, Default::default(), decoded, 0, false);
            }
            // While it decodes, or if it cannot be, a grey box holds its
            // place.
            None => self
                .window
                .paint_quad(fill(shown, gpui_kit::hsla(0.0, 0.0, 0.85, 1.0))),
        }
    }

    fn text(&mut self, text: &TextBox, x: f32, y: f32) {
        // The text was laid out at the size it shows: its lengths are in
        // the screen's pixels once multiplied by PX_PER_PT.
        let scale = self.text_scale().max(f32::EPSILON);
        let box_bounds = self.upright(x, y, text.width / scale, text.height / scale);
        let origin = box_bounds.origin;
        // Laid out upright, and turned about the box's centre as a whole.
        let turn = (!self.current.is_upright()).then(|| {
            Turn::new(
                self.current,
                box_bounds.center(),
                self.window.scale_factor(),
            )
        });
        let px_of = |points: f32| px(points * PX_PER_PT);
        for line in &text.lines {
            let baseline = origin.y + px_of(line.baseline);
            if let Some((marker_x, marker)) = &line.marker {
                let at = point(
                    origin.x + px_of(*marker_x) + marker.x,
                    baseline - marker.baseline_shift - marker.ascent(),
                );
                let height = marker.ascent() + marker.descent();
                self.paint_shaped(&marker.shaped, &marker.runs, at, height, turn.as_ref());
            }
            let left = origin.x + px_of(line.x);
            for fragment in &line.fragments {
                let at = point(
                    left + fragment.x,
                    baseline - fragment.baseline_shift - fragment.ascent(),
                );
                let height = fragment.ascent() + fragment.descent();
                self.paint_shaped(&fragment.shaped, &fragment.runs, at, height, turn.as_ref());
            }
        }
    }
}

impl ScreenCanvas<'_> {
    /// A picture turned and mirrored as the present coordinates have it:
    /// where it goes on the screen, upright, and the bitmap to draw there,
    /// which is clear outside the picture. `None` while it decodes.
    fn turned_picture(
        &mut self,
        image: ImageId,
        (shown_width, shown_height): (f32, f32),
        (x, y, width, height): (f32, f32, f32, f32),
    ) -> Option<(Bounds<Pixels>, Arc<RenderImage>)> {
        let source = self
            .pictures
            .images
            .get(&image)?
            .clone()
            .use_render_image(self.window, self.cx)?;
        let corners = [
            self.at(0.0, 0.0),
            self.at(shown_width, 0.0),
            self.at(shown_width, shown_height),
            self.at(0.0, shown_height),
        ];
        let (mut left, mut top) = (f32::INFINITY, f32::INFINITY);
        let (mut right, mut bottom) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
        for corner in corners {
            left = left.min(f32::from(corner.x));
            top = top.min(f32::from(corner.y));
            right = right.max(f32::from(corner.x));
            bottom = bottom.max(f32::from(corner.y));
        }
        let bounds = Bounds::new(
            point(px(left), px(top)),
            size(px(right - left), px(bottom - top)),
        );
        if !(right - left > 0.5 && bottom - top > 0.5) {
            return None;
        }
        let device = self.window.scale_factor();
        let fit = (TURNED_MOST / ((right - left).max(bottom - top) * device)).min(1.0);
        let out_w = ((right - left) * device * fit).ceil().max(1.0) as u32;
        let out_h = ((bottom - top) * device * fit).ceil().max(1.0) as u32;
        let [a, b, c, d, e, f] = self.current.0;
        let thousandths = |value: f32| (value * 1000.0).round() as i32;
        let key = TurnedKey {
            image,
            turn: [a, b, c, d].map(|value| thousandths(value / self.current.uniform_scale())),
            part: [x, y, width, height, shown_width, shown_height].map(thousandths),
            pixels: (out_w, out_h),
        };
        if let Some(kept) = self.pictures.turned.borrow().get(&key) {
            return Some((bounds, kept.clone()));
        }
        let source_size = source.size(0);
        let (src_w, src_h) = (
            source_size.width.0.max(0) as u32,
            source_size.height.0.max(0) as u32,
        );
        let bytes = source.as_bytes(0)?;
        if src_w == 0 || src_h == 0 || bytes.len() < (src_w * src_h * 4) as usize {
            return None;
        }
        // From the screen back to the picture's own points: the present
        // coordinates' transform undone.
        let determinant = a * d - b * c;
        if determinant.abs() < 1e-9 {
            return None;
        }
        let back = |sx: f32, sy: f32| -> (f32, f32) {
            let (px_, py_) = (
                (sx - f32::from(self.origin.x)) / self.scale - e,
                (sy - f32::from(self.origin.y)) / self.scale - f,
            );
            (
                (d * px_ - c * py_) / determinant,
                (-b * px_ + a * py_) / determinant,
            )
        };
        let mut out = vec![0u8; (out_w * out_h * 4) as usize];
        let (step_x, step_y) = ((right - left) / out_w as f32, (bottom - top) / out_h as f32);
        for row in 0..out_h {
            let sy = top + (row as f32 + 0.5) * step_y;
            for column in 0..out_w {
                let sx = left + (column as f32 + 0.5) * step_x;
                let (u, v) = back(sx, sy);
                if u < 0.0 || v < 0.0 || u > shown_width || v > shown_height {
                    continue;
                }
                let picture_x = ((u - x) / width * src_w as f32).floor();
                let picture_y = ((v - y) / height * src_h as f32).floor();
                let picture_x = (picture_x.max(0.0) as u32).min(src_w - 1);
                let picture_y = (picture_y.max(0.0) as u32).min(src_h - 1);
                let from = ((picture_y * src_w + picture_x) * 4) as usize;
                let to = ((row * out_w + column) * 4) as usize;
                out[to..to + 4].copy_from_slice(&bytes[from..from + 4]);
            }
        }
        let frame = image::Frame::new(image::RgbaImage::from_raw(out_w, out_h, out)?);
        let turned = Arc::new(RenderImage::new(vec![frame]));
        let mut kept = self.pictures.turned.borrow_mut();
        if kept.len() >= TURNED_KEPT {
            // Let the window's atlas go of them too.
            for (_, old) in kept.drain() {
                let _ = self.window.drop_image(old);
            }
        }
        kept.insert(key, turned.clone());
        Some((bounds, turned))
    }
}

/// How a turned text box's glyphs go from where they were laid out upright
/// to where they show: turned about the box's centre.
struct Turn {
    /// For the glyphs, in the window's scaled pixels.
    matrix: TransformationMatrix,
    /// The turn alone, row by row, and its centre, for what is drawn as
    /// paths.
    rows: [[f32; 2]; 2],
    centre: Point<Pixels>,
}

impl Turn {
    fn new(current: Affine, centre: Point<Pixels>, scale_factor: f32) -> Self {
        let [a, b, c, d, _, _] = current.0;
        let grow = current.uniform_scale().max(f32::EPSILON);
        let rows = [[a / grow, c / grow], [b / grow, d / grow]];
        let (cx, cy) = (
            f32::from(centre.x) * scale_factor,
            f32::from(centre.y) * scale_factor,
        );
        let matrix = TransformationMatrix {
            rotation_scale: rows,
            translation: [
                cx - (rows[0][0] * cx + rows[0][1] * cy),
                cy - (rows[1][0] * cx + rows[1][1] * cy),
            ],
        };
        Turn {
            matrix,
            rows,
            centre,
        }
    }

    fn map(&self, at: Point<Pixels>) -> Point<Pixels> {
        let (x, y) = (
            f32::from(at.x - self.centre.x),
            f32::from(at.y - self.centre.y),
        );
        self.centre
            + point(
                px(self.rows[0][0] * x + self.rows[0][1] * y),
                px(self.rows[1][0] * x + self.rows[1][1] * y),
            )
    }
}

impl ScreenCanvas<'_> {
    /// Paints a shaped piece of text with its top left at `at`, turned by
    /// `turn` if it is given.
    fn paint_shaped(
        &mut self,
        shaped: &ShapedLine,
        runs: &[TextRun],
        at: Point<Pixels>,
        height: Pixels,
        turn: Option<&Turn>,
    ) {
        let Some(turn) = turn else {
            let _ = shaped.paint(at, height, TextAlign::Left, None, self.window, self.cx);
            return;
        };
        let decorated = runs
            .iter()
            .any(|run| run.underline.is_some() || run.strikethrough.is_some());
        if !decorated {
            let _ = shaped.paint_transformed(
                at,
                height,
                TextAlign::Left,
                None,
                turn.matrix,
                self.window,
                self.cx,
            );
            return;
        }
        // The glyphs again without their lines, which would be painted
        // upright, and the lines as turned bars.
        let plain: Vec<TextRun> = runs
            .iter()
            .map(|run| TextRun {
                underline: None,
                strikethrough: None,
                ..run.clone()
            })
            .collect();
        let bare = self.window.text_system().shape_line(
            shaped.text.clone(),
            shaped.font_size,
            &plain,
            None,
        );
        let _ = bare.paint_transformed(
            at,
            height,
            TextAlign::Left,
            None,
            turn.matrix,
            self.window,
            self.cx,
        );
        let baseline = at.y + shaped.ascent;
        let mut start = 0usize;
        for run in runs {
            let end = (start + run.len).min(shaped.text.len());
            let (from, to) = (shaped.x_for_index(start), shaped.x_for_index(end));
            if let Some(underline) = &run.underline {
                let thick = underline.thickness.max(px(1.0));
                let top = baseline + shaped.descent * 0.35;
                let color = underline.color.unwrap_or(run.color);
                self.paint_bar(at.x + from, at.x + to, top, thick, color, turn);
            }
            if let Some(strike) = &run.strikethrough {
                let thick = strike.thickness.max(px(1.0));
                let top = baseline - shaped.ascent * 0.3 - thick / 2.0;
                let color = strike.color.unwrap_or(run.color);
                self.paint_bar(at.x + from, at.x + to, top, thick, color, turn);
            }
            start = end;
        }
    }

    /// A bar from `left` to `right`, `thick` high from `top`, turned.
    fn paint_bar(
        &mut self,
        left: Pixels,
        right: Pixels,
        top: Pixels,
        thick: Pixels,
        color: Hsla,
        turn: &Turn,
    ) {
        if right <= left {
            return;
        }
        let corners = [
            point(left, top),
            point(right, top),
            point(right, top + thick),
            point(left, top + thick),
        ]
        .map(|corner| turn.map(corner));
        let mut bar = PathBuilder::fill();
        bar.move_to(corners[0]);
        for corner in &corners[1..] {
            bar.line_to(*corner);
        }
        bar.close();
        if let Ok(path) = bar.build() {
            self.window.paint_path(path, color);
        }
    }
}

fn hsla(color: Color) -> Hsla {
    crate::layout::to_hsla(color)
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
    let outline = crate::slide_draw::preset_outline(&geometry, w, h);
    let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
    if let Some(path) = &outline.path {
        let mut builder = PathBuilder::stroke(px(1.0));
        for segment in &path.segments {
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
    let Some([start, after_start, end, before_end]) = outline.ends else {
        return;
    };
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
