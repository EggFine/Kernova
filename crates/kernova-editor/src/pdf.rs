//! Writing a document as PDF, laid out as the editor lays it out.
//!
//! The layout is made at 100%, and its glyphs are written as they were
//! shaped, in the font files they came from, so the PDF shows the lines,
//! pages, pictures and tables the editor shows. Only what the editor draws
//! for editing is left out: the selection, search matches, the caret and
//! the grid lines of tables without borders.

use crate::fonts::FontBook;
use crate::layout::{
    self, CellBox, DocumentLayout, Fragment, PX_PER_PT, PageGeometry, PlacedLine, TextPiece,
};
use gpui_kit::{
    FontId, FontStyle, Hsla, LineLayout as GlyphLayout, Pixels, ShapedLine, TextRun,
    WindowTextSystem, px,
};
use kernova_document::{Document, ImageData, ImageFormat, ImageId};
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Rect, Size, Transform};
use krilla::image::Image;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule, Stroke};
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph, TextDirection};
use std::collections::HashMap;

/// Why a PDF could not be written.
#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("PDF 无法生成：{0}")]
    Write(String),
}

/// A document written as PDF.
pub struct PdfFile {
    pub bytes: Vec<u8>,
    pub pages: usize,
}

/// Lays out `doc` at 100% and writes it as a PDF.
pub fn export_pdf(
    doc: &Document,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
) -> Result<PdfFile, PdfError> {
    let layout = DocumentLayout::new(doc, fonts, text_system);
    let mut writer = Writer::new(doc, text_system);
    let mut pdf = krilla::Document::new();
    let geometry = layout.geometry;
    let (width, height) = (pt(geometry.width), pt(geometry.height));
    for page in 0..layout.page_count() {
        let Some(settings) = PageSettings::from_wh(width, height) else {
            return Err(PdfError::Write("页面大小不对".into()));
        };
        let mut pdf_page = pdf.start_page_with(settings);
        let mut surface = pdf_page.surface();
        writer.page(&mut surface, &layout, page);
        for line in layout::page_texts(doc, fonts, text_system, page, layout.page_count()) {
            writer
                .glyphs
                .piece(&mut surface, &line.piece, &line.text, px(0.), line.baseline);
        }
        surface.finish();
        pdf_page.finish();
    }
    let meta = doc.meta();
    let mut metadata = krilla::metadata::Metadata::new()
        .creator("Kernova".into())
        .language("zh-CN".into());
    if let Some(title) = &meta.title {
        metadata = metadata.title(title.clone());
    }
    if let Some(author) = &meta.author {
        metadata = metadata.authors(vec![author.clone()]);
    }
    if let Some(subject) = &meta.subject {
        metadata = metadata.description(subject.clone());
    }
    pdf.set_metadata(metadata);
    let bytes = pdf
        .finish()
        .map_err(|error| PdfError::Write(format!("{error:?}")))?;
    Ok(PdfFile {
        bytes,
        pages: layout.page_count(),
    })
}

/// A length in the layout's pixels, at 100%, in points.
pub(crate) fn pt(value: Pixels) -> f32 {
    f32::from(value) / PX_PER_PT
}

/// A color as PDF fill.
pub(crate) fn fill(color: Hsla) -> Fill {
    let rgba = color.to_rgb();
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    Fill {
        paint: rgb::Color::new(byte(rgba.r), byte(rgba.g), byte(rgba.b)).into(),
        opacity: NormalizedF32::new(rgba.a.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ONE),
        rule: FillRule::default(),
    }
}

/// A font of the layout, embedded once it has been found.
#[derive(Clone)]
struct EmbeddedFont {
    font: Font,
    /// The layout asked for bold that the font file does not have, which
    /// screens draw thicker; the PDF strokes the glyphs.
    embolden: bool,
    /// The layout asked for italic that the font file does not have, which
    /// screens slant; so does the PDF.
    slant: bool,
}

/// How far synthetic italic leans: the tangent of about 12 degrees.
const SLANT: f32 = 0.21;

struct Writer<'a> {
    doc: &'a Document,
    glyphs: GlyphWriter<'a>,
    images: HashMap<ImageId, Option<Image>>,
}

impl<'a> Writer<'a> {
    fn new(doc: &'a Document, text_system: &'a WindowTextSystem) -> Self {
        Writer {
            doc,
            glyphs: GlyphWriter::new(text_system),
            images: HashMap::new(),
        }
    }

    /// The body of a page: table lines, then each line's text, pictures,
    /// list marker and rule, then a table's heading rows drawn again.
    fn page(&mut self, surface: &mut Surface<'_>, layout: &DocumentLayout, page: usize) {
        let geometry = &layout.geometry;
        let page = &layout.pages[page];
        self.lines(surface, geometry, &page.cells, &page.lines);
        for repeated in &page.repeated {
            self.lines(surface, geometry, &repeated.cells, &repeated.lines);
        }
    }

    fn lines(
        &mut self,
        surface: &mut Surface<'_>,
        geometry: &PageGeometry,
        cells: &[CellBox],
        lines: &[PlacedLine],
    ) {
        for cell in cells {
            self.cell_edges(surface, cell, geometry);
        }
        for line in lines {
            self.line(surface, geometry, line);
        }
    }

    fn line(&mut self, surface: &mut Surface<'_>, geometry: &PageGeometry, placed: &PlacedLine) {
        let paragraph = &placed.paragraph;
        let line = placed.layout();
        let top = geometry.margin_top + placed.y;
        let left = geometry.margin_left + line.left;
        let baseline = top + line.baseline;
        for piece in &line.pieces {
            let text = &paragraph.text[piece.range.clone()];
            self.glyphs.piece(surface, piece, text, left, baseline);
        }
        for image in &line.images {
            let Some(picture) = self.image(image.image) else {
                continue;
            };
            let (Some(size), x, y) = (
                Size::from_wh(pt(image.width), pt(image.height)),
                pt(left + image.x),
                pt(baseline - image.height),
            ) else {
                continue;
            };
            surface.push_transform(&Transform::from_translate(x, y));
            surface.draw_image(picture, size);
            surface.pop();
        }
        if placed.line == 0 {
            if let Some(marker) = &paragraph.marker {
                let text = &marker.text;
                self.glyphs
                    .piece(surface, &marker.piece, text, geometry.margin_left, baseline);
            }
            if paragraph.rule {
                let y = top + line.height / 2.;
                rect(
                    surface,
                    pt(geometry.margin_left),
                    pt(y),
                    pt(geometry.content_width),
                    0.75,
                    fill(gpui_kit::rgb(0x999999).into()),
                );
            }
        }
    }

    /// A table cell's top and left edges, and its right and bottom ones
    /// where no neighbour draws them. Tables without borders print none.
    fn cell_edges(&mut self, surface: &mut Surface<'_>, cell: &CellBox, geometry: &PageGeometry) {
        if !cell.borders {
            return;
        }
        let line = 0.5;
        let black = fill(gpui_kit::black());
        let x = pt(geometry.margin_left + cell.bounds.left());
        let y = pt(geometry.margin_top + cell.bounds.top());
        let (w, h) = (pt(cell.bounds.size.width), pt(cell.bounds.size.height));
        let across = w + if cell.right_edge { line } else { 0.0 };
        rect(surface, x, y, across, line, black.clone());
        rect(surface, x, y, line, h, black.clone());
        if cell.right_edge {
            rect(surface, x + w, y, line, h, black.clone());
        }
        if cell.bottom_edge {
            rect(surface, x, y + h, across, line, black);
        }
    }

    /// A picture of the document, as the PDF can hold it.
    fn image(&mut self, id: ImageId) -> Option<Image> {
        if let Some(image) = self.images.get(&id) {
            return image.clone();
        }
        let image = self.doc.image(id).and_then(pdf_image);
        self.images.insert(id, image.clone());
        image
    }
}

/// Picture data as the PDF can hold it: PNG, JPEG, GIF and WebP as they
/// are, BMP and TIFF as pixels. SVG pictures are left out.
pub(crate) fn pdf_image(data: &ImageData) -> Option<Image> {
    let bytes = data.bytes.to_vec();
    match data.format {
        ImageFormat::Png => Image::from_png(bytes.into(), true).ok(),
        ImageFormat::Jpeg => Image::from_jpeg(bytes.into(), true).ok(),
        ImageFormat::Gif => Image::from_gif(bytes.into(), true).ok(),
        ImageFormat::Webp => Image::from_webp(bytes.into(), true).ok(),
        ImageFormat::Bmp | ImageFormat::Tiff => {
            let pixels = image::load_from_memory(&bytes).ok()?.to_rgba8();
            let (width, height) = pixels.dimensions();
            Some(Image::from_rgba8(pixels.into_raw(), width, height))
        }
        ImageFormat::Svg => None,
    }
}

/// Writes shaped text into PDFs as real text, in the font files the text
/// system shaped it with, embedding each font once per document. Keep one
/// for all the pages of a document.
pub struct GlyphWriter<'a> {
    text_system: &'a WindowTextSystem,
    /// The system's fonts, read on first use.
    database: Option<fontdb::Database>,
    fonts: HashMap<FontId, Option<EmbeddedFont>>,
}

impl<'a> GlyphWriter<'a> {
    pub fn new(text_system: &'a WindowTextSystem) -> Self {
        GlyphWriter {
            text_system,
            database: None,
            fonts: HashMap::new(),
        }
    }

    /// Draws a fragment of a line whose start is at `left` and baseline at
    /// `baseline`, in the layout's pixels at 100%.
    pub fn fragment(
        &mut self,
        surface: &mut Surface<'_>,
        fragment: &Fragment,
        left: Pixels,
        baseline: Pixels,
    ) {
        self.shaped(
            surface,
            &fragment.shaped,
            &fragment.runs,
            left + fragment.x,
            baseline - fragment.baseline_shift,
        );
    }

    /// Draws a piece of a line whose start is at `left` and baseline at
    /// `baseline`, in the layout's pixels at 100%. `text` is what it shows.
    pub fn piece(
        &mut self,
        surface: &mut Surface<'_>,
        piece: &TextPiece,
        text: &str,
        left: Pixels,
        baseline: Pixels,
    ) {
        let (x, baseline) = (left + piece.x, baseline - piece.baseline_shift);
        self.glyphs(surface, &piece.glyphs, text, &piece.runs, x, baseline);
    }

    /// Draws shaped text whose start is at `x` and baseline at `baseline`,
    /// in the layout's pixels at 100%.
    pub fn shaped(
        &mut self,
        surface: &mut Surface<'_>,
        shaped: &ShapedLine,
        runs: &[TextRun],
        x: Pixels,
        baseline: Pixels,
    ) {
        self.glyphs(surface, shaped, &shaped.text, runs, x, baseline);
    }

    /// Draws the glyphs of `text`: highlights first, then glyphs, then
    /// underlines and strikethroughs.
    fn glyphs(
        &mut self,
        surface: &mut Surface<'_>,
        shaped: &GlyphLayout,
        text: &str,
        runs: &[TextRun],
        x: Pixels,
        baseline: Pixels,
    ) {
        let size = pt(shaped.font_size);
        let x_of = |byte: usize| -> Pixels {
            shaped
                .runs
                .iter()
                .flat_map(|run| run.glyphs.iter())
                .filter(|glyph| glyph.index >= byte)
                .map(|glyph| glyph.position.x)
                .fold(None, |min: Option<Pixels>, x| {
                    Some(min.map_or(x, |m| m.min(x)))
                })
                .unwrap_or(shaped.width)
        };
        // Highlights.
        let mut at = 0;
        for run in runs {
            if let Some(background) = run.background_color {
                let (from, to) = (x_of(at), x_of(at + run.len));
                rect(
                    surface,
                    pt(x + from),
                    pt(baseline - shaped.ascent),
                    pt(to - from),
                    pt(shaped.ascent + shaped.descent),
                    fill(background),
                );
            }
            at += run.len;
        }
        // Glyphs, a run of one font and color at a time.
        let glyphs: Vec<(FontId, &gpui_kit::ShapedGlyph)> = shaped
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter().map(move |glyph| (run.font_id, glyph)))
            .collect();
        let color_at = |byte: usize| {
            let mut at = 0;
            for run in runs {
                if byte < at + run.len {
                    return run.color;
                }
                at += run.len;
            }
            runs.last().map_or(gpui_kit::black(), |run| run.color)
        };
        let mut start = 0;
        while start < glyphs.len() {
            let (font_id, first) = glyphs[start];
            let color = color_at(first.index);
            let end = (start..glyphs.len())
                .find(|&i| glyphs[i].0 != font_id || color_at(glyphs[i].1.index) != color)
                .unwrap_or(glyphs.len());
            if let Some(font) = self.font(font_id) {
                let mut pdf_glyphs = Vec::with_capacity(end - start);
                for i in start..end {
                    let glyph = glyphs[i].1;
                    let next_x = glyphs
                        .get(i + 1)
                        .map_or(shaped.width, |next| next.1.position.x);
                    let next_index = glyphs[i + 1..]
                        .iter()
                        .map(|next| next.1.index)
                        .find(|index| *index > glyph.index)
                        .unwrap_or(text.len())
                        .max(glyph.index);
                    pdf_glyphs.push(KrillaGlyph {
                        glyph_id: GlyphId::new(glyph.id.0),
                        text_range: glyph.index.min(text.len())..next_index.min(text.len()),
                        x_advance: pt(next_x - glyph.position.x) / size.max(0.01),
                        x_offset: 0.0,
                        y_offset: pt(glyph.position.y) / size.max(0.01),
                        y_advance: 0.0,
                        location: None,
                    });
                }
                let paint = fill(color);
                surface.set_fill(Some(paint.clone()));
                if font.embolden {
                    surface.set_stroke(Some(Stroke {
                        paint: paint.paint.clone(),
                        width: size * 0.035,
                        ..Stroke::default()
                    }));
                }
                let origin = Point::from_xy(pt(x + first.position.x), pt(baseline));
                if font.slant {
                    // Leans right going up, about the start of the baseline.
                    surface.push_transform(&Transform::from_row(
                        1.0,
                        0.0,
                        -SLANT,
                        1.0,
                        SLANT * origin.y,
                        0.0,
                    ));
                }
                surface.draw_glyphs(origin, &pdf_glyphs, font.font.clone(), text, size, false);
                if font.slant {
                    surface.pop();
                }
                surface.set_stroke(None);
            } else {
                // A font whose file cannot be found: its text in a font
                // that has it, placed as near as can be.
                let from = first.index.min(text.len());
                let to = glyphs
                    .get(end)
                    .map_or(text.len(), |next| next.1.index)
                    .clamp(from, text.len());
                if let (Some(fallback), Some(piece)) = (self.fallback_font(), text.get(from..to)) {
                    surface.set_fill(Some(fill(color)));
                    surface.draw_text(
                        Point::from_xy(pt(x + first.position.x), pt(baseline)),
                        fallback,
                        size,
                        piece,
                        false,
                        TextDirection::Auto,
                    );
                }
            }
            start = end;
        }
        // Underlines and strikethroughs.
        let mut at = 0;
        for run in runs {
            let (from, to) = (x_of(at), x_of(at + run.len));
            let thickness = (size * 0.05).max(0.5);
            if run.underline.is_some() {
                let y = pt(baseline) + size * 0.12;
                rect(
                    surface,
                    pt(x + from),
                    y,
                    pt(to - from),
                    thickness,
                    fill(run.color),
                );
            }
            if run.strikethrough.is_some() {
                let y = pt(baseline) - size * 0.3;
                rect(
                    surface,
                    pt(x + from),
                    y,
                    pt(to - from),
                    thickness,
                    fill(run.color),
                );
            }
            at += run.len;
        }
    }

    /// The font file of a font the layout used.
    fn font(&mut self, id: FontId) -> Option<EmbeddedFont> {
        if let Some(found) = self.fonts.get(&id) {
            return found.clone();
        }
        let found = self.find_font(id);
        self.fonts.insert(id, found.clone());
        found
    }

    fn find_font(&mut self, id: FontId) -> Option<EmbeddedFont> {
        let wanted = self.text_system.get_font_for_id(id)?;
        let database = self.database();
        let style = match wanted.style {
            FontStyle::Italic => fontdb::Style::Italic,
            FontStyle::Oblique => fontdb::Style::Oblique,
            FontStyle::Normal => fontdb::Style::Normal,
        };
        let weight = wanted.weight.0.round().clamp(1.0, 1000.0) as u16;
        let family = wanted.family.to_string();
        let face = database.query(&fontdb::Query {
            families: &[fontdb::Family::Name(&family)],
            weight: fontdb::Weight(weight),
            stretch: fontdb::Stretch::Normal,
            style,
        })?;
        let face_info = database.face(face)?;
        let face_weight = face_info.weight.0;
        let face_upright = face_info.style == fontdb::Style::Normal;
        let font = database
            .with_face_data(face, |data, index| Font::new(data.to_vec().into(), index))??;
        Some(EmbeddedFont {
            font,
            embolden: weight >= 600 && face_weight < 600,
            slant: style != fontdb::Style::Normal && face_upright,
        })
    }

    /// A font for text whose own font cannot be found.
    fn fallback_font(&mut self) -> Option<Font> {
        let database = self.database();
        let families = [
            fontdb::Family::Name("Microsoft YaHei"),
            fontdb::Family::Name("DengXian"),
            fontdb::Family::Name("SimSun"),
            fontdb::Family::Name("Noto Sans CJK SC"),
            fontdb::Family::Name("PingFang SC"),
            fontdb::Family::Name("Source Han Sans SC"),
            fontdb::Family::Name("WenQuanYi Micro Hei"),
            fontdb::Family::Name("WenQuanYi Zen Hei"),
            fontdb::Family::Name("Droid Sans Fallback"),
            fontdb::Family::SansSerif,
        ];
        let face = database.query(&fontdb::Query {
            families: &families,
            ..fontdb::Query::default()
        })?;
        database.with_face_data(face, |data, index| Font::new(data.to_vec().into(), index))?
    }

    fn database(&mut self) -> &fontdb::Database {
        self.database.get_or_insert_with(|| {
            let mut database = fontdb::Database::new();
            database.load_system_fonts();
            database
        })
    }
}

/// Fills a rectangle, in points.
pub(crate) fn rect(
    surface: &mut Surface<'_>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    paint: Fill,
) {
    let Some(rect) = Rect::from_xywh(x, y, width.max(0.01), height.max(0.01)) else {
        return;
    };
    let mut builder = PathBuilder::new();
    builder.push_rect(rect);
    let Some(path) = builder.finish() else {
        return;
    };
    surface.set_fill(Some(paint));
    surface.draw_path(&path);
}
