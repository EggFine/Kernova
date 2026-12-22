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
use crate::text_box::TextBox;
use gpui_kit::{
    App, Bounds, ContentMask, Hsla, Image, PathBuilder, Pixels, Point, RenderImage, ShapedLine,
    TextAlign, TextRun, TransformationMatrix, Window, fill, point, px, size,
};
use kernova_document::ImageFormat;
use kernova_slides::{Color, Frame, ImageId, Outline, Presentation, ShapeId};
use std::cell::RefCell;
use std::collections::HashMap;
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
    paint_slide_moved(
        presentation,
        index,
        bounds,
        fonts,
        pictures,
        None,
        window,
        cx,
    );
}

/// [`paint_slide`], with the shapes in `moved` drawn in the frames it gives
/// them: where a drag has them before it is let go.
#[allow(clippy::too_many_arguments)]
pub fn paint_slide_moved(
    presentation: &Presentation,
    index: usize,
    bounds: Bounds<Pixels>,
    fonts: &FontBook,
    pictures: &SlidePictures,
    moved: Option<&HashMap<ShapeId, Frame>>,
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
        moved,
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
