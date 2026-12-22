//! Drawing on a PDF's page: [`PdfCanvas`] for shapes and charts, and
//! `PdfShapes` for shapes with their pictures and text.
//!
//! Paths, gradients and text stay what they are, sharp at any size;
//! patterns, blurred shadows and pictures are pictures in the PDF too.

use super::one_line;
use crate::fonts::FontBook;
use crate::pdf::{GlyphWriter, pdf_image};
use crate::shape_draw::{Images, ShapeCanvas};
use crate::text_box::{TextBox, draw_text_box};
use gpui_kit::WindowTextSystem;
use kernova_document::ImageId;
use kernova_drawing::canvas::{Bitmap, Canvas, Font, Paint, Stroke};
use kernova_drawing::style::{Cap, Join};
use kernova_drawing::{Affine, Path, Rect, Rgba, Segment, raster};
use krilla::geom::{PathBuilder, Size, Transform};
use krilla::image::Image;
use krilla::num::NormalizedF32;
use krilla::paint::{
    Fill, FillRule, LineCap, LineJoin, LinearGradient, RadialGradient, SpreadMethod, Stop,
    StrokeDash,
};
use krilla::surface::Surface;
use std::collections::HashMap;
use std::sync::Arc;

/// How finely pictures are made for a PDF: 300 dots an inch.
const DENSITY: f32 = 300.0 / 72.0;
/// A picture tiled more often than this is laid down as a larger tile.
const MOST_TILES: f32 = 4096.0;

/// What a PDF holds once for all its pages: the pictures in it.
#[derive(Default)]
pub struct PdfPictures {
    /// By the bitmap they are of, and how opaque they are.
    made: HashMap<(u64, u8), Option<Image>>,
}

/// A PDF's page to draw on, in the coordinates of its surface.
pub(crate) struct PdfCanvas<'a, 's, 'g> {
    pub(crate) surface: &'a mut Surface<'s>,
    pub(crate) glyphs: &'a mut GlyphWriter<'g>,
    pub(crate) pictures: &'a mut PdfPictures,
    pub(crate) fonts: &'a FontBook,
    pub(crate) text_system: &'a WindowTextSystem,
    /// How much larger than their points things are drawn, for how finely
    /// to make pictures: the pushed transforms' scales.
    scales: Vec<f32>,
}

impl PdfPictures {
    /// Has the PDF hold `image` where dots are drawn that it is the file
    /// of: smaller, and as sharp as it was.
    pub(crate) fn keep_file(&mut self, bitmap: &Bitmap, image: Image) {
        self.made.insert((bitmap.id(), 255), Some(image));
    }
}

impl<'a, 's, 'g> PdfCanvas<'a, 's, 'g> {
    pub(crate) fn new(
        surface: &'a mut Surface<'s>,
        glyphs: &'a mut GlyphWriter<'g>,
        pictures: &'a mut PdfPictures,
        fonts: &'a FontBook,
        text_system: &'a WindowTextSystem,
    ) -> Self {
        PdfCanvas {
            surface,
            glyphs,
            pictures,
            fonts,
            text_system,
            scales: vec![1.0],
        }
    }

    pub(crate) fn text_box(&mut self, text: &TextBox, x: f32, y: f32) {
        draw_text_box(self.glyphs, self.surface, text, x, y);
    }

    fn image(&mut self, bitmap: &Bitmap, alpha: f32) -> Option<Image> {
        let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        let make = || {
            // A PDF holds colours not times alpha.
            let mut dots = bitmap.dots().to_vec();
            for dot in dots.as_chunks_mut::<4>().0 {
                let a = u32::from(dot[3]);
                if a != 0 && a != 255 {
                    for channel in &mut dot[..3] {
                        *channel = ((u32::from(*channel) * 255 + a / 2) / a).min(255) as u8;
                    }
                }
                dot[3] = ((a * u32::from(alpha) + 127) / 255) as u8;
            }
            Some(Image::from_rgba8(dots, bitmap.width(), bitmap.height()))
        };
        self.pictures
            .made
            .entry((bitmap.id(), alpha))
            .or_insert_with(make)
            .clone()
    }

    fn fill_by(&mut self, path: &Path, paint: &Paint, rule: FillRule) {
        let Some(shape) = pdf_path(path) else {
            return;
        };
        match fill_of(paint) {
            Some(fill) => {
                self.surface.set_stroke(None);
                self.surface.set_fill(Some(Fill { rule, ..fill }));
                self.surface.draw_path(&shape);
                self.surface.set_fill(None);
            }
            None => {
                let Some(bounds) = path.bounds() else {
                    return;
                };
                self.surface.push_clip_path(&shape, &rule);
                self.lay(paint, bounds);
                self.surface.pop();
            }
        }
    }

    /// A picture's dots laid where a paint has them, over `bounds`.
    fn lay(&mut self, paint: &Paint, bounds: Rect) {
        let Paint::Picture {
            bitmap,
            place,
            tiled,
            smooth: _,
            alpha,
        } = paint
        else {
            return;
        };
        let (width, height) = (bitmap.width() as f32, bitmap.height() as f32);
        let mut tile = bitmap.clone();
        let mut tiles = vec![(0.0, 0.0)];
        let mut size = (width, height);
        if *tiled {
            let Some(back) = place.inverse() else {
                return;
            };
            let area = bounds.transformed(back);
            // Small tiles are laid as squares of many.
            let wanted = area.width * area.height / (width * height);
            let times = (wanted / MOST_TILES).sqrt().ceil().clamp(1.0, 64.0) as u32;
            let times = times.max((32.0 / width.max(height)).ceil() as u32);
            if times > 1 {
                match repeated(bitmap, times) {
                    Some(larger) => tile = Arc::new(larger),
                    None => return,
                }
                size = (width * times as f32, height * times as f32);
            }
            let first = |at: f32, step: f32| (at / step).floor() as i64;
            let columns = first(area.x, size.0)..=first(area.right(), size.0);
            let rows = first(area.y, size.1)..=first(area.bottom(), size.1);
            tiles = rows
                .flat_map(|row| columns.clone().map(move |column| (column, row)))
                .map(|(column, row)| (column as f32 * size.0, row as f32 * size.1))
                .take(4 * MOST_TILES as usize)
                .collect();
        }
        let (Some(image), Some(size)) = (self.image(&tile, *alpha), Size::from_wh(size.0, size.1))
        else {
            return;
        };
        self.surface.push_transform(&transform_of(*place));
        for (x, y) in tiles {
            self.surface
                .push_transform(&Transform::from_translate(x, y));
            self.surface.draw_image(image.clone(), size);
            self.surface.pop();
        }
        self.surface.pop();
    }
}

/// A picture `times` as wide and as high, of itself side by side.
fn repeated(bitmap: &Bitmap, times: u32) -> Option<Bitmap> {
    let row = bitmap.width() as usize * 4;
    let mut dots = Vec::with_capacity(bitmap.dots().len() * (times * times) as usize);
    for _ in 0..times {
        for line in bitmap.dots().chunks_exact(row) {
            for _ in 0..times {
                dots.extend_from_slice(line);
            }
        }
    }
    Bitmap::new(bitmap.width() * times, bitmap.height() * times, dots)
}

fn transform_of(Affine([a, b, c, d, e, f]): Affine) -> Transform {
    Transform::from_row(a, b, c, d, e, f)
}

fn normalized(share: f32) -> NormalizedF32 {
    NormalizedF32::new(share.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ONE)
}

fn color_of(color: Rgba) -> krilla::color::rgb::Color {
    krilla::color::rgb::Color::new(color.r, color.g, color.b)
}

/// A paint as a PDF's fill; `None` for a picture, which is laid down
/// instead.
fn fill_of(paint: &Paint) -> Option<Fill> {
    let stops = |stops: &[(f32, Rgba)]| -> Vec<Stop> {
        stops
            .iter()
            .map(|(at, color)| Stop {
                offset: normalized(*at),
                color: color_of(*color).into(),
                opacity: normalized(f32::from(color.a) / 255.0),
            })
            .collect()
    };
    let (paint, opacity) = match paint {
        Paint::Solid(color) => (
            color_of(*color).into(),
            normalized(f32::from(color.a) / 255.0),
        ),
        Paint::Linear {
            from,
            to,
            stops: colors,
        } => (
            LinearGradient {
                x1: from.0,
                y1: from.1,
                x2: to.0,
                y2: to.1,
                transform: Transform::identity(),
                spread_method: SpreadMethod::Pad,
                stops: stops(colors),
                anti_alias: false,
            }
            .into(),
            NormalizedF32::ONE,
        ),
        Paint::Radial {
            center,
            radius,
            stops: colors,
        } => (
            RadialGradient {
                cx: center.0,
                cy: center.1,
                cr: *radius,
                fx: center.0,
                fy: center.1,
                fr: 0.0,
                transform: Transform::identity(),
                spread_method: SpreadMethod::Pad,
                stops: stops(colors),
                anti_alias: false,
            }
            .into(),
            NormalizedF32::ONE,
        ),
        Paint::Picture { .. } => return None,
    };
    Some(Fill {
        paint,
        opacity,
        rule: FillRule::EvenOdd,
    })
}

/// A path as a PDF has it.
fn pdf_path(path: &Path) -> Option<krilla::geom::Path> {
    if !path.is_sound() {
        return None;
    }
    let mut builder = PathBuilder::new();
    for segment in &path.segments {
        match *segment {
            Segment::MoveTo(x, y) => builder.move_to(x, y),
            Segment::LineTo(x, y) => builder.line_to(x, y),
            Segment::CubicTo(x1, y1, x2, y2, x, y) => builder.cubic_to(x1, y1, x2, y2, x, y),
            Segment::Close => builder.close(),
        }
    }
    builder.finish()
}

impl Canvas for PdfCanvas<'_, '_, '_> {
    fn density(&self) -> f32 {
        self.scales.last().copied().unwrap_or(1.0) * DENSITY
    }

    fn push_transform(&mut self, transform: Affine) {
        self.surface.push_transform(&transform_of(transform));
        let scale = self.scales.last().copied().unwrap_or(1.0);
        self.scales.push(scale * transform.uniform_scale());
    }

    fn push_clip(&mut self, path: &Path) {
        let nothing = || {
            let mut builder = PathBuilder::new();
            builder.move_to(0.0, 0.0);
            builder.line_to(0.0, 0.0001);
            builder.line_to(0.0001, 0.0);
            builder.close();
            builder.finish()
        };
        let path = pdf_path(path).or_else(nothing);
        if let Some(path) = path {
            self.surface.push_clip_path(&path, &FillRule::EvenOdd);
        }
        let scale = self.scales.last().copied().unwrap_or(1.0);
        self.scales.push(scale);
    }

    fn pop(&mut self) {
        if self.scales.len() > 1 {
            self.scales.pop();
            self.surface.pop();
        }
    }

    fn fill(&mut self, path: &Path, paint: &Paint) {
        self.fill_by(path, paint, FillRule::EvenOdd);
    }

    fn letters(&mut self, outlines: &Path, paint: &Paint) {
        self.fill_by(outlines, paint, FillRule::NonZero);
    }

    fn stroke(&mut self, path: &Path, stroke: &Stroke, paint: &Paint) {
        if let Paint::Picture { .. } = paint {
            // Laid down inside the line's own outline.
            let outline = raster::stroked(path, stroke, self.density());
            let Some((outline, bounds)) =
                outline.and_then(|path| Some((pdf_path(&path)?, path.bounds()?)))
            else {
                return;
            };
            self.surface.push_clip_path(&outline, &FillRule::NonZero);
            self.lay(paint, bounds);
            self.surface.pop();
            return;
        }
        let (Some(path), Some(fill)) = (pdf_path(path), fill_of(paint)) else {
            return;
        };
        let (line_join, miter_limit) = match stroke.join {
            Join::Round => (LineJoin::Round, 4.0),
            Join::Bevel => (LineJoin::Bevel, 4.0),
            Join::Miter(limit) => (LineJoin::Miter, limit.max(1.0)),
        };
        self.surface.set_fill(None);
        self.surface.set_stroke(Some(krilla::paint::Stroke {
            paint: fill.paint,
            opacity: fill.opacity,
            width: stroke.width,
            miter_limit,
            line_cap: match stroke.cap {
                Cap::Flat => LineCap::Butt,
                Cap::Square => LineCap::Square,
                Cap::Round => LineCap::Round,
            },
            line_join,
            dash: (!stroke.dashes.is_empty()).then(|| StrokeDash {
                array: stroke.dashes.clone(),
                offset: 0.0,
            }),
        }));
        self.surface.draw_path(&path);
        self.surface.set_stroke(None);
    }

    fn text(&mut self, text: &str, font: &Font, color: Rgba, x: f32, y: f32) {
        let laid = one_line(text, font, color, 1.0, self.fonts, self.text_system);
        if let Some(line) = laid.lines.first() {
            self.text_box(&laid, x, y - line.baseline);
        }
    }
}

/// The pictures of a file as a PDF holds them, each made once for the whole
/// PDF, and the dots of those that fill shapes.
#[derive(Default)]
pub(crate) struct PdfImages {
    images: HashMap<ImageId, Option<Image>>,
    dots: HashMap<ImageId, Option<Arc<Bitmap>>>,
}

/// A PDF page to draw shapes on, with their pictures and text.
pub(crate) struct PdfShapes<'a, 's, 'g> {
    pub(crate) canvas: PdfCanvas<'a, 's, 'g>,
    pub(crate) made: &'a mut PdfImages,
    /// The pictures of the file.
    pub(crate) images: &'a Images,
}

impl PdfShapes<'_, '_, '_> {
    /// A picture's file as the PDF holds it.
    fn image(&mut self, image: ImageId) -> Option<Image> {
        let make = || self.images.get(&image).and_then(pdf_image);
        self.made.images.entry(image).or_insert_with(make).clone()
    }
}

impl ShapeCanvas for PdfShapes<'_, '_, '_> {
    fn canvas(&mut self) -> &mut dyn Canvas {
        &mut self.canvas
    }

    fn picture(&mut self, image: ImageId, shown: (f32, f32), whole: Rect, clipped: bool) {
        let image = self.image(image);
        let (Some(image), Some(size)) = (image, Size::from_wh(whole.width, whole.height)) else {
            return;
        };
        if clipped {
            let shown = Rect::new(0.0, 0.0, shown.0, shown.1);
            self.canvas.push_clip(&Path::rect(shown));
        }
        let surface = &mut *self.canvas.surface;
        surface.push_transform(&Transform::from_translate(whole.x, whole.y));
        surface.draw_image(image, size);
        surface.pop();
        if clipped {
            self.canvas.pop();
        }
    }

    fn dots(&mut self, image: ImageId) -> Option<Arc<Bitmap>> {
        if let Some(read) = self.made.dots.get(&image) {
            return read.clone();
        }
        let read = self.images.get(&image).and_then(|data| {
            let dots = image::load_from_memory(&data.bytes).ok()?.to_rgba8();
            let (width, height) = dots.dimensions();
            Bitmap::from_straight(width, height, dots.into_raw()).map(Arc::new)
        });
        if let (Some(bitmap), Some(file)) = (&read, self.image(image)) {
            self.canvas.pictures.keep_file(bitmap, file);
        }
        self.made.dots.insert(image, read.clone());
        read
    }

    fn text(&mut self, text: &TextBox, x: f32, y: f32) {
        self.canvas.text_box(text, x, y);
    }
}
