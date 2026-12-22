//! Shaped text as the text boxes of slides hold it: pieces painted as units.

use gpui_kit::{Pixels, ShapedLine, TextRun};
use std::ops::Range;

/// A shaped piece of a line, painted as a unit.
#[derive(Clone, Debug)]
pub struct Fragment {
    /// Start, relative to the line's left edge.
    pub x: Pixels,
    pub shaped: ShapedLine,
    /// Raises the fragment above the baseline (superscript) or below it.
    pub baseline_shift: Pixels,
    /// The fragment's text runs: their colors, highlights and lines, for
    /// drawing it other than on screen, as in a PDF.
    pub runs: Vec<TextRun>,
}

impl Fragment {
    pub fn ascent(&self) -> Pixels {
        self.shaped.ascent
    }

    pub fn descent(&self) -> Pixels {
        self.shaped.descent
    }
}

/// The runs covering `range` of the text that `runs` cover.
pub(crate) fn slice_runs(runs: &[TextRun], range: Range<usize>) -> Vec<TextRun> {
    let mut sliced = Vec::new();
    let mut at = 0;
    for run in runs {
        let (from, to) = (at.max(range.start), (at + run.len).min(range.end));
        if from < to {
            sliced.push(TextRun {
                len: to - from,
                ..run.clone()
            });
        }
        at += run.len;
    }
    sliced
}

/// The x position of each character boundary in a shaped segment, ending
/// with its width.
pub(crate) fn char_xs(shaped: &ShapedLine, text: &str) -> Vec<f32> {
    let mut glyphs: Vec<(usize, f32)> = shaped
        .runs
        .iter()
        .flat_map(|run| {
            run.glyphs
                .iter()
                .map(|glyph| (glyph.index, f32::from(glyph.position.x)))
        })
        .collect();
    glyphs.sort_by_key(|glyph| glyph.0);
    let width = f32::from(shaped.width());
    let mut xs = Vec::with_capacity(text.len() + 1);
    let mut next = 0;
    for (offset, _) in text.char_indices() {
        while next < glyphs.len() && glyphs[next].0 < offset {
            next += 1;
        }
        xs.push(glyphs.get(next).map_or(width, |glyph| glyph.1));
    }
    xs.push(width);
    // Keep positions from going backwards when glyphs overlap.
    for i in 1..xs.len() {
        if xs[i] < xs[i - 1] {
            xs[i] = xs[i - 1];
        }
    }
    xs
}
