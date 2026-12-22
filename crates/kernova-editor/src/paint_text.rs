//! Painting the text of a layout in a window, at any zoom.

use crate::layout::TextPiece;
use gpui_kit::{Bounds, Hsla, Pixels, Point, StrikethroughStyle, UnderlineStyle, Window};
use gpui_kit::{fill, point, px, size};

/// Paints what is behind a piece of text: its highlights. `at` is where its
/// baseline starts.
pub(crate) fn paint_highlights(
    piece: &TextPiece,
    at: Point<Pixels>,
    zoom: f32,
    window: &mut Window,
) {
    if piece.runs.iter().all(|run| run.background_color.is_none()) {
        return;
    }
    let (ascent, descent) = (piece.glyphs.ascent * zoom, piece.glyphs.descent * zoom);
    for (x, color) in piece.stretches(|run| run.background_color) {
        let bounds = Bounds::new(
            point(at.x + x.start * zoom, at.y - ascent),
            size((x.end - x.start) * zoom, ascent + descent),
        );
        window.paint_quad(fill(bounds, color));
    }
}

/// Paints a piece of text without its highlights. `at` is where its baseline
/// starts.
pub(crate) fn paint_piece(piece: &TextPiece, at: Point<Pixels>, zoom: f32, window: &mut Window) {
    let font_size = piece.glyphs.font_size * zoom;
    let mut colors = Colors {
        piece,
        run: 0,
        start: 0,
    };
    for run in &piece.glyphs.runs {
        for glyph in run.glyphs.iter() {
            let origin = at + glyph.position * zoom;
            // A glyph that its font cannot draw is left out, as GPUI does.
            let _ = if glyph.is_emoji {
                window.paint_emoji(origin, run.font_id, glyph.id, font_size)
            } else {
                let color = colors.of(glyph.index);
                window.paint_glyph(origin, run.font_id, glyph.id, font_size, color)
            };
        }
    }
    let lined = |run: &gpui_kit::TextRun| run.underline.is_some() || run.strikethrough.is_some();
    if !piece.runs.iter().any(lined) {
        return;
    }
    let thickness = |thickness: Pixels| thickness * zoom.max(1.0);
    for (x, style) in piece.stretches(|run| run.underline) {
        let y = at.y + piece.glyphs.descent * zoom * 0.618;
        let style = UnderlineStyle {
            thickness: thickness(style.thickness),
            ..style
        };
        let width = (x.end - x.start) * zoom;
        window.paint_underline(point(at.x + x.start * zoom, y), width, &style);
    }
    for (x, style) in piece.stretches(|run| run.strikethrough) {
        let y = at.y - piece.glyphs.ascent * zoom * 0.25;
        let style = StrikethroughStyle {
            thickness: thickness(style.thickness),
            ..style
        };
        let width = (x.end - x.start) * zoom;
        window.paint_strikethrough(point(at.x + x.start * zoom, y), width, &style);
    }
}

/// The color of each glyph of a piece, asked for from its start to its end.
struct Colors<'a> {
    piece: &'a TextPiece,
    run: usize,
    /// The offset the run starts at.
    start: usize,
}

impl Colors<'_> {
    fn of(&mut self, offset: usize) -> Hsla {
        if offset < self.start {
            (self.run, self.start) = (0, 0);
        }
        let runs = &self.piece.runs;
        while self.run + 1 < runs.len() && offset >= self.start + runs[self.run].len {
            self.start += runs[self.run].len;
            self.run += 1;
        }
        runs.get(self.run)
            .map_or(gpui_kit::black(), |run| run.color)
    }
}

/// The thinnest line that shows, one screen pixel, or more when zoomed in.
pub(crate) fn hairline(zoom: f32) -> Pixels {
    px(1.) * zoom.max(1.0)
}
