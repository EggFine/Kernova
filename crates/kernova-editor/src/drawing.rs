//! Where Kernova draws shapes and charts: [`screen`], a window, with the
//! pictures and text of [`window`], [`pdf`], a PDF's page, and [`page`], a
//! whole slide as a picture. They are canvases of `kernova-drawing`, so that
//! what draws on them draws the same on each.

pub(crate) mod faces;
pub mod page;
pub mod pdf;
pub mod screen;
pub mod window;

use crate::fonts::FontBook;
use crate::layout::PX_PER_PT;
use crate::text_box::{BoxParagraph, BoxRun, BoxStyle, TextBox, layout_text_box};
use gpui_kit::WindowTextSystem;
use kernova_document::Color;
use kernova_drawing::Rgba;
use kernova_drawing::canvas::{Font, Fonts, TextSize};

/// A line of text in one font, laid out `scale` times its size.
pub(crate) fn one_line(
    text: &str,
    font: &Font,
    color: Rgba,
    scale: f32,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
) -> TextBox {
    let style = BoxStyle {
        size: font.size * scale,
        font: Some(font.family.clone()).filter(|name| !name.is_empty()),
        font_east_asian: Some(font.east_asian.clone()).filter(|name| !name.is_empty()),
        bold: font.bold,
        italic: font.italic,
        color: Color::rgb(color.r, color.g, color.b),
        opacity: f32::from(color.a) / 255.0,
        ..BoxStyle::default()
    };
    // Labels are single lines, whatever is in them.
    let text = text.replace(['\n', '\r', '\t'], " ");
    let paragraph = BoxParagraph {
        end_style: style.clone(),
        runs: vec![BoxRun { text, style }],
        ..BoxParagraph::default()
    };
    layout_text_box(&[paragraph], 1.0, false, fonts, text_system)
}

/// Measures text as the window and the PDF write it.
pub struct TextSystemFonts<'a> {
    pub fonts: &'a FontBook,
    pub text_system: &'a WindowTextSystem,
}

impl Fonts for TextSystemFonts<'_> {
    fn measure(&self, text: &str, font: &Font) -> TextSize {
        // Larger than it shows, so that rounding to pixels does not add up.
        const FINER: f32 = 4.0;
        let laid = one_line(text, font, Rgba::BLACK, FINER, self.fonts, self.text_system);
        let Some(line) = laid.lines.first() else {
            return TextSize::default();
        };
        let pieces = line.fragments.iter();
        let end = pieces
            .map(|piece| f32::from(piece.x + piece.shaped.width) / PX_PER_PT)
            .fold(line.width, f32::max);
        TextSize {
            width: end / FINER,
            ascent: (line.baseline - line.top) / FINER,
            descent: (line.top + line.height - line.baseline) / FINER,
        }
    }
}
