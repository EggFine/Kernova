//! Painting the text of a layout in a window, at any zoom.

use crate::layout::TextPiece;
use gpui_kit::{App, TextAlign, TransformationMatrix, fill, point, px, size};
use gpui_kit::{Bounds, Hsla, Pixels, Point, StrikethroughStyle, UnderlineStyle, Window};
use std::ops::Range;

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
pub(crate) fn paint_piece(
    piece: &TextPiece,
    paragraph: &str,
    at: Point<Pixels>,
    zoom: f32,
    window: &mut Window,
    cx: &mut App,
) {
    paint_piece_on(piece, paragraph, at, zoom, None, window, cx);
}
pub(crate) fn paint_piece_on(
    piece: &TextPiece,
    paragraph: &str,
    at: Point<Pixels>,
    zoom: f32,
    ground: Option<Hsla>,
    window: &mut Window,
    cx: &mut App,
) {
    if piece.width_scale != 1. {
        // Reuse the exact glyphs chosen by the layout engine, including
        // fallback faces and justification. GPUI supplies the color spans.
        let mut runs = piece.runs.clone();
        for r in &mut runs {
            if let Some(bg) = ground {
                r.color = crate::legible::legible(r.color, r.background_color.unwrap_or(bg));
            }
            r.underline = None;
            r.strikethrough = None;
        }
        let mut line = window.text_system().shape_line(
            piece.text(paragraph).to_owned().into(),
            piece.glyphs.font_size,
            &runs,
            None,
        );
        *line = std::sync::Arc::new(piece.before_stretch(zoom, true));
        let factor = piece.width_scale;
        let matrix = TransformationMatrix {
            rotation_scale: [[factor, 0.], [0., 1.]],
            translation: [f32::from(at.x) * window.scale_factor() * (1. - factor), 0.],
        };
        let _ = line.paint_transformed(
            point(at.x, at.y - line.ascent),
            line.ascent + line.descent,
            TextAlign::Left,
            None,
            matrix,
            window,
            cx,
        );
    } else {
        paint_glyphs(piece, at, zoom, ground, window);
    }
    paint_lines(piece, at, zoom, ground, window);
}

fn paint_glyphs(
    piece: &TextPiece,
    at: Point<Pixels>,
    zoom: f32,
    ground: Option<Hsla>,
    window: &mut Window,
) {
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
                let mut color = colors.of(glyph.index);
                if let Some(bg) = ground {
                    let paper = piece
                        .runs
                        .get(colors.run)
                        .and_then(|r| r.background_color)
                        .unwrap_or(bg);
                    color = crate::legible::legible(color, paper);
                }
                window.paint_glyph(origin, run.font_id, glyph.id, font_size, color)
            };
        }
    }
}

fn paint_lines(
    piece: &TextPiece,
    at: Point<Pixels>,
    zoom: f32,
    ground: Option<Hsla>,
    window: &mut Window,
) {
    let lined = |run: &gpui_kit::TextRun| run.underline.is_some() || run.strikethrough.is_some();
    if !piece.runs.iter().any(lined) {
        return;
    }
    let thickness = |thickness: Pixels| thickness * zoom.max(1.0);
    for (x, style) in piece.stretches(|run| run.underline) {
        let y = at.y + piece.glyphs.descent * zoom * 0.618;
        let style = UnderlineStyle {
            color: style
                .color
                .map(|ink| ground.map_or(ink, |bg| crate::legible::legible(ink, bg))),
            thickness: thickness(style.thickness),
            ..style
        };
        for (x, down) in lines_along(piece, x) {
            let start = point(at.x + x.start * zoom, y + down * zoom);
            window.paint_underline(start, (x.end - x.start) * zoom, &style);
        }
    }
    for (x, style) in piece.stretches(|run| run.strikethrough) {
        let y = at.y - piece.glyphs.ascent * zoom * 0.25;
        let style = StrikethroughStyle {
            color: style
                .color
                .map(|ink| ground.map_or(ink, |bg| crate::legible::legible(ink, bg))),
            thickness: thickness(style.thickness),
        };
        for (x, down) in lines_along(piece, x) {
            let start = point(at.x + x.start * zoom, y + down * zoom);
            window.paint_strikethrough(start, (x.end - x.start) * zoom, &style);
        }
    }
}

/// The lines under or through a stretch of a piece, and how far down each
/// is: one, and another below it where text was moved.
pub(crate) fn lines_along(
    piece: &TextPiece,
    x: Range<Pixels>,
) -> impl Iterator<Item = (Range<Pixels>, Pixels)> {
    let moved = piece.moved_stretches().filter_map({
        let x = x.clone();
        move |moved| {
            let moved = moved.start.max(x.start)..moved.end.min(x.end);
            (moved.start < moved.end).then_some((moved, SECOND_LINE))
        }
    });
    std::iter::once((x, px(0.))).chain(moved)
}

/// How far below the first line of moved text its second one is.
const SECOND_LINE: Pixels = px(2.5);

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
