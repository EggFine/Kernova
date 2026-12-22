//! Text for a [`RasterCanvas`](crate::raster::RasterCanvas) where there is
//! no window to shape it: the system's fonts, one glyph after another. The
//! `fonts` feature turns it on.

use crate::affine::Affine;
use crate::canvas::{Font, Fonts, TextSize};
use crate::letters::{Builder, FontFiles};
use crate::path::Path;
use crate::raster::Glyphs;
use fontdb::ID;
use ttf_parser::GlyphId;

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
#[derive(Default)]
pub struct SystemFonts;

/// A glyph of a line: its outline in points from the line's start.
struct Placed {
    face: ID,
    glyph: GlyphId,
    x: f32,
}

impl SystemFonts {
    fn lay_out(&self, text: &str, font: &Font) -> (Vec<Placed>, TextSize) {
        let files = FontFiles::system();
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
                let weight = if font.bold { 700 } else { 400 };
                let id = files.find(family, weight, font.italic)?.face;
                files
                    .with(id, |face| {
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
            let glyph = FontFiles::system().with(placed.face, |face| {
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
