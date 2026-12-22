//! Headers and footers.

use super::{Context, Scale, pages::PageGeometry};
use crate::fonts::FontBook;
use gpui_kit::{Pixels, ShapedLine, TextRun, WindowTextSystem, px};
use kernova_document::{Alignment, Document, Paragraph, RunProps};

/// Font size of headers and footers: 小五, as Chinese Word's Header style.
pub const PAGE_TEXT_PT: f32 = 9.0;
/// A page's header or footer, shaped.
#[derive(Clone, Debug)]
pub struct PageTextLine {
    /// Where the text starts, from the page's left edge.
    pub x: Pixels,
    /// Its baseline, from the page's top edge.
    pub baseline: Pixels,
    pub shaped: ShapedLine,
    pub runs: Vec<TextRun>,
    /// Whether it is the footer rather than the header.
    pub footer: bool,
}

/// The header and footer of page `page` (from 0) of `pages`, shaped, in
/// the text of the Normal style at the size of Chinese Word's Header style.
pub fn page_texts(
    doc: &Document,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
    scale: Scale,
    page: usize,
    pages: usize,
) -> Vec<PageTextLine> {
    let geometry = PageGeometry::new(doc.page(), scale);
    let context = Context {
        doc,
        fonts,
        text_system,
        scale,
        content_width: geometry.content_width,
        content_height: geometry.content_height,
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
            x,
            baseline,
            shaped,
            runs,
            footer: !at_top,
        });
    }
    lines
}
