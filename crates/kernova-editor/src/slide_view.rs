//! Drawing a slide on the screen, as the PDF draws it
//! ([`crate::slide_draw`]): for a presentation window's slide and the
//! thumbnails in its slide pane.
//!
//! Shapes turn and mirror as their frames say. The screen cannot turn text
//! or pictures, so the text and pictures of a turned or mirrored shape are
//! drawn upright, around the same centre.

use crate::fonts::FontBook;
use crate::layout::PX_PER_PT;
use crate::slide_draw::{
    Affine, Canvas, Segment, ShapePath, SlidePainter, dash_pattern, emu, line_width,
};
use crate::text_box::TextBox;
use gpui_kit::{
    App, Bounds, ContentMask, Hsla, Image, PathBuilder, Pixels, Point, TextAlign, Window, fill,
    point, px, size,
};
use kernova_document::ImageFormat;
use kernova_slides::{Color, ImageId, Outline, Presentation};
use std::collections::HashMap;
use std::sync::Arc;

/// A presentation's pictures, ready for the screen: each made once, and
/// kept while the presentation keeps it, so that it is decoded once.
#[derive(Clone, Default)]
pub struct SlidePictures {
    images: HashMap<ImageId, Arc<Image>>,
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
        let px_of = |points: f32| px(points * PX_PER_PT);
        for line in &text.lines {
            let baseline = origin.y + px_of(line.baseline);
            if let Some((marker_x, marker)) = &line.marker {
                let height = marker.ascent() + marker.descent();
                let at = point(
                    origin.x + px_of(*marker_x) + marker.x,
                    baseline - marker.baseline_shift - marker.ascent(),
                );
                let _ =
                    marker
                        .shaped
                        .paint(at, height, TextAlign::Left, None, self.window, self.cx);
            }
            let left = origin.x + px_of(line.x);
            for fragment in &line.fragments {
                let height = fragment.ascent() + fragment.descent();
                let at = point(
                    left + fragment.x,
                    baseline - fragment.baseline_shift - fragment.ascent(),
                );
                let _ =
                    fragment
                        .shaped
                        .paint(at, height, TextAlign::Left, None, self.window, self.cx);
            }
        }
    }
}

fn hsla(color: Color) -> Hsla {
    crate::layout::to_hsla(color)
}
