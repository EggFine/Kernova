//! Drawing into a picture in memory, for effects, thumbnails and tests.

use crate::affine::Affine;
use crate::canvas::{Bitmap, Canvas, Font, Paint, Stroke};
use crate::color::Rgba;
use crate::path::{Path, Segment};
use crate::style::{Cap, Join};
use std::sync::Arc;
use tiny_skia as sk;

/// The most dots a picture made here may have.
pub const MOST_DOTS: u32 = 64_000_000;

/// Draws lines of text for a [`RasterCanvas`]: each as a path to fill.
pub trait Glyphs {
    /// The outlines of `text` with its baseline starting at the origin, in
    /// points.
    fn outline(&self, text: &str, font: &Font) -> Path;
}

/// A picture to draw on.
pub struct RasterCanvas<'a> {
    pixmap: sk::Pixmap,
    /// The transforms in force, the whole one last.
    transforms: Vec<Affine>,
    clips: Vec<Option<sk::Mask>>,
    /// What each push was, to pop it: a transform or a clip.
    pushed: Vec<bool>,
    glyphs: Option<&'a dyn Glyphs>,
    /// Letters as windows write them; see [`RasterCanvas::as_on_screen`].
    on_screen: bool,
}

impl<'a> RasterCanvas<'a> {
    /// A clear picture `width` by `height` dots large, drawn on through
    /// `place`, which takes points to dots; `None` for one that is empty or
    /// too large.
    pub fn new(width: u32, height: u32, place: Affine) -> Option<Self> {
        if width.checked_mul(height)? > MOST_DOTS {
            return None;
        }
        Some(RasterCanvas {
            pixmap: sk::Pixmap::new(width, height)?,
            transforms: vec![place],
            clips: vec![None],
            pushed: Vec::new(),
            glyphs: None,
            on_screen: false,
        })
    }

    /// Writes letters with the stronger edges windows give them, so that a
    /// picture of a window's text can take its place unnoticed.
    pub fn as_on_screen(mut self) -> Self {
        self.on_screen = true;
        self
    }

    /// Writes text with `glyphs`; without them, text is left out.
    pub fn with_glyphs(mut self, glyphs: &'a dyn Glyphs) -> Self {
        self.glyphs = Some(glyphs);
        self
    }

    /// Paints the whole picture in one colour.
    pub fn clear(&mut self, color: Rgba) {
        self.pixmap
            .fill(sk::Color::from_rgba8(color.r, color.g, color.b, color.a));
    }

    pub fn finish(self) -> Option<Bitmap> {
        let (width, height) = (self.pixmap.width(), self.pixmap.height());
        Bitmap::new(width, height, self.pixmap.take())
    }

    fn transform(&self) -> Affine {
        self.transforms.last().copied().unwrap_or_default()
    }

    /// `None` when they are better drawn plainly.
    fn letters_on_screen(&mut self, outlines: &Path, color: Rgba) -> Option<()> {
        let placed = outlines.transformed(self.transform());
        let bounds = placed.bounds()?;
        let (left, top) = (bounds.x.floor() - 1.0, bounds.y.floor() - 1.0);
        let (wide, high) = (bounds.right() - left + 2.0, bounds.bottom() - top + 2.0);
        let most = (self.pixmap.width() + self.pixmap.height()) as f32 * 2.0;
        if !(wide < most && high < most && left.abs() < 1e6 && top.abs() < 1e6) {
            return None;
        }
        // How much of each dot the letters cover, and then how strong that
        // is to look.
        let mut mask = sk::Mask::new(wide.ceil() as u32, high.ceil() as u32)?;
        let path = skia_path(&placed)?;
        let into = sk::Transform::from_translate(-left, -top);
        mask.fill_path(&path, sk::FillRule::Winding, true, into);
        let strengths = strengths(color);
        let mut letters = sk::Pixmap::new(mask.width(), mask.height())?;
        for (dot, covered) in letters.pixels_mut().iter_mut().zip(mask.data()) {
            if *covered > 0 {
                let alpha = f32::from(color.a) * strengths[usize::from(*covered)];
                *dot = sk::ColorU8::from_rgba(color.r, color.g, color.b, alpha.round() as u8)
                    .premultiply();
            }
        }
        self.pixmap.draw_pixmap(
            left as i32,
            top as i32,
            letters.as_ref(),
            &sk::PixmapPaint::default(),
            sk::Transform::identity(),
            self.clips.last().and_then(Option::as_ref),
        );
        Some(())
    }

    fn fill_by(&mut self, path: &Path, paint: &Paint, rule: sk::FillRule) {
        let finer = smaller(paint, self.density());
        let paint = finer.as_ref().unwrap_or(paint);
        let (Some(path), Some(paint)) = (skia_path(path), self.paint(paint)) else {
            return;
        };
        let transform = skia_transform(self.transform());
        if !touches(&path, transform, 1.0, &self.pixmap) {
            return;
        }
        let clip = self.clips.last().and_then(Option::as_ref);
        self.pixmap.fill_path(&path, &paint, rule, transform, clip);
    }

    fn paint<'p>(&self, paint: &'p Paint) -> Option<sk::Paint<'p>> {
        let shader = match paint {
            Paint::Solid(color) => sk::Shader::SolidColor(skia_color(*color)),
            Paint::Linear { from, to, stops } => sk::LinearGradient::new(
                sk::Point::from_xy(from.0, from.1),
                sk::Point::from_xy(to.0, to.1),
                skia_stops(stops),
                sk::SpreadMode::Pad,
                sk::Transform::identity(),
            )
            .or_else(|| Some(sk::Shader::SolidColor(skia_color(stops.last()?.1))))?,
            Paint::Radial {
                center,
                radius,
                stops,
            } => {
                let center = sk::Point::from_xy(center.0, center.1);
                sk::RadialGradient::new(
                    center,
                    0.0,
                    center,
                    radius.max(1e-3),
                    skia_stops(stops),
                    sk::SpreadMode::Pad,
                    sk::Transform::identity(),
                )
                .or_else(|| Some(sk::Shader::SolidColor(skia_color(stops.last()?.1))))?
            }
            Paint::Picture {
                bitmap,
                place,
                tiled,
                smooth,
                alpha,
            } => {
                let pixmap =
                    sk::PixmapRef::from_bytes(bitmap.dots(), bitmap.width(), bitmap.height())?;
                sk::Pattern::new(
                    pixmap,
                    if *tiled {
                        sk::SpreadMode::Repeat
                    } else {
                        sk::SpreadMode::Pad
                    },
                    if *smooth {
                        sk::FilterQuality::Bilinear
                    } else {
                        sk::FilterQuality::Nearest
                    },
                    alpha.clamp(0.0, 1.0),
                    skia_transform(*place),
                )
            }
        };
        Some(sk::Paint {
            shader,
            anti_alias: true,
            ..sk::Paint::default()
        })
    }
}

/// A picture drawn less than half as large as it is, halved until it is
/// not, or dots between those drawn would be lost; `None` for any other
/// paint. `scale` is how many dots a unit of the paint's coordinates has.
fn smaller(paint: &Paint, scale: f32) -> Option<Paint> {
    let Paint::Picture {
        bitmap,
        place,
        tiled,
        smooth: true,
        alpha,
    } = paint
    else {
        return None;
    };
    let mut place = *place;
    let mut halved: Option<Bitmap> = None;
    while place.uniform_scale() * scale < 0.5 {
        let from = halved.as_ref().unwrap_or(bitmap);
        // Halves of odd sizes would not repeat where they should.
        let odd = !(from.width() | from.height()).is_multiple_of(2);
        if from.width().min(from.height()) < 2 || *tiled && odd {
            break;
        }
        halved = Some(from.halved());
        place = place.then(Affine::scale(2.0, 2.0));
    }
    Some(Paint::Picture {
        bitmap: Arc::new(halved?),
        place,
        tiled: *tiled,
        smooth: true,
        alpha: *alpha,
    })
}

/// The outline of a line drawn along a path, to clip or fill by the
/// non-zero rule; `scale` is how many dots a point has.
pub fn stroked(path: &Path, stroke: &Stroke, scale: f32) -> Option<Path> {
    let line = skia_stroke(stroke);
    let path = skia_path(path)?;
    let dashed = match &line.dash {
        Some(dash) => path.dash(dash, scale)?,
        None => path,
    };
    let outline = dashed.stroke(&line, scale)?;
    let mut segments = Vec::new();
    let mut at = sk::Point::zero();
    for segment in outline.segments() {
        match segment {
            sk::PathSegment::MoveTo(p) => {
                segments.push(Segment::MoveTo(p.x, p.y));
                at = p;
            }
            sk::PathSegment::LineTo(p) => {
                segments.push(Segment::LineTo(p.x, p.y));
                at = p;
            }
            sk::PathSegment::QuadTo(q, p) => {
                let toward = |a: f32, b: f32| a + (b - a) * 2.0 / 3.0;
                segments.push(Segment::CubicTo(
                    toward(at.x, q.x),
                    toward(at.y, q.y),
                    toward(p.x, q.x),
                    toward(p.y, q.y),
                    p.x,
                    p.y,
                ));
                at = p;
            }
            sk::PathSegment::CubicTo(a, b, p) => {
                segments.push(Segment::CubicTo(a.x, a.y, b.x, b.y, p.x, p.y));
                at = p;
            }
            sk::PathSegment::Close => segments.push(Segment::Close),
        }
    }
    Some(Path { segments })
}

fn skia_stroke(stroke: &Stroke) -> sk::Stroke {
    let (line_join, miter_limit) = match stroke.join {
        Join::Round => (sk::LineJoin::Round, 4.0),
        Join::Bevel => (sk::LineJoin::Bevel, 4.0),
        Join::Miter(limit) => (sk::LineJoin::Miter, limit.max(1.0)),
    };
    sk::Stroke {
        width: stroke.width,
        miter_limit,
        line_cap: match stroke.cap {
            Cap::Flat => sk::LineCap::Butt,
            Cap::Square => sk::LineCap::Square,
            Cap::Round => sk::LineCap::Round,
        },
        line_join,
        dash: (!stroke.dashes.is_empty())
            .then(|| sk::StrokeDash::new(stroke.dashes.clone(), 0.0))
            .flatten(),
    }
}

/// How opaque a dot is that letters of a colour cover by so many 255ths:
/// what GPUI's windows do, after Windows Terminal, for a gamma of 1.8 and
/// a contrast of 1.
fn strengths(color: Rgba) -> [f32; 256] {
    const RATIOS: [f32; 4] = [0.148_054, -0.894_594, 1.475_914, -0.324_668];
    let [r, g, b] = [color.r, color.g, color.b].map(|channel| f32::from(channel) / 255.0);
    let brightness = 0.30 * r + 0.59 * g + 0.11 * b;
    let contrast = (4.0 * (0.75 - brightness)).clamp(0.0, 1.0);
    let slope = RATIOS[0] * brightness + RATIOS[1];
    let base = RATIOS[2] * brightness + RATIOS[3];
    std::array::from_fn(|covered| {
        let a = covered as f32 / 255.0;
        let a = a * (contrast + 1.0) / (a * contrast + 1.0);
        (a + a * (1.0 - a) * (slope * a + base)).clamp(0.0, 1.0)
    })
}

/// The bitmap in a PNG file.
pub fn read_png(file: &[u8]) -> Option<Bitmap> {
    let pixmap = sk::Pixmap::decode_png(file).ok()?;
    Bitmap::new(pixmap.width(), pixmap.height(), pixmap.take())
}

/// The bitmap as a PNG file.
pub fn png(bitmap: &Bitmap) -> Option<Vec<u8>> {
    sk::PixmapRef::from_bytes(bitmap.dots(), bitmap.width(), bitmap.height())?
        .encode_png()
        .ok()
}

fn skia_color(color: Rgba) -> sk::Color {
    sk::Color::from_rgba8(color.r, color.g, color.b, color.a)
}

fn skia_stops(stops: &[(f32, Rgba)]) -> Vec<sk::GradientStop> {
    stops
        .iter()
        .map(|(at, color)| sk::GradientStop::new(*at, skia_color(*color)))
        .collect()
}

fn skia_transform(Affine([a, b, c, d, e, f]): Affine) -> sk::Transform {
    sk::Transform::from_row(a, b, c, d, e, f)
}

/// Whether a transformed path can touch a picture this large. What is far
/// outside is not only of no use: dots are counted in 32 bits.
fn touches(path: &sk::Path, transform: sk::Transform, reach: f32, pixmap: &sk::Pixmap) -> bool {
    let Some(at) = path.bounds().transform(transform) else {
        return false;
    };
    at.right() + reach >= 0.0
        && at.bottom() + reach >= 0.0
        && at.left() - reach <= pixmap.width() as f32
        && at.top() - reach <= pixmap.height() as f32
}

pub(crate) fn skia_path(path: &Path) -> Option<sk::Path> {
    if !path.is_sound() {
        return None;
    }
    let mut builder = sk::PathBuilder::new();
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

impl Canvas for RasterCanvas<'_> {
    fn density(&self) -> f32 {
        self.transform().uniform_scale()
    }

    fn push_transform(&mut self, transform: Affine) {
        self.transforms.push(self.transform().then(transform));
        self.pushed.push(true);
    }

    fn push_clip(&mut self, path: &Path) {
        let transform = skia_transform(self.transform());
        let mut mask = match self.clips.last() {
            Some(Some(mask)) => Some(mask.clone()),
            _ => None,
        };
        let path = skia_path(path);
        match (&mut mask, &path) {
            (Some(mask), Some(path)) => {
                mask.intersect_path(path, sk::FillRule::EvenOdd, true, transform);
            }
            _ => {
                // A path of nothing lets nothing through.
                mask = sk::Mask::new(self.pixmap.width(), self.pixmap.height());
                if let (Some(mask), Some(path)) = (&mut mask, &path) {
                    mask.fill_path(path, sk::FillRule::EvenOdd, true, transform);
                }
            }
        }
        self.clips.push(mask);
        self.pushed.push(false);
    }

    fn pop(&mut self) {
        match self.pushed.pop() {
            Some(true) => {
                self.transforms.pop();
            }
            Some(false) => {
                self.clips.pop();
            }
            None => {}
        }
    }

    fn fill(&mut self, path: &Path, paint: &Paint) {
        self.fill_by(path, paint, sk::FillRule::EvenOdd);
    }

    fn letters(&mut self, outlines: &Path, paint: &Paint) {
        if let (true, Paint::Solid(color)) = (self.on_screen, paint)
            && self.letters_on_screen(outlines, *color).is_some()
        {
            return;
        }
        self.fill_by(outlines, paint, sk::FillRule::Winding);
    }

    fn stroke(&mut self, path: &Path, stroke: &Stroke, paint: &Paint) {
        let finer = smaller(paint, self.density());
        let paint = finer.as_ref().unwrap_or(paint);
        let (Some(path), Some(paint)) = (skia_path(path), self.paint(paint)) else {
            return;
        };
        let line = skia_stroke(stroke);
        let transform = skia_transform(self.transform());
        let reach = line.width * line.miter_limit * self.density() + 1.0;
        if !touches(&path, transform, reach, &self.pixmap) {
            return;
        }
        self.pixmap.stroke_path(
            &path,
            &paint,
            &line,
            transform,
            self.clips.last().and_then(Option::as_ref),
        );
    }

    fn text(&mut self, text: &str, font: &Font, color: Rgba, x: f32, y: f32) {
        let Some(glyphs) = self.glyphs else {
            return;
        };
        let place = Affine::translate(x, y);
        let outlines = glyphs.outline(text, font).transformed(place);
        self.letters(&outlines, &color.into());
    }
}
