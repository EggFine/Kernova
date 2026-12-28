//! A sample of a style: a few lines of a document in it, between others,
//! laid out and drawn as the pages are.

use crate::fonts::FontBook;
use crate::layout::DocumentLayout;
use crate::paint_text::{paint_highlights, paint_piece};
use gpui_kit::{
    Bounds, ContentMask, IntoElement, Pixels, Point, Styled as _, Window, canvas, fill, point, px,
    white,
};
use kernova_document::{
    BlockId, Color, Document, Paragraph, Run, RunProps, Style, StyleId, StyleKind,
};
use std::rc::Rc;

/// How large the sample is of what it would be on a page at 100%.
const ZOOM: f32 = 0.62;
/// From the sample's sides to its text.
const INSET: Pixels = px(14.);

const BEFORE: &str = "前一段落";
const AFTER: &str = "下一段落";
const SAMPLE: &str =
    "微软卓越 AaBbCc 这里是用这个样式写的一段文字，看看它的字体、大小、颜色和间距合不合适。";

fn in_format(text: &str, props: RunProps) -> Paragraph {
    let mut paragraph = Paragraph::new();
    paragraph.runs = vec![Run::styled(text, props)];
    paragraph
}

/// The document a sample shows: `style` in it as `doc` would have it.
fn sample_document(doc: &Document, style: &Style) -> Document {
    let mut builder = Document::builder();
    builder.styles = doc.styles().clone();
    builder.styles.insert(style.clone());
    builder.theme = doc.theme().clone();
    let around = |text: &str| {
        let faint = RunProps {
            color: Some(Color::rgb(0xB0, 0xB0, 0xB0)),
            ..RunProps::default()
        };
        in_format(&text.repeat(14), faint)
    };
    let sample = match style.kind {
        StyleKind::Paragraph => Paragraph::with_text(SAMPLE).with_style(style.id.clone()),
        StyleKind::Character => {
            let text = RunProps {
                style: Some(style.id.clone()),
                ..RunProps::default()
            };
            in_format(SAMPLE, text).with_style(StyleId::NORMAL)
        }
    };
    builder.push(around(BEFORE));
    builder.push(sample);
    builder.push(around(AFTER));
    builder.build()
}

/// A sample of `style`, which need not be in `doc` or be there as it is: on
/// white paper, as wide and as tall as its owner makes it.
pub fn style_sample(doc: &Document, style: &Style, fonts: FontBook) -> impl IntoElement + use<> {
    let sample = Rc::new(sample_document(doc, style));
    canvas(
        move |bounds, window, _| {
            let width = (bounds.size.width - INSET * 2.).max(px(1.)) / ZOOM;
            let shown = sample.blocks()[1].id;
            let text_system = window.text_system();
            let layout = DocumentLayout::of_body(&sample, width, &fonts, text_system);
            (layout, shown)
        },
        |bounds, (layout, shown), window, cx| paint(&layout, shown, bounds, window, cx),
    )
    .size_full()
}

fn paint(
    layout: &DocumentLayout,
    shown: BlockId,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    window.paint_quad(fill(bounds, white()));
    let lines = &layout.pages[0].lines;
    // The sample itself is in the middle, or starts at the top if it is
    // taller than there is room for.
    let mut own = lines.iter().filter(|line| line.block == shown);
    let first = own.next();
    let last = own.next_back().or(first);
    let (Some(first), Some(last)) = (first, last) else {
        return;
    };
    let (top, bottom) = (first.at.y, last.at.y + last.layout().height);
    let room = bounds.size.height / ZOOM;
    let up = (top - ((room - (bottom - top)) / 2.).max(px(4.))).max(px(0.));
    let at = |place: Point<Pixels>| -> Point<Pixels> {
        bounds.origin + point(INSET + place.x * ZOOM, (place.y - up) * ZOOM)
    };
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        for line in lines {
            let text = line.layout();
            for piece in &text.pieces {
                let start = at(point(
                    line.at.x + text.left + piece.x,
                    line.at.y + text.baseline - piece.baseline_shift,
                ));
                paint_highlights(piece, start, ZOOM, window);
                paint_piece(piece, &line.paragraph.text, start, ZOOM, window, cx);
            }
        }
    });
}
