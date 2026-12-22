//! Where shapes and charts are drawn: a window, a PDF page, a picture.

use crate::affine::Affine;
use crate::color::Rgba;
use crate::path::{Path, Rect};
use crate::style::PictureId;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A picture made of dots, ready to draw: rows from the top, each dot four
/// bytes, red, green, blue and alpha, the colours already times alpha.
#[derive(Clone, PartialEq)]
pub struct Bitmap {
    width: u32,
    height: u32,
    dots: Vec<u8>,
    id: u64,
    source: Option<PictureId>,
}

impl std::fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bitmap {} ({}x{})", self.id, self.width, self.height)
    }
}

impl Bitmap {
    /// From dots with the colours already times alpha; `None` when their
    /// count does not fit the size.
    pub fn new(width: u32, height: u32, dots: Vec<u8>) -> Option<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let count = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        (count > 0 && count == dots.len()).then(|| Bitmap {
            width,
            height,
            dots,
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            source: None,
        })
    }

    /// From dots whose colours are not yet times alpha, as pictures are
    /// decoded.
    pub fn from_straight(width: u32, height: u32, mut dots: Vec<u8>) -> Option<Self> {
        for dot in dots.as_chunks_mut::<4>().0 {
            let a = u16::from(dot[3]);
            for channel in &mut dot[..3] {
                *channel = ((u16::from(*channel) * a + 127) / 255) as u8;
            }
        }
        Bitmap::new(width, height, dots)
    }

    /// Says which of the document's pictures it is, so that a PDF can hold
    /// the picture's own file.
    pub fn of_picture(mut self, picture: PictureId) -> Self {
        self.source = Some(picture);
        self
    }

    /// Half as wide and high, each dot the four's average: for drawing it
    /// much smaller than it is.
    pub fn halved(&self) -> Bitmap {
        let (wide, high) = (self.width as usize, self.height as usize);
        let (width, height) = (wide.div_ceil(2), high.div_ceil(2));
        let mut dots = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            let rows = [y * 2, (y * 2 + 1).min(high - 1)].map(|row| row * wide);
            for x in 0..width {
                let columns = [x * 2, (x * 2 + 1).min(wide - 1)];
                for channel in 0..4 {
                    let sum: u32 = rows
                        .iter()
                        .flat_map(|row| columns.map(|column| (row + column) * 4 + channel))
                        .map(|at| u32::from(self.dots[at]))
                        .sum();
                    dots.push(((sum + 2) / 4) as u8);
                }
            }
        }
        Bitmap::new(width as u32, height as u32, dots).unwrap_or_else(|| self.clone())
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn dots(&self) -> &[u8] {
        &self.dots
    }

    /// Different for every bitmap made, for keeping what was uploaded.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn source(&self) -> Option<PictureId> {
        self.source
    }
}

/// What a path is filled or a line drawn with.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Solid(Rgba),
    /// Colours along a line; before its start and after its end the first
    /// and the last colour go on.
    Linear {
        from: (f32, f32),
        to: (f32, f32),
        stops: Vec<(f32, Rgba)>,
    },
    /// Colours outwards from a circle's middle to its edge, and the last
    /// one on beyond it.
    Radial {
        center: (f32, f32),
        radius: f32,
        stops: Vec<(f32, Rgba)>,
    },
    /// A picture, `place` putting its dots where they go.
    Picture {
        bitmap: Arc<Bitmap>,
        place: Affine,
        /// Side by side, rather than once.
        tiled: bool,
        /// Blended between dots, rather than each dot sharp.
        smooth: bool,
        alpha: f32,
    },
}

impl From<Rgba> for Paint {
    fn from(color: Rgba) -> Self {
        Paint::Solid(color)
    }
}

/// How a line is drawn along a path, in points.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub width: f32,
    pub cap: crate::style::Cap,
    pub join: crate::style::Join,
    /// Dashes and gaps in turn; empty for a solid line.
    pub dashes: Vec<f32>,
}

impl Stroke {
    /// A solid line with flat ends and round corners.
    pub fn new(width: f32) -> Self {
        Stroke {
            width,
            cap: crate::style::Cap::Flat,
            join: crate::style::Join::Round,
            dashes: Vec::new(),
        }
    }
}

/// A font to write with.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    /// The font for Latin letters and digits.
    pub family: String,
    /// The font for Chinese, Japanese and Korean.
    pub east_asian: String,
    /// In points.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
}

/// How much room a line of text takes, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextSize {
    pub width: f32,
    /// From the baseline up to the top of the line, and down to its foot.
    pub ascent: f32,
    pub descent: f32,
}

impl TextSize {
    pub fn height(&self) -> f32 {
        self.ascent + self.descent
    }
}

/// Measures text before it is drawn, as the canvas will draw it.
pub trait Fonts {
    fn measure(&self, text: &str, font: &Font) -> TextSize;
}

/// A surface to draw on. Lengths are in points, in the coordinates the
/// pushed transforms make, with y going down.
pub trait Canvas {
    /// How many dots a point has where the canvas shows now: how finely to
    /// make what can only be drawn as dots. For a PDF, fine enough to
    /// print.
    fn density(&self) -> f32;

    /// Draws in the coordinates `transform` makes of the present ones until
    /// the matching [`Canvas::pop`].
    fn push_transform(&mut self, transform: Affine);

    /// Draws only inside `path`, by the even-odd rule, until the matching
    /// [`Canvas::pop`].
    fn push_clip(&mut self, path: &Path);

    fn pop(&mut self);

    /// Fills a path, by the even-odd rule.
    fn fill(&mut self, path: &Path, paint: &Paint);

    /// Fills the outlines of letters, by the non-zero rule: the strokes of
    /// a letter may lie over each other.
    fn letters(&mut self, outlines: &Path, paint: &Paint);

    fn stroke(&mut self, path: &Path, stroke: &Stroke, paint: &Paint);

    /// Draws a picture stretched over a rectangle.
    fn bitmap(&mut self, bitmap: &Arc<Bitmap>, at: Rect) {
        let place = Affine::translate(at.x, at.y).then(Affine::scale(
            at.width / bitmap.width() as f32,
            at.height / bitmap.height() as f32,
        ));
        self.fill(
            &Path::rect(at),
            &Paint::Picture {
                bitmap: bitmap.clone(),
                place,
                tiled: false,
                smooth: true,
                alpha: 1.0,
            },
        );
    }

    /// Writes one line of text with its baseline starting at `(x, y)`.
    fn text(&mut self, text: &str, font: &Font, color: Rgba, x: f32, y: f32);
}
