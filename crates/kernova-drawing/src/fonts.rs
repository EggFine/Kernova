//! Text for a [`RasterCanvas`](crate::raster::RasterCanvas) where there is
//! no window to shape it: the system's fonts, one glyph after another. The
//! `fonts` feature turns it on.

use crate::affine::Affine;
use crate::canvas::{Font, Fonts, TextSize};
use crate::path::{Path, Segment};
use crate::raster::Glyphs;
use fontdb::{Database, Family, ID, Query, Style, Weight};
use std::collections::HashMap;
use std::sync::Mutex;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// What to write with when neither of a font's families is there, or has
/// the letter.
const FALLBACKS: [&str; 12] = [
    "Segoe UI",
    "Arial",
    "Helvetica",
    "Inter",
    "DejaVu Sans",
    "Microsoft YaHei",
    "DengXian",
    "SimSun",
    "Noto Sans CJK SC",
    "PingFang SC",
    "Source Han Sans SC",
    "WenQuanYi Zen Hei",
];

/// The fonts of the system.
pub struct SystemFonts {
    fonts: Database,
    /// The faces chosen for a family, bold and italic.
    chosen: Mutex<HashMap<(String, bool, bool), Option<ID>>>,
}

impl Default for SystemFonts {
    fn default() -> Self {
        let mut fonts = Database::new();
        fonts.load_system_fonts();
        SystemFonts {
            fonts,
            chosen: Mutex::default(),
        }
    }
}

/// A glyph of a line: its outline in points from the line's start.
struct Placed {
    face: ID,
    glyph: GlyphId,
    x: f32,
}

impl SystemFonts {
    fn face(&self, family: &str, font: &Font) -> Option<ID> {
        let key = (family.to_owned(), font.bold, font.italic);
        let mut chosen = self.chosen.lock().ok()?;
        *chosen.entry(key).or_insert_with(|| {
            self.fonts.query(&Query {
                families: &[Family::Name(family)],
                weight: if font.bold {
                    Weight::BOLD
                } else {
                    Weight::NORMAL
                },
                style: if font.italic {
                    Style::Italic
                } else {
                    Style::Normal
                },
                ..Query::default()
            })
        })
    }

    fn with<T>(&self, face: ID, read: impl FnOnce(&Face) -> T) -> Option<T> {
        self.fonts
            .with_face_data(face, |data, index| {
                Face::parse(data, index).ok().map(|face| read(&face))
            })
            .flatten()
    }

    fn lay_out(&self, text: &str, font: &Font) -> (Vec<Placed>, TextSize) {
        let mut size = TextSize::default();
        let mut glyphs = Vec::new();
        for letter in text.chars() {
            let (first, second) = if is_east_asian(letter) {
                (&font.east_asian, &font.family)
            } else {
                (&font.family, &font.east_asian)
            };
            let families = [first.as_str(), second.as_str()];
            let found = families.into_iter().chain(FALLBACKS).find_map(|family| {
                let id = self.face(family, font)?;
                self.with(id, |face| {
                    let glyph = face.glyph_index(letter)?;
                    let scale = font.size / f32::from(face.units_per_em().max(1));
                    Some((
                        id,
                        glyph,
                        f32::from(face.glyph_hor_advance(glyph).unwrap_or(0)) * scale,
                        f32::from(face.ascender()) * scale,
                        -f32::from(face.descender()) * scale,
                    ))
                })
                .flatten()
            });
            let Some((face, glyph, advance, ascent, descent)) = found else {
                size.width += font.size / 2.0;
                continue;
            };
            glyphs.push(Placed {
                face,
                glyph,
                x: size.width,
            });
            size.width += advance;
            size.ascent = size.ascent.max(ascent);
            size.descent = size.descent.max(descent);
        }
        if size.height() <= 0.0 {
            (size.ascent, size.descent) = (font.size * 0.9, font.size * 0.25);
        }
        (glyphs, size)
    }
}

fn is_east_asian(letter: char) -> bool {
    matches!(u32::from(letter),
        0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F
        | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

impl Fonts for SystemFonts {
    fn measure(&self, text: &str, font: &Font) -> TextSize {
        self.lay_out(text, font).1
    }
}

impl Glyphs for SystemFonts {
    fn outline(&self, text: &str, font: &Font) -> Path {
        let mut line = Path::new();
        for placed in self.lay_out(text, font).0 {
            let glyph = self.with(placed.face, |face| {
                let mut builder = Builder::default();
                face.outline_glyph(placed.glyph, &mut builder);
                let scale = font.size / f32::from(face.units_per_em().max(1));
                builder.path.transformed(
                    Affine::translate(placed.x, 0.0).then(Affine::scale(scale, -scale)),
                )
            });
            line.segments
                .extend(glyph.into_iter().flat_map(|path| path.segments));
        }
        line
    }
}

#[derive(Default)]
struct Builder {
    path: Path,
    at: (f32, f32),
}

impl OutlineBuilder for Builder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.segments.push(Segment::MoveTo(x, y));
        self.at = (x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.path.segments.push(Segment::LineTo(x, y));
        self.at = (x, y);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let toward = |from: f32, to: f32| from + (to - from) * 2.0 / 3.0;
        self.curve_to(
            toward(self.at.0, cx),
            toward(self.at.1, cy),
            toward(x, cx),
            toward(y, cy),
            x,
            y,
        );
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.path
            .segments
            .push(Segment::CubicTo(x1, y1, x2, y2, x, y));
        self.at = (x, y);
    }

    fn close(&mut self) {
        self.path.segments.push(Segment::Close);
    }
}
