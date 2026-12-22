//! Writing a presentation as PDF: by default one page for each slide shown,
//! at the slide's size; or as 打印 lays it out ([`crate::slides_print`]):
//! the slides chosen, hidden ones too, as full slides, notes pages or
//! handouts.
//!
//! Each slide is drawn as [`crate::slide_draw`] does, as the screen does
//! too: the background, then the shapes from back to front, turned and
//! mirrored as their frames say. Text stays real text.

use crate::fonts::FontBook;
use crate::layout::to_hsla;
use crate::pdf::{GlyphWriter, PdfError, PdfFile, fill, pdf_image};
use crate::slide_draw::{
    Affine, Canvas, Segment, ShapePath, SlidePainter, dash_pattern, emu, line_width,
};
use crate::slides_print::{PrintSettings, print_pages};
use crate::text_box::{TextBox, draw_text_box};
use gpui_kit::WindowTextSystem;
use kernova_slides::{ImageId, Outline, Presentation};
use krilla::geom::{Path, PathBuilder, Rect, Size, Transform};
use krilla::image::Image;
use krilla::page::PageSettings;
use krilla::paint::{FillRule, LineCap, LineJoin, Stroke, StrokeDash};
use krilla::surface::Surface;
use std::collections::HashMap;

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
    let painter = SlidePainter {
        presentation,
        fonts,
        text_system,
        moved: None,
        prompts: false,
        editing: None,
    };
    let printed = print_pages(presentation, settings);
    if printed.is_empty() {
        return Err(PdfError::Write(
            "演示文稿中没有要显示的幻灯片：没有幻灯片，或者幻灯片都已隐藏。".into(),
        ));
    }
    let mut glyphs = GlyphWriter::new(text_system);
    let mut images = HashMap::new();
    let mut pdf = krilla::Document::new();
    for printed_page in &printed {
        let Some(page_settings) = PageSettings::from_wh(printed_page.size.0, printed_page.size.1)
        else {
            return Err(PdfError::Write("幻灯片大小不对".into()));
        };
        let mut page = pdf.start_page_with(page_settings);
        let mut surface = page.surface();
        let mut canvas = PdfCanvas {
            surface: &mut surface,
            glyphs: &mut glyphs,
            images: &mut images,
            presentation,
        };
        for placed in &printed_page.slides {
            let Some(slide) = presentation.slides().get(placed.index) else {
                continue;
            };
            let (x, y, width, height) = placed.rect;
            let scale = width / slide_size.0;
            let clip = Rect::from_xywh(x, y, width.max(0.01), height.max(0.01)).and_then(|rect| {
                let mut builder = PathBuilder::new();
                builder.push_rect(rect);
                builder.finish()
            });
            if let Some(clip) = &clip {
                canvas.surface.push_clip_path(clip, &FillRule::NonZero);
            }
            canvas
                .surface
                .push_transform(&Transform::from_row(scale, 0.0, 0.0, scale, x, y));
            painter.slide(&mut canvas, slide, placed.index + 1, slide_size);
            canvas.surface.pop();
            if clip.is_some() {
                canvas.surface.pop();
            }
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

/// A PDF page to draw a slide on.
struct PdfCanvas<'a, 's, 'g> {
    surface: &'a mut Surface<'s>,
    glyphs: &'a mut GlyphWriter<'g>,
    /// The pictures, each made once for the whole PDF.
    images: &'a mut HashMap<ImageId, Option<Image>>,
    presentation: &'a Presentation,
}

impl Canvas for PdfCanvas<'_, '_, '_> {
    fn push_transform(&mut self, transform: Affine) {
        let [a, b, c, d, e, f] = transform.0;
        self.surface
            .push_transform(&Transform::from_row(a, b, c, d, e, f));
    }

    fn pop_transform(&mut self) {
        self.surface.pop();
    }

    fn fill_path(&mut self, path: &ShapePath, color: kernova_slides::Color) {
        let Some(path) = pdf_path(path) else {
            return;
        };
        self.surface.set_fill(Some(fill(to_hsla(color))));
        self.surface.set_stroke(None);
        self.surface.draw_path(&path);
        self.surface.set_fill(None);
    }

    /// A gradient across `(width, height)`, its line through the box's
    /// middle at the gradient's angle, long enough to reach the corners.
    fn fill_gradient(
        &mut self,
        path: &ShapePath,
        gradient: &kernova_slides::Gradient,
        (width, height): (f32, f32),
    ) {
        let Some(path) = pdf_path(path) else {
            return;
        };
        let (sin, cos) = gradient.angle.to_radians().sin_cos();
        let reach = (width * cos.abs() + height * sin.abs()) / 2.0;
        let (cx, cy) = (width / 2.0, height / 2.0);
        let stops = gradient
            .stops
            .iter()
            .map(|stop| {
                let color = stop.color;
                krilla::paint::Stop {
                    offset: krilla::num::NormalizedF32::new(stop.position.clamp(0.0, 1.0))
                        .unwrap_or(krilla::num::NormalizedF32::ZERO),
                    color: krilla::color::rgb::Color::new(color.r, color.g, color.b).into(),
                    opacity: krilla::num::NormalizedF32::ONE,
                }
            })
            .collect();
        let paint = krilla::paint::LinearGradient {
            x1: cx - cos * reach,
            y1: cy - sin * reach,
            x2: cx + cos * reach,
            y2: cy + sin * reach,
            transform: Transform::identity(),
            spread_method: krilla::paint::SpreadMethod::Pad,
            stops,
            anti_alias: false,
        };
        self.surface.set_fill(Some(krilla::paint::Fill {
            paint: paint.into(),
            ..Default::default()
        }));
        self.surface.set_stroke(None);
        self.surface.draw_path(&path);
        self.surface.set_fill(None);
    }

    fn stroke_path(&mut self, path: &ShapePath, outline: &Outline) {
        let Some(path) = pdf_path(path) else {
            return;
        };
        self.surface.set_fill(None);
        self.surface.set_stroke(Some(stroke(outline)));
        self.surface.draw_path(&path);
        self.surface.set_stroke(None);
    }

    fn picture(
        &mut self,
        image: ImageId,
        (shown_width, shown_height): (f32, f32),
        (x, y, width, height): (f32, f32, f32, f32),
        clipped: bool,
    ) {
        let image = match self.images.get(&image) {
            Some(made) => made.clone(),
            None => {
                let made = self.presentation.image(image).and_then(pdf_image);
                self.images.insert(image, made.clone());
                made
            }
        };
        let (Some(image), Some(size)) = (image, Size::from_wh(width, height)) else {
            return;
        };
        let clip = clipped
            .then(|| Rect::from_xywh(0.0, 0.0, shown_width.max(0.01), shown_height.max(0.01)))
            .flatten()
            .and_then(|rect| {
                let mut builder = PathBuilder::new();
                builder.push_rect(rect);
                builder.finish()
            });
        if let Some(clip) = &clip {
            self.surface.push_clip_path(clip, &FillRule::NonZero);
        }
        self.surface
            .push_transform(&Transform::from_translate(x, y));
        self.surface.draw_image(image, size);
        self.surface.pop();
        if clip.is_some() {
            self.surface.pop();
        }
    }

    fn text(&mut self, text: &TextBox, x: f32, y: f32) {
        draw_text_box(self.glyphs, self.surface, text, x, y);
    }
}

/// A slide's path as a PDF path.
fn pdf_path(path: &ShapePath) -> Option<Path> {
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

/// A shape's outline as a PDF stroke.
fn stroke(outline: &Outline) -> Stroke {
    let width = line_width(outline);
    let pattern = dash_pattern(outline.dash);
    Stroke {
        paint: fill(to_hsla(outline.color)).paint,
        width,
        line_cap: LineCap::Butt,
        line_join: LineJoin::Miter,
        dash: (!pattern.is_empty()).then(|| StrokeDash {
            array: pattern.iter().map(|length| length * width).collect(),
            offset: 0.0,
        }),
        ..Stroke::default()
    }
}
