//! Reading the glyphs of each page, with their places, through `hayro`.

use crate::layout::Glyph;
use crate::{MAX_CHARS, MAX_DECODED_SIZE, MAX_PAGES, MAX_STREAM_SIZE, PdfError};
use hayro_interpret::font::Glyph as PdfGlyph;
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::hayro_syntax::object::{Name, Object};
use hayro_interpret::hayro_syntax::{DecryptionError, Filter, LoadPdfError, Pdf};
use hayro_interpret::kurbo::{Affine, Point, Rect, Vec2};
use hayro_interpret::util::TransformExt;
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use std::io::Read;

/// What was read from a PDF, before it is put together into paragraphs.
pub(crate) struct Extracted {
    pub meta: kernova_document::Metadata,
    /// The glyphs of each page read, in the order they are drawn.
    pub pages: Vec<Vec<Glyph>>,
    /// The first page's width and height, in points.
    pub page_size: Option<(f32, f32)>,
    /// How many pages the file has, read or not.
    pub page_count: usize,
    /// How many pictures the pages draw.
    pub images: usize,
    /// Glyphs whose font says nothing of the text they stand for.
    pub unmapped: usize,
    /// Whether text was left out for [`MAX_CHARS`].
    pub truncated: bool,
    /// Whether some text is written top to bottom.
    pub vertical: bool,
}

/// Opens a PDF and reads the glyphs of its pages.
pub(crate) fn read(bytes: &[u8]) -> Result<Extracted, PdfError> {
    let pdf = Pdf::new(bytes.to_vec()).map_err(|error| match error {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => PdfError::Encrypted,
        LoadPdfError::Decryption(DecryptionError::UnsupportedAlgorithm) => {
            PdfError::UnsupportedEncryption
        }
        LoadPdfError::Decryption(DecryptionError::InvalidEncryption) | LoadPdfError::Invalid => {
            PdfError::Invalid
        }
    })?;
    check_streams(&pdf)?;

    let info = pdf.metadata();
    let decode = |field: &Option<Box<[u8]>>| {
        field
            .as_deref()
            .map(crate::text::decode_text_string)
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    };
    let meta = kernova_document::Metadata {
        title: decode(&info.title),
        author: decode(&info.author),
        subject: decode(&info.subject),
        keywords: decode(&info.keywords),
        description: None,
    };

    let pages = pdf.pages();
    let settings = InterpreterSettings::default();
    let cache = InterpreterCache::new();
    let mut device = TextDevice {
        glyphs: Vec::new(),
        chars_left: MAX_CHARS,
        images: 0,
        unmapped: 0,
        truncated: false,
        vertical: false,
    };
    let mut read = Vec::with_capacity(pages.len().min(MAX_PAGES));
    let page_size = pages.first().map(|page| page.render_dimensions());
    for page in pages.iter().take(MAX_PAGES) {
        let (width, height) = page.render_dimensions();
        // Points from the page's top left corner, y going down, with the
        // page's rotation applied.
        let transform = page.initial_transform(true).to_kurbo();
        let mut context = Context::new(
            transform,
            Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
            &cache,
            page.xref(),
            settings.clone(),
        );
        interpret_page(page, &mut context, &mut device);
        read.push(std::mem::take(&mut device.glyphs));
    }
    Ok(Extracted {
        meta,
        pages: read,
        page_size,
        page_count: pages.len(),
        images: device.images,
        unmapped: device.unmapped,
        truncated: device.truncated,
        vertical: device.vertical,
    })
}

/// Refuses a file whose compressed streams, other than pictures (which are
/// never decoded here), would decode to more than Kernova reads: the parser
/// decodes a stream whole, and a small file can hold gigabytes that way.
fn check_streams(pdf: &Pdf) -> Result<(), PdfError> {
    let mut total = 0usize;
    for object in pdf.objects() {
        let Object::Stream(stream) = object else {
            continue;
        };
        let is_image = stream
            .dict()
            .get::<Name<'_>>(b"Subtype")
            .is_some_and(|subtype| &*subtype == b"Image");
        if is_image || stream.filters().first() != Some(&Filter::FlateDecode) {
            continue;
        }
        let size = inflated_size(&stream.raw_data(), MAX_STREAM_SIZE + 1);
        if size > MAX_STREAM_SIZE {
            return Err(PdfError::TooLarge(format!(
                "其中一部分解压后超过 {} MB。",
                MAX_STREAM_SIZE / (1024 * 1024)
            )));
        }
        total += size;
        if total > MAX_DECODED_SIZE {
            return Err(PdfError::TooLarge(format!(
                "解压后的内容超过 {} MB。",
                MAX_DECODED_SIZE / (1024 * 1024)
            )));
        }
    }
    Ok(())
}

/// How many bytes zlib data inflates to, counting no further than `limit`
/// and keeping none of them. Data that breaks off counts what came before.
fn inflated_size(data: &[u8], limit: usize) -> usize {
    let mut decoder = flate2::read::ZlibDecoder::new(data);
    let mut buffer = [0u8; 64 * 1024];
    let mut size = 0;
    while size < limit {
        match decoder.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => size += read,
        }
    }
    size
}

/// A device that keeps the glyphs drawn and their text, and counts the
/// pictures.
struct TextDevice {
    glyphs: Vec<Glyph>,
    chars_left: usize,
    images: usize,
    unmapped: usize,
    truncated: bool,
    vertical: bool,
}

/// Glyph advances are in thousandths of the text size.
const UNITS: f64 = 1000.0;

impl<'a> Device<'a> for TextDevice {
    fn draw_path(&mut self, _: &hayro_interpret::kurbo::BezPath, _: DrawProps<'a>, _: &DrawMode) {}

    fn push_clip_path(&mut self, _: &ClipPath) {}

    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }

    fn draw_glyph_run(
        &mut self,
        run: &hayro_interpret::font::GlyphRun<'_, 'a>,
        props: DrawProps<'a>,
        draw_mode: &DrawMode,
    ) {
        // Text both filled and stroked comes twice; the fill is kept.
        if matches!(draw_mode, DrawMode::Stroke(_))
            && self
                .glyphs
                .last()
                .is_some_and(|last| last.run_key == run_key(run, props.transform))
        {
            return;
        }
        let vertical = run.writing_mode() == WritingMode::Vertical;
        self.vertical |= vertical;
        let key = run_key(run, props.transform);
        for glyph in run.glyphs() {
            if self.chars_left == 0 {
                self.truncated = true;
                return;
            }
            let text = match glyph.as_unicode() {
                Some(BfString::Char(ch)) => ch.to_string(),
                Some(BfString::String(text)) => text,
                None => {
                    self.unmapped += 1;
                    continue;
                }
            };
            // Control characters and private-use code points carry no
            // text a document can show; ligatures are their letters.
            let text: String = text
                .chars()
                .filter(|ch| !ch.is_control() && !is_private_use(*ch))
                .flat_map(|ch| match ch {
                    '\u{fb00}' => "ff".chars().collect::<Vec<_>>(),
                    '\u{fb01}' => "fi".chars().collect(),
                    '\u{fb02}' => "fl".chars().collect(),
                    '\u{fb03}' => "ffi".chars().collect(),
                    '\u{fb04}' => "ffl".chars().collect(),
                    '\u{fb05}' | '\u{fb06}' => "st".chars().collect(),
                    ch => vec![ch],
                })
                .collect();
            if text.is_empty() {
                continue;
            }
            let transform = props.transform * glyph.transform();
            // Vertical text moves down by a whole em, as fonts' default
            // vertical metrics say.
            let advance = if vertical {
                Some(UNITS as f32)
            } else {
                match &**glyph {
                    PdfGlyph::Outline(outline) => outline.advance_width(),
                    PdfGlyph::Type3(type3) => type3.advance_width(),
                }
            }
            .map(f64::from)
            .filter(|advance| advance.is_finite() && *advance > 0.0)
            .unwrap_or(UNITS / 2.0);
            let Some(placed) = place(transform, advance, vertical) else {
                continue;
            };
            self.chars_left = self.chars_left.saturating_sub(text.chars().count());
            self.glyphs.push(Glyph {
                text,
                run_key: key,
                ..placed
            });
        }
    }

    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {
        self.images += 1;
    }

    fn pop_clip(&mut self) {}

    fn pop_transparency_group(&mut self) {}
}

/// Tells apart the runs of text drawn, so that a run drawn again for its
/// outline is known: its length and where its first glyph is.
fn run_key(run: &hayro_interpret::font::GlyphRun<'_, '_>, ctm: Affine) -> u64 {
    let first = run
        .glyphs()
        .first()
        .map(|glyph| (ctm * glyph.transform()).as_coeffs())
        .unwrap_or_default();
    let mut key = run.glyphs().len() as u64;
    for value in first {
        key = key.wrapping_mul(0x100_0000_01B3) ^ value.to_bits();
    }
    key
}

/// Where a glyph is, in the coordinates of its line's direction: its
/// origin, its advance and its size, in points.
fn place(transform: Affine, advance: f64, vertical: bool) -> Option<Glyph> {
    let [a, b, c, d, _, _] = transform.as_coeffs();
    let origin = transform * Point::ORIGIN;
    // Horizontal text advances along the glyph's x axis; vertical text
    // down its y axis, which on the page (whose y goes down) is +y in glyph
    // space turned over.
    let (along, across) = if vertical {
        (Vec2::new(-c, -d), Vec2::new(a, b))
    } else {
        (Vec2::new(a, b), Vec2::new(c, d))
    };
    let size = across.length() * UNITS;
    let length = along.length();
    if !(origin.x.is_finite() && origin.y.is_finite())
        || !(size.is_finite() && size > 0.01 && size < 10_000.0)
        || !(length.is_finite() && length > 0.0)
    {
        return None;
    }
    // Lines run in one of four directions; text at another angle goes with
    // the nearest.
    let angle = along.y.atan2(along.x);
    let frame = ((angle / std::f64::consts::FRAC_PI_2).round() as i64).rem_euclid(4) as u8;
    let (x, y) = match frame {
        0 => (origin.x, origin.y),
        1 => (origin.y, -origin.x),
        2 => (-origin.x, -origin.y),
        _ => (-origin.y, origin.x),
    };
    Some(Glyph {
        text: String::new(),
        frame,
        x: x as f32,
        y: y as f32,
        width: (length * advance) as f32,
        size: size as f32,
        run_key: 0,
    })
}

fn is_private_use(ch: char) -> bool {
    matches!(ch as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inflated_sizes_stop_at_the_limit() {
        use std::io::Write;
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&vec![0u8; 1_000_000]).unwrap();
        let data = encoder.finish().unwrap();
        assert_eq!(inflated_size(&data, usize::MAX), 1_000_000);
        assert!(inflated_size(&data, 100_000) < 200_000);
        assert_eq!(inflated_size(b"not zlib", 100), 0);
    }

    #[test]
    fn glyphs_are_placed_in_their_line_direction() {
        // 12 pt text at (100, 200), upright.
        let upright = Affine::new([0.012, 0.0, 0.0, -0.012, 100.0, 200.0]);
        let glyph = place(upright, 500.0, false).unwrap();
        assert_eq!(glyph.frame, 0);
        assert!((glyph.size - 12.0).abs() < 1e-3);
        assert!((glyph.width - 6.0).abs() < 1e-3);
        assert_eq!((glyph.x, glyph.y), (100.0, 200.0));
        // The same text turned to run down the page.
        let turned = Affine::new([0.0, 0.012, 0.012, 0.0, 100.0, 200.0]);
        let glyph = place(turned, 500.0, false).unwrap();
        assert_eq!(glyph.frame, 1);
        assert_eq!((glyph.x, glyph.y), (200.0, -100.0));
        // A glyph of no size is left out.
        assert!(place(Affine::new([0.0; 6]), 500.0, false).is_none());
    }
}
