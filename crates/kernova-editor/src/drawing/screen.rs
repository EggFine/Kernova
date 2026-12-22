//! Drawing in a window.
//!
//! Solid paths, gradients of two colours and upright pictures go to the
//! window as they are, sharp at any zoom. What the window cannot draw, a
//! gradient of more colours, a pattern, a turned picture or anything inside
//! an odd shape, is first drawn into a picture as fine as the screen, which
//! is kept for as long as it looks the same.

use super::one_line;
use super::page::render_image;
use crate::fonts::FontBook;
use crate::layout::PX_PER_PT;
use crate::text_box::TextBox;
use gpui_kit::{
    App, Bounds, ContentMask, FillOptions, FillRule, Hsla, PathBuilder, PathStyle, Pixels, Point,
    RenderImage, ShapedLine, StrokeOptions, TextAlign, TextRun, TransformationMatrix, Window,
    point, px, size,
};
use kernova_drawing::canvas::{Bitmap, Canvas, Font, Paint, Stroke};
use kernova_drawing::raster::RasterCanvas;
use kernova_drawing::style::{Cap, Join};
use kernova_drawing::{Affine, Path, PictureCache, Rect, Rgba, Segment, look_key};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// What a window keeps of the shapes it drew: the pictures made of them,
/// and those pictures as the window holds them. Clones share it.
#[derive(Clone, Default)]
pub struct ScreenPictures {
    pub(crate) made: Rc<PictureCache>,
    held: Rc<RefCell<Held>>,
}

/// Pictures handed to the window, by the bitmap they are of.
#[derive(Default)]
struct Held {
    images: HashMap<u64, (Arc<RenderImage>, u64)>,
    clock: u64,
    dots: usize,
}

/// How many dots of pictures a window holds.
const HELD_DOTS: usize = 48_000_000;
/// The most dots a side of a picture made for the screen has: larger ones,
/// far zoomed in, are made more coarsely.
const MOST_ACROSS: f32 = 4096.0;

impl ScreenPictures {
    fn image(&self, bitmap: &Bitmap, window: &mut Window) -> Option<Arc<RenderImage>> {
        let mut held = self.held.borrow_mut();
        held.clock += 1;
        let now = held.clock;
        if let Some((image, used)) = held.images.get_mut(&bitmap.id()) {
            *used = now;
            return Some(image.clone());
        }
        let count = |image: &RenderImage| {
            let size = image.size(0);
            (size.width.0.max(0) * size.height.0.max(0)) as usize
        };
        let image = render_image(bitmap)?;
        held.dots += count(&image);
        held.images.insert(bitmap.id(), (image.clone(), now));
        while held.dots > HELD_DOTS && held.images.len() > 1 {
            let images = held.images.iter();
            let oldest = images.min_by_key(|(_, (_, used))| *used).map(|(id, _)| *id);
            if let Some((old, _)) = oldest.and_then(|id| held.images.remove(&id)) {
                held.dots -= count(&old);
                let _ = window.drop_image(old);
            }
        }
        Some(image)
    }
}

/// A window to draw on: points are drawn `scale` pixels large from
/// `origin`.
pub(crate) struct ScreenCanvas<'a> {
    origin: Point<Pixels>,
    scale: f32,
    stack: Vec<Pushed>,
    current: Affine,
    /// What the pushed clips leave: a box of the window, and paths in the
    /// canvas's own points.
    mask: Option<Bounds<Pixels>>,
    clips: Vec<Path>,
    fonts: &'a FontBook,
    kept: &'a ScreenPictures,
    pub(crate) window: &'a mut Window,
    pub(crate) cx: &'a mut App,
}

/// What a pop goes back to.
enum Pushed {
    Transform(Affine),
    Mask(Option<Bounds<Pixels>>),
    Clip,
}

impl<'a> ScreenCanvas<'a> {
    pub(crate) fn new(
        origin: Point<Pixels>,
        scale: f32,
        fonts: &'a FontBook,
        kept: &'a ScreenPictures,
        window: &'a mut Window,
        cx: &'a mut App,
    ) -> Self {
        ScreenCanvas {
            origin,
            scale,
            stack: Vec::new(),
            current: Affine::translate(0.0, 0.0),
            mask: None,
            clips: Vec::new(),
            fonts,
            kept,
            window,
            cx,
        }
    }

    /// How many pixels a point is large, before the pushed transforms.
    pub(crate) fn scale(&self) -> f32 {
        self.scale
    }

    /// From the present coordinates to the canvas's points.
    pub(crate) fn current(&self) -> Affine {
        self.current
    }

    /// Where a point in the present coordinates is on the screen.
    pub(crate) fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        let (x, y) = self.current.apply(x, y);
        self.origin + point(px(x * self.scale), px(y * self.scale))
    }

    /// Where a box `(x, y, width, height)` in the present coordinates goes
    /// upright on the screen: in place, or, when the coordinates turn or
    /// mirror, around the same centre.
    pub(crate) fn upright(&self, x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        let grow = self.current.uniform_scale() * self.scale;
        let size = size(px(width * grow), px(height * grow));
        if self.current.is_upright() {
            return Bounds::new(self.at(x, y), size);
        }
        let centre = self.at(x + width / 2.0, y + height / 2.0);
        Bounds::new(centre - point(size.width / 2.0, size.height / 2.0), size)
    }

    /// Paints with what the clips leave.
    pub(crate) fn masked<R>(&mut self, paint: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let mask = self.mask.map(|bounds| ContentMask { bounds });
        let cx = &mut *self.cx;
        self.window
            .with_content_mask(mask, |window| paint(window, cx))
    }

    fn build(&self, mut builder: PathBuilder, path: &Path) -> Option<gpui_kit::Path> {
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

    /// A gradient of two colours as the window draws it over `bounds`; its
    /// ends, given on the screen, need not touch the bounds' corners.
    fn gradient(
        &self,
        path: &Path,
        (from, to): ((f32, f32), (f32, f32)),
        [first, last]: [(f32, Rgba); 2],
    ) -> Option<gpui_kit::Background> {
        // Only a line at right angles to its colours stays one.
        let [a, b, c, d, ..] = self.current.0;
        if (a * c + b * d).abs() > 1e-3 * (a * a + b * b)
            || (a.hypot(b) - c.hypot(d)).abs() > 1e-3 * a.hypot(b)
        {
            return None;
        }
        let bounds = path.transformed(self.current).bounds()?;
        let (from, to) = (
            self.current.apply(from.0, from.1),
            self.current.apply(to.0, to.1),
        );
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let square = dx * dx + dy * dy;
        let (width, height) = (bounds.width, bounds.height);
        if square < 1e-6 || width < 1e-3 || height < 1e-3 {
            return None;
        }
        // The window squeezes the direction by the bounds' shape, and runs
        // the colours over the longer side as far as it leans to it.
        let length = square.sqrt();
        let (ux, uy) = (dx / length, dy / length);
        let (raw_x, raw_y) = if width > height {
            (ux, uy * width / height)
        } else {
            (ux * height / width, uy)
        };
        let extent = if ux.abs() > uy.abs() { width } else { height };
        let angle = raw_y.atan2(raw_x).to_degrees() + 90.0;
        // Where along that run the ends of ours are.
        let (cx, cy) = bounds.center();
        let along = |at: f32| {
            let (x, y) = (from.0 + dx * at, from.1 + dy * at);
            ((x - cx) * ux + (y - cy) * uy) / extent + 0.5
        };
        Some(gpui_kit::linear_gradient(
            angle.rem_euclid(360.0),
            gpui_kit::linear_color_stop(hsla(first.1), along(first.0)),
            gpui_kit::linear_color_stop(hsla(last.1), along(last.0)),
        ))
    }

    /// Draws what covers `bounds` in the present coordinates through a
    /// picture. `look` is the same as long as it looks the same.
    fn through_picture(
        &mut self,
        bounds: Rect,
        look: &impl std::fmt::Debug,
        draw: impl FnOnce(&mut RasterCanvas),
    ) {
        let device = self.window.scale_factor() * self.scale;
        // Where it is among the screen's dots, to a quarter of one, so that
        // the picture is the same wherever scrolling puts it.
        let place = |canvas: &Self, at: f32, origin: Pixels| {
            let origin = f32::from(origin) * canvas.window.scale_factor();
            ((at * device + origin) * 4.0).round() / 4.0
        };
        let whole = bounds.transformed(self.current);
        let (left, top) = (
            place(self, whole.x, self.origin.x),
            place(self, whole.y, self.origin.y),
        );
        let (dot_x, dot_y) = (left.floor() - 1.0, top.floor() - 1.0);
        let wide = (left - dot_x + whole.width * device).ceil() + 1.0;
        let high = (top - dot_y + whole.height * device).ceil() + 1.0;
        if !(wide.is_finite() && high.is_finite() && wide < 1e6 && high < 1e6) {
            return;
        }
        let coarser = (MOST_ACROSS / wide.max(high)).min(1.0);
        let dots = (
            (wide * coarser).ceil().max(1.0) as u32,
            (high * coarser).ceil().max(1.0) as u32,
        );
        let inner = Affine::scale(coarser, coarser)
            .then(Affine::translate(left - dot_x, top - dot_y))
            .then(Affine::scale(device, device))
            .then(Affine::translate(-whole.x, -whole.y));
        let [a, b, c, d, e, f] = inner.then(self.current).0;
        let near = |value: f32| (value * 256.0).round() as i32;
        let clips: Vec<Path> = self
            .clips
            .iter()
            .map(|clip| clip.transformed(inner))
            .collect();
        let key = look_key(&(
            look,
            dots,
            [a, b, c, d].map(f32::to_bits),
            near(e),
            near(f),
            &clips,
        ));
        let bitmap = self.kept.made.bitmap(key, || {
            let mut canvas = RasterCanvas::new(dots.0, dots.1, Affine::translate(0.0, 0.0))?;
            for clip in &clips {
                canvas.push_clip(clip);
            }
            canvas.push_transform(Affine([a, b, c, d, e, f]));
            draw(&mut canvas);
            canvas.finish()
        });
        let Some(image) = bitmap.and_then(|bitmap| self.kept.image(&bitmap, self.window)) else {
            return;
        };
        let pixel = self.window.scale_factor();
        let at = Bounds::new(
            point(px(dot_x / pixel), px(dot_y / pixel)),
            size(
                px(dots.0 as f32 / coarser / pixel),
                px(dots.1 as f32 / coarser / pixel),
            ),
        );
        self.masked(|window, _| {
            let _ = window.paint_image(at, at, Default::default(), image, 0, false);
        });
    }

    /// Paints laid out text, which was laid out `(present scale)` times its
    /// size in points, with its box's top left corner at `(x, y)`.
    pub(crate) fn text_box(&mut self, text: &TextBox, x: f32, y: f32) {
        // The text was laid out at the size it shows: its lengths are in
        // the screen's pixels once multiplied by PX_PER_PT.
        let scale = (self.scale / PX_PER_PT).max(f32::EPSILON);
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
        self.masked(|window, cx| {
            for line in &text.lines {
                let baseline = origin.y + px_of(line.baseline);
                if let Some((marker_x, marker)) = &line.marker {
                    let at = point(
                        origin.x + px_of(*marker_x) + marker.x,
                        baseline - marker.baseline_shift - marker.ascent(),
                    );
                    let height = marker.ascent() + marker.descent();
                    let runs = &marker.runs;
                    paint_shaped(&marker.shaped, runs, at, height, turn.as_ref(), window, cx);
                }
                let left = origin.x + px_of(line.x);
                for fragment in &line.fragments {
                    let at = point(
                        left + fragment.x,
                        baseline - fragment.baseline_shift - fragment.ascent(),
                    );
                    let height = fragment.ascent() + fragment.descent();
                    let runs = &fragment.runs;
                    paint_shaped(
                        &fragment.shaped,
                        runs,
                        at,
                        height,
                        turn.as_ref(),
                        window,
                        cx,
                    );
                }
            }
        });
    }
}

/// Whether a path is a box whose sides are along the axes.
fn as_box(path: &Path) -> Option<Rect> {
    let corners: Vec<(f32, f32)> = path
        .segments
        .iter()
        .filter_map(|segment| match *segment {
            Segment::MoveTo(x, y) | Segment::LineTo(x, y) => Some(Some((x, y))),
            Segment::CubicTo(..) => Some(None),
            Segment::Close => None,
        })
        .collect::<Option<_>>()?;
    let bounds = path.bounds()?;
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    let on_corner = |(x, y): (f32, f32)| {
        (near(x, bounds.x) || near(x, bounds.right()))
            && (near(y, bounds.y) || near(y, bounds.bottom()))
    };
    let along = |a: (f32, f32), b: (f32, f32)| near(a.0, b.0) != near(a.1, b.1);
    let square = match corners.len() {
        4 => true,
        5 => near(corners[0].0, corners[4].0) && near(corners[0].1, corners[4].1),
        _ => false,
    };
    (square
        && corners.iter().all(|corner| on_corner(*corner))
        && (0..3).all(|i| along(corners[i], corners[i + 1]))
        && along(corners[3], corners[0]))
    .then_some(bounds)
}

impl Canvas for ScreenCanvas<'_> {
    fn density(&self) -> f32 {
        self.scale * self.window.scale_factor() * self.current.uniform_scale()
    }

    fn push_transform(&mut self, transform: Affine) {
        self.stack.push(Pushed::Transform(self.current));
        self.current = self.current.then(transform);
    }

    fn push_clip(&mut self, path: &Path) {
        let placed = path.transformed(self.current);
        match as_box(&placed) {
            Some(at) => {
                let corner = self.origin + point(px(at.x * self.scale), px(at.y * self.scale));
                let area = size(px(at.width * self.scale), px(at.height * self.scale));
                let bounds = Bounds::new(corner, area);
                self.stack.push(Pushed::Mask(self.mask));
                self.mask = Some(match self.mask {
                    Some(mask) => mask.intersect(&bounds),
                    None => bounds,
                });
            }
            None => {
                self.stack.push(Pushed::Clip);
                self.clips.push(placed);
            }
        }
    }

    fn pop(&mut self) {
        match self.stack.pop() {
            Some(Pushed::Transform(before)) => self.current = before,
            Some(Pushed::Mask(before)) => self.mask = before,
            Some(Pushed::Clip) => {
                self.clips.pop();
            }
            None => {}
        }
    }

    fn fill(&mut self, path: &Path, paint: &Paint) {
        let background = match paint {
            _ if !self.clips.is_empty() => None,
            Paint::Solid(color) => Some(hsla(*color).into()),
            Paint::Linear { from, to, stops } => match stops[..] {
                [first, last] => self.gradient(path, (*from, *to), [first, last]),
                _ => None,
            },
            _ => None,
        };
        match background {
            Some(background) => {
                if let Some(path) = self.build(PathBuilder::fill(), path) {
                    self.masked(|window, _| window.paint_path(path, background));
                }
            }
            None => {
                if let Some(bounds) = path.bounds() {
                    let look = (path, paint);
                    self.through_picture(bounds, &look, |canvas| canvas.fill(path, paint));
                }
            }
        }
    }

    fn letters(&mut self, outlines: &Path, paint: &Paint) {
        if let (Paint::Solid(color), true) = (paint, self.clips.is_empty()) {
            let mut builder = PathBuilder::fill();
            builder.style = PathStyle::Fill(FillOptions {
                fill_rule: FillRule::NonZero,
            });
            if let Some(path) = self.build(builder, outlines) {
                let color = hsla(*color);
                self.masked(|window, _| window.paint_path(path, color));
            }
        } else if let Some(bounds) = outlines.bounds() {
            let look = ("letters", outlines, paint);
            self.through_picture(bounds, &look, |canvas| canvas.letters(outlines, paint));
        }
    }

    fn stroke(&mut self, path: &Path, stroke: &Stroke, paint: &Paint) {
        // As thin as a pixel at the least, so that a hairline shows; its
        // dashes grow with it.
        let own = stroke.width * self.scale * self.current.uniform_scale();
        let width = own.max(1.0);
        let grow = width / stroke.width.max(1e-6);
        if let (Paint::Solid(color), true) = (paint, self.clips.is_empty()) {
            let (line_join, miter_limit) = match stroke.join {
                Join::Round => (gpui_kit::LineJoin::Round, 4.0),
                Join::Bevel => (gpui_kit::LineJoin::Bevel, 4.0),
                Join::Miter(limit) => (gpui_kit::LineJoin::Miter, limit.max(1.0)),
            };
            let mut builder = PathBuilder::stroke(px(width));
            builder.style = PathStyle::Stroke(StrokeOptions {
                line_width: width,
                line_cap: match stroke.cap {
                    Cap::Flat => gpui_kit::LineCap::Butt,
                    Cap::Square => gpui_kit::LineCap::Square,
                    Cap::Round => gpui_kit::LineCap::Round,
                },
                line_join,
                miter_limit,
            });
            if !stroke.dashes.is_empty() {
                let dashes: Vec<Pixels> = stroke.dashes.iter().map(|l| px(l * grow)).collect();
                builder = builder.dash_array(&dashes);
            }
            if let Some(path) = self.build(builder, path) {
                let color = hsla(*color);
                self.masked(|window, _| window.paint_path(path, color));
            }
            return;
        }
        let Some(bounds) = path.bounds() else {
            return;
        };
        let share = width / own.max(1e-6);
        let stroke = Stroke {
            width: stroke.width * share,
            dashes: stroke.dashes.iter().map(|l| l * share).collect(),
            ..stroke.clone()
        };
        let corner = match stroke.join {
            Join::Miter(limit) => limit.clamp(1.0, 10.0),
            _ => 1.0,
        };
        let reach = stroke.width / 2.0 * corner * 1.42;
        let look = (path, &stroke, paint);
        self.through_picture(bounds.grow(reach), &look, |canvas| {
            canvas.stroke(path, &stroke, paint)
        });
    }

    fn bitmap(&mut self, bitmap: &Arc<Bitmap>, at: Rect) {
        if !self.current.is_upright() || !self.clips.is_empty() {
            let place = Affine::translate(at.x, at.y).then(Affine::scale(
                at.width / bitmap.width() as f32,
                at.height / bitmap.height() as f32,
            ));
            let paint = Paint::Picture {
                bitmap: bitmap.clone(),
                place,
                tiled: false,
                smooth: true,
                alpha: 1.0,
            };
            self.fill(&Path::rect(at), &paint);
            return;
        }
        let grow = self.current.uniform_scale() * self.scale;
        let shown = Bounds::new(
            self.at(at.x, at.y),
            size(px(at.width * grow), px(at.height * grow)),
        );
        if let Some(image) = self.kept.image(bitmap, self.window) {
            self.masked(|window, _| {
                let _ = window.paint_image(shown, shown, Default::default(), image, 0, false);
            });
        }
    }

    fn text(&mut self, text: &str, font: &Font, color: Rgba, x: f32, y: f32) {
        let scale = self.scale / PX_PER_PT * self.current.uniform_scale();
        let text_system = self.window.text_system().clone();
        let laid = one_line(text, font, color, scale, self.fonts, &text_system);
        let Some(line) = laid.lines.first() else {
            return;
        };
        let up = line.baseline / scale.max(f32::EPSILON);
        self.text_box(&laid, x, y - up);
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

/// Paints a shaped piece of text with its top left at `at`, turned by
/// `turn` if it is given.
fn paint_shaped(
    shaped: &ShapedLine,
    runs: &[TextRun],
    at: Point<Pixels>,
    height: Pixels,
    turn: Option<&Turn>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(turn) = turn else {
        let _ = shaped.paint(at, height, TextAlign::Left, None, window, cx);
        return;
    };
    let decorated = runs
        .iter()
        .any(|run| run.underline.is_some() || run.strikethrough.is_some());
    if !decorated {
        let _ =
            shaped.paint_transformed(at, height, TextAlign::Left, None, turn.matrix, window, cx);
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
    let bare = window
        .text_system()
        .shape_line(shaped.text.clone(), shaped.font_size, &plain, None);
    let _ = bare.paint_transformed(at, height, TextAlign::Left, None, turn.matrix, window, cx);
    let baseline = at.y + shaped.ascent;
    let mut start = 0usize;
    for run in runs {
        let end = (start + run.len).min(shaped.text.len());
        let (from, to) = (shaped.x_for_index(start), shaped.x_for_index(end));
        if let Some(underline) = &run.underline {
            let thick = underline.thickness.max(px(1.0));
            let top = baseline + shaped.descent * 0.35;
            let color = underline.color.unwrap_or(run.color);
            paint_bar(at.x + from, at.x + to, top, thick, color, turn, window);
        }
        if let Some(strike) = &run.strikethrough {
            let thick = strike.thickness.max(px(1.0));
            let top = baseline - shaped.ascent * 0.3 - thick / 2.0;
            let color = strike.color.unwrap_or(run.color);
            paint_bar(at.x + from, at.x + to, top, thick, color, turn, window);
        }
        start = end;
    }
}

/// A bar from `left` to `right`, `thick` high from `top`, turned.
fn paint_bar(
    left: Pixels,
    right: Pixels,
    top: Pixels,
    thick: Pixels,
    color: Hsla,
    turn: &Turn,
    window: &mut Window,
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
        window.paint_path(path, color);
    }
}

pub(crate) fn hsla(color: Rgba) -> Hsla {
    let [r, g, b, a] = [color.r, color.g, color.b, color.a].map(u32::from);
    gpui_kit::rgba((r << 24) | (g << 16) | (b << 8) | a).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_upright_boxes_clip_as_boxes() {
        let rect = Rect::new(2.0, 3.0, 10.0, 5.0);
        let found = as_box(&Path::rect(rect)).unwrap();
        assert_eq!((found.x, found.y), (2.0, 3.0));
        assert_eq!((found.width, found.height), (10.0, 5.0));
        let turned = Path::rect(rect).transformed(Affine::rotate(90.0));
        assert!(as_box(&turned).is_some());
        assert!(as_box(&Path::rect(rect).transformed(Affine::rotate(30.0))).is_none());
        assert!(as_box(&Path::ellipse(5.0, 5.0, 4.0, 4.0)).is_none());
        assert!(as_box(&Path::polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0)])).is_none());
        // Crossed over itself, though all its corners are the box's.
        let crossed = Path::polygon(&[(0.0, 0.0), (4.0, 4.0), (4.0, 0.0), (0.0, 4.0)]);
        assert!(as_box(&crossed).is_none());
    }
}
