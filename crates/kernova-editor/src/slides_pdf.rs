//! Writing a presentation as PDF: by default one page for each slide shown,
//! at the slide's size; or as 打印 lays it out ([`crate::slides_print`]):
//! the slides chosen, hidden ones too, as full slides, notes pages or
//! handouts.
//!
//! Each slide is drawn as [`crate::slide_draw`] does, as the screen does
//! too: the background, then the shapes from back to front, turned and
//! mirrored as their frames say. Text stays real text.

use crate::drawing::pdf::{PdfCanvas, PdfImages, PdfPictures, PdfShapes};
use crate::fonts::FontBook;
use crate::pdf::{GlyphWriter, PdfError, PdfFile};
use crate::shape_draw::emu;
use crate::slide_draw::SlidePainter;
use crate::slides_print::{PrintSettings, print_pages};
use gpui_kit::WindowTextSystem;
use kernova_drawing::{Affine, Canvas, Path, PictureCache, Rect};
use kernova_slides::Presentation;
use krilla::page::PageSettings;

/// Lays out `presentation`'s slides and writes them as a PDF, one page for
/// each slide that is not hidden.
pub fn export_presentation_pdf(
    presentation: &Presentation,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
) -> Result<PdfFile, PdfError> {
    export_print_pdf(
        presentation,
        &PrintSettings::slides_shown(presentation),
        fonts,
        text_system,
    )
}

/// Writes the pages `settings` lay `presentation` out on as a PDF: full
/// slides, notes pages or handouts, as 打印 and 导出 print them.
pub fn export_print_pdf(
    presentation: &Presentation,
    settings: &PrintSettings,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
) -> Result<PdfFile, PdfError> {
    let size = presentation.slide_size().clamped();
    let slide_size = (emu(size.width), emu(size.height));
    let kept = PictureCache::default();
    let painter = SlidePainter {
        presentation,
        fonts,
        text_system,
        moved: None,
        prompts: false,
        editing: None,
        kept: Some(&kept),
    };
    let printed = print_pages(presentation, settings);
    if printed.is_empty() {
        return Err(PdfError::Write(
            "演示文稿中没有要显示的幻灯片：没有幻灯片，或者幻灯片都已隐藏。".into(),
        ));
    }
    let mut glyphs = GlyphWriter::new(text_system);
    let mut pictures = PdfPictures::default();
    let mut made = PdfImages::default();
    let mut pdf = krilla::Document::new();
    for printed_page in &printed {
        let Some(page_settings) = PageSettings::from_wh(printed_page.size.0, printed_page.size.1)
        else {
            return Err(PdfError::Write("幻灯片大小不对".into()));
        };
        let mut page = pdf.start_page_with(page_settings);
        let mut surface = page.surface();
        let page_canvas =
            PdfCanvas::new(&mut surface, &mut glyphs, &mut pictures, fonts, text_system);
        let mut canvas = PdfShapes {
            canvas: page_canvas,
            made: &mut made,
            images: presentation.images(),
        };
        for placed in &printed_page.slides {
            let Some(slide) = presentation.slides().get(placed.index) else {
                continue;
            };
            let (x, y, width, height) = placed.rect;
            let scale = width / slide_size.0;
            let shown = Path::rect(Rect::new(x, y, width, height));
            canvas.canvas.push_clip(&shown);
            canvas
                .canvas
                .push_transform(Affine([scale, 0.0, 0.0, scale, x, y]));
            painter.slide(&mut canvas, slide, placed.index + 1, slide_size);
            canvas.canvas.pop();
            canvas.canvas.pop();
        }
        painter.shapes(&mut canvas, &printed_page.marks, 0);
        surface.finish();
        page.finish();
    }
    let meta = presentation.meta();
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
        pages: printed.len(),
    })
}
