//! Writing a document as PDF, laid out as the editor lays it out.
//!
//! The layout is made at 100%, and its glyphs are written as they were
//! shaped, in the font files they came from, so the PDF shows the lines,
//! pages, pictures and tables the editor shows. Only what the editor draws
//! for editing is left out: the selection, search matches, the caret and
//! the grid lines of tables without borders. Comments show if they are
//! [asked for](PdfOptions).

mod comments;

pub use comments::PrintedComments;

use crate::drawing::faces::face_of;
use crate::element::change_bar_color;
use crate::fonts::FontBook;
use crate::layout::{
    CellBox, DocumentLayout, Fragment, ImageMark, Look, Markup, PX_PER_PT, Page, PlacedLine,
    TextPiece,
};
use crate::paint_text::lines_along;
use gpui_kit::{
    Hsla, LineLayout as GlyphLayout, Pixels, ShapedLine, TextRun, WindowTextSystem, px,
};
use kernova_document::{Document, ImageData, ImageFormat, ImageId, TrackedChange};
use kernova_drawing::letters::{Chosen, EMBOLDEN, FontFiles, SLANT};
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

/// What a PDF shows besides the text.
#[derive(Clone, Debug, Default)]
pub struct PdfOptions {
    /// The comments on it, beside pages made smaller for them. None leaves
    /// them out.
    pub comments: Option<PrintedComments>,
    /// How its tracked changes show. None shows the text as it is with them,
    /// and nothing of what they are.
    pub look: Option<Look>,
    /// Says what was formatted anew, which nothing in the text shows, for
    /// notes among the comments where all of the changes show. None leaves
    /// the notes out.
    pub say_change: Option<fn(&Document, &TrackedChange) -> String>,
}

/// Lays out `doc` at 100% and writes it as a PDF.
pub fn export_pdf(
    doc: &Document,
    options: PdfOptions,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
) -> Result<PdfFile, PdfError> {
    let look = options.look;
    let look = look.unwrap_or_else(|| Look::of(doc, Markup::None));
    let markup = look.markup;
    let layout = DocumentLayout::with_look(doc, look, fonts, text_system);
    let say_change = options.say_change.filter(|_| markup == Markup::All);
    let looks = (options.comments, say_change);
    let comments = comments::Cards::new(doc, &layout, looks, fonts, text_system);
    let mut writer = Writer::new(doc, text_system);
    let mut pdf = krilla::Document::new();
    let settings = |page: &Page| {
        let geometry = &page.geometry;
        let (width, height) = (pt(geometry.width), pt(geometry.height));
        let settings = PageSettings::from_wh(width, height);
        settings.ok_or_else(|| PdfError::Write("页面大小不对".into()))
    };
    let mut pages = 0;
    for (index, page) in layout.pages.iter().enumerate() {
        if layout.blank_before(index) {
            let before = settings(&layout.pages[index - 1])?;
            pdf.start_page_with(before).finish();
            pages += 1;
        }
        pages += 1;
        let mut pdf_page = pdf.start_page_with(settings(page)?);
        let mut surface = pdf_page.surface();
        let design = doc.settings().paper;
        let (width, height) = (page.geometry.width, page.geometry.height);
        if let Some(bg) = design.background {
            rect(
                &mut surface,
                0.,
                0.,
                pt(width),
                pt(height),
                fill(gpui_kit::rgb(bg).into()),
            );
        }
        if let Some(border) = design.border {
            let (w, h) = (pt(width) - 36., pt(height) - 36.);
            if w > 1. && h > 1. {
                for (x, y, sx, sy) in [
                    (18., 18., w, 1.),
                    (18., 17. + h, w, 1.),
                    (18., 18., 1., h),
                    (17. + w, 18., 1., h),
                ] {
                    rect(
                        &mut surface,
                        x,
                        y,
                        sx,
                        sy,
                        fill(gpui_kit::rgb(border).into()),
                    );
                }
            }
        }
        if let Some(mark) = design.watermark {
            let text = mark.label();
            let runs = [TextRun {
                len: text.len(),
                font: gpui_kit::font(fonts.east_asian(None)),
                color: gpui_kit::rgb(0xdbe2e5).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }];
            let shaped = text_system.shape_line(text.into(), px(86.), &runs, None);
            writer.glyphs.shaped(
                &mut surface,
                &shaped,
                &runs,
                (width - shaped.width()) / 2.,
                (height + shaped.ascent - shaped.descent) / 2.,
            );
        }
        if let Some(comments) = &comments {
            comments.begin_page(&mut surface, index, &page.geometry);
        }
        let stories = layout.page_stories(index, doc, fonts, text_system);
        // Watermarks anchored in a header belong under the body as well.
        for story in &stories {
            let corner = Transform::from_translate(pt(story.at.x), pt(story.at.y));
            surface.push_transform(&corner);
            writer.floating(&mut surface, &story.layout.pages[0], true);
            surface.pop();
        }
        writer.floating(&mut surface, page, true);
        writer.page(&mut surface, page, markup);
        for story in &stories {
            let corner = Transform::from_translate(pt(story.at.x), pt(story.at.y));
            surface.push_transform(&corner);
            writer.page(&mut surface, &story.layout.pages[0], markup);
            surface.pop();
        }
        let mut waiting = comments.as_ref().map(|comments| {
            let geometry = &page.geometry;
            let waiting = comments.end_page(&mut writer, &mut surface, index, geometry);
            (comments, waiting)
        });
        surface.finish();
        pdf_page.finish();
        while let Some((comments, waiting)) = &mut waiting
            && !waiting.is_empty()
        {
            pages += 1;
            let number = layout.page_number(index);
            let mut pdf_page = pdf.start_page_with(settings(page)?);
            let mut surface = pdf_page.surface();
            comments.overflow(&mut writer, &mut surface, waiting, number, &page.geometry);
            surface.finish();
            pdf_page.finish();
        }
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
    Ok(PdfFile { bytes, pages })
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
    fn page(&mut self, surface: &mut Surface<'_>, page: &Page, markup: Markup) {
        if markup.shows_bars() {
            let (x, bars) = page.change_bars();
            let color = change_bar_color(markup);
            for bar in bars {
                let height = pt(bar.end - bar.start);
                rect(surface, pt(x), pt(bar.start), 0.75, height, fill(color));
            }
        }
        self.lines(surface, &page.cells, &page.lines);
        for repeated in &page.repeated {
            self.lines(surface, &repeated.cells, &repeated.lines);
        }
        self.floating(surface, page, false);
    }

    fn floating(&mut self, surface: &mut Surface<'_>, page: &Page, behind: bool) {
        for pic in page.floating.iter().filter(|pic| pic.behind() == behind) {
            self.draw_picture(surface, pic.image, pic.bounds, pic.mark);
        }
    }

    fn draw_picture(
        &mut self,
        surface: &mut Surface<'_>,
        id: ImageId,
        rect: gpui_kit::Bounds<Pixels>,
        mark: Option<ImageMark>,
    ) {
        let (w, h) = (pt(rect.size.width), pt(rect.size.height));
        let (Some(image), Some(size)) = (self.image(id), Size::from_wh(w, h)) else {
            return;
        };
        surface.push_transform(&Transform::from_translate(pt(rect.left()), pt(rect.top())));
        surface.draw_image(image, size);
        if let Some(mark) = mark {
            image_mark(surface, mark, w, h);
        }
        surface.pop();
    }

    fn lines(&mut self, surface: &mut Surface<'_>, cells: &[CellBox], lines: &[PlacedLine]) {
        for cell in cells {
            if let Some(tint) = cell.tint {
                let (x, y) = (pt(cell.bounds.left()), pt(cell.bounds.top()));
                let (w, h) = (pt(cell.bounds.size.width), pt(cell.bounds.size.height));
                rect(surface, x, y, w, h, fill(tint));
            }
        }
        for cell in cells {
            self.cell_edges(surface, cell);
        }
        for line in lines {
            self.line(surface, line);
        }
    }

    fn line(&mut self, surface: &mut Surface<'_>, placed: &PlacedLine) {
        let paragraph = &placed.paragraph;
        let line = placed.layout();
        let left = placed.at.x + line.left;
        let baseline = placed.at.y + line.baseline;
        for piece in &line.pieces {
            let text = piece.text(&paragraph.text);
            self.glyphs.piece(surface, piece, text, left, baseline);
        }
        for image in &line.images {
            let rect = gpui_kit::Bounds::new(
                gpui_kit::point(left + image.x, baseline - image.height),
                gpui_kit::size(image.width, image.height),
            );
            self.draw_picture(surface, image.image, rect, image.mark);
        }
        if placed.line == 0 {
            if let Some(marker) = &paragraph.marker {
                let text = &marker.text;
                self.glyphs
                    .piece(surface, &marker.piece, text, placed.at.x, baseline);
            }
            if let Some(rule) = &paragraph.rule {
                rect(
                    surface,
                    pt(placed.at.x + rule.start),
                    pt(placed.at.y + line.height / 2.),
                    pt(rule.end - rule.start),
                    0.75,
                    fill(gpui_kit::rgb(0x999999).into()),
                );
            }
        }
    }

    /// A table cell's top and left edges, and its right and bottom ones
    /// where no neighbour draws them. Tables without borders print none.
    fn cell_edges(&mut self, surface: &mut Surface<'_>, cell: &CellBox) {
        if !cell.borders {
            return;
        }
        let line = 0.5;
        let black = fill(gpui_kit::black());
        let x = pt(cell.bounds.left());
        let y = pt(cell.bounds.top());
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

/// Shows that a picture, drawn from the corner on, was put in or taken out:
/// by a frame around it, and lines across it if it was taken out.
fn image_mark(surface: &mut Surface<'_>, mark: ImageMark, width: f32, height: f32) {
    let mut path = PathBuilder::new();
    let corners = [(0., 0.), (width, 0.), (width, height), (0., height)];
    path.move_to(corners[0].0, corners[0].1);
    for (x, y) in &corners[1..] {
        path.line_to(*x, *y);
    }
    path.close();
    if mark.is_deleted {
        for (from, to) in [(0, 2), (3, 1)] {
            path.move_to(corners[from].0, corners[from].1);
            path.line_to(corners[to].0, corners[to].1);
        }
    }
    let Some(path) = path.finish() else { return };
    surface.set_fill(None);
    surface.set_stroke(Some(Stroke {
        paint: fill(mark.color).paint,
        width: 1.0,
        ..Stroke::default()
    }));
    surface.draw_path(&path);
    surface.set_stroke(None);
}

/// Writes shaped text into PDFs as real text, in the font files the text
/// system shaped it with, embedding each font once per document. Keep one
/// for all the pages of a document.
pub struct GlyphWriter<'a> {
    text_system: &'a WindowTextSystem,
    fonts: HashMap<fontdb::ID, Option<Font>>,
}

impl<'a> GlyphWriter<'a> {
    pub fn new(text_system: &'a WindowTextSystem) -> Self {
        GlyphWriter {
            text_system,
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
        let scale = piece.width_scale;
        if scale == 1. {
            self.glyphs(surface, &piece.glyphs, text, &piece.runs, x, baseline);
        } else {
            let layout = piece.before_stretch(1., false);
            surface.push_transform(&Transform::from_row(
                scale,
                0.,
                0.,
                1.,
                pt(x) * (1. - scale),
                0.,
            ));
            self.glyphs(surface, &layout, text, &piece.runs, x, baseline);
            surface.pop();
        }
        self.lines_of(surface, piece, x, baseline);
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
        let piece = TextPiece::new(px(0.), shaped, runs.to_vec());
        self.lines_of(surface, &piece, x, baseline);
    }

    /// Draws the lines under and through a piece of text whose start is at
    /// `x`.
    fn lines_of(
        &mut self,
        surface: &mut Surface<'_>,
        piece: &TextPiece,
        x: Pixels,
        baseline: Pixels,
    ) {
        let size = pt(piece.glyphs.font_size);
        let thickness = (size * 0.05).max(0.5);
        let underlined = piece.stretches(|run| Some(run.underline?.color.unwrap_or(run.color)));
        let struck = piece.stretches(|run| Some(run.strikethrough?.color.unwrap_or(run.color)));
        let lines = [(underlined, size * 0.12), (struck, size * -0.3)];
        for (stretches, down) in lines {
            for (stretch, color) in stretches {
                for (along, further) in lines_along(piece, stretch) {
                    let y = pt(baseline + further) + down;
                    let width = pt(along.end - along.start);
                    rect(
                        surface,
                        pt(x + along.start),
                        y,
                        width,
                        thickness,
                        fill(color),
                    );
                }
            }
        }
    }

    /// Draws the glyphs of `text`, over its highlights.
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
        let glyphs: Vec<(usize, &gpui_kit::ShapedGlyph)> = shaped
            .runs
            .iter()
            .enumerate()
            .flat_map(|(piece, run)| run.glyphs.iter().map(move |glyph| (piece, glyph)))
            .collect();
        // Which of the runs a byte is in.
        let run_at = |byte: usize| {
            let mut at = 0;
            let found = runs.iter().position(|run| {
                at += run.len;
                byte < at
            });
            found.unwrap_or(runs.len().saturating_sub(1))
        };
        let mut start = 0;
        while start < glyphs.len() {
            let (piece, first) = glyphs[start];
            let within = run_at(first.index);
            let Some(run) = runs.get(within) else {
                break;
            };
            let color = run.color;
            let end = (start..glyphs.len())
                .find(|&i| glyphs[i].0 != piece || run_at(glyphs[i].1.index) != within)
                .unwrap_or(glyphs.len());
            let face = face_of(text, shaped, piece, &run.font, self.text_system);
            if let Some(font) = face.and_then(|face| self.font(face)) {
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
                        width: size * EMBOLDEN,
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
    }

    /// The font file of a face, ready to embed.
    fn font(&mut self, face: Chosen) -> Option<EmbeddedFont> {
        let font = self.fonts.entry(face.face).or_insert_with(|| {
            FontFiles::system()
                .database()
                .with_face_data(face.face, |data, index| {
                    Font::new(data.to_vec().into(), index)
                })?
        });
        Some(EmbeddedFont {
            font: font.clone()?,
            embolden: face.embolden,
            slant: face.slant,
        })
    }

    /// A font for text whose own font cannot be found.
    fn fallback_font(&mut self) -> Option<Font> {
        let database = FontFiles::system().database();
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
