//! Headers and footers.

use super::pages::PageGeometry;
use super::paragraph::{Context, TextPiece};
use crate::fonts::FontBook;
use gpui_kit::{Pixels, SharedString, WindowTextSystem, px};
use kernova_document::{Alignment, Document, Paragraph, RunProps};

/// Font size of headers and footers: 小五, as Chinese Word's Header style.
pub const PAGE_TEXT_PT: f32 = 9.0;

/// A page's header or footer, shaped.
#[derive(Debug)]
pub struct PageTextLine {
    pub text: SharedString,
    /// Its glyphs, with their `x` from the page's left edge.
    pub piece: TextPiece,
    /// Its baseline, from the page's top edge.
    pub baseline: Pixels,
    /// Whether it is the footer rather than the header.
    pub footer: bool,
}

/// The header and footer of page `page` (from 0) of `pages`, shaped, in
/// the text of the Normal style at the size of Chinese Word's Header style.
/// `geometry` is the page's.
pub fn page_texts(
    doc: &Document,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
    geometry: &PageGeometry,
    page: usize,
    pages: usize,
) -> Vec<PageTextLine> {
    let context = Context {
        doc,
        fonts,
        text_system,
        width: geometry.content_width,
        height: geometry.content_height,
    };
    let props = RunProps {
        font_size: Some(PAGE_TEXT_PT),
        ..RunProps::default()
    };
    let style = context.text_style(&Paragraph::new(), &props);
    let (header, footer) = doc.header_footer().on_page(page);
    let mut lines = Vec::new();
    for (text, at_top) in [(header, true), (footer, false)] {
        let Some(text) = text else { continue };
        let shown = text.render(page + 1, pages);
        if shown.trim().is_empty() {
            continue;
        }
        let (shaped, runs) = context.shape_plain(&shown, &style);
        let width = shaped.width();
        let x = geometry.margin_left
            + match text.alignment {
                Alignment::Center => (geometry.content_width - width) / 2.,
                Alignment::Right => geometry.content_width - width,
                _ => px(0.),
            };
        let baseline = if at_top {
            geometry.header + shaped.ascent
        } else {
            geometry.height - geometry.footer - shaped.descent
        };
        lines.push(PageTextLine {
            text: shaped.text.clone(),
            piece: TextPiece::new(x, &shaped, runs),
            baseline,
            footer: !at_top,
        });
    }
    lines
}
