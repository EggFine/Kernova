//! What is on the page already, for labels to keep clear of.

use crate::picture::{Ink, Mark, Part};
use kernova_drawing::style::Fill;
use kernova_drawing::{Path, Rect};

type Place = (f32, f32);

/// The most stretches of lines that are looked at for each label.
const MOST_LINES: usize = 4000;

#[derive(Clone, Default)]
pub(crate) struct Taken {
    /// Words and dots.
    boxes: Vec<Rect>,
    lines: Vec<(Place, Place)>,
}

impl Taken {
    /// Takes in what some marks cover: words, dots and lines, but not the
    /// bodies labels belong on, nor gridlines.
    pub fn add(&mut self, marks: &[Mark]) {
        for mark in marks {
            match (&mark.ink, mark.part) {
                (Ink::Text { .. }, _) => {
                    if let Some(at) = mark.bounds() {
                        self.boxes.push(ink_of(at));
                    }
                }
                (
                    Ink::Shape {
                        path,
                        fill: Fill::None,
                        line: Some(_),
                        ..
                    },
                    Part::Series(_) | Part::Trendline(..) | Part::SeriesLines(_),
                ) => self.add_line(path),
                (Ink::Shape { path, .. }, Part::Point(..)) => {
                    let dot = path.bounds().filter(|at| at.width.max(at.height) < 12.0);
                    if let Some(at) = dot {
                        self.boxes.push(at);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn add_words(&mut self, at: Rect) {
        self.boxes.push(at);
    }

    fn add_line(&mut self, path: &Path) {
        for (points, closed) in path.flatten(1.0) {
            let last = closed.then(|| (points[points.len() - 1], points[0]));
            let pairs = points.windows(2).map(|pair| (pair[0], pair[1]));
            for pair in pairs.chain(last) {
                if self.lines.len() < MOST_LINES {
                    self.lines.push(pair);
                }
            }
        }
    }

    /// How much is under a label: nothing at 0, all of it words at 1.
    pub fn under(&self, label: Rect) -> f32 {
        let own = (label.width * label.height).max(1e-3);
        let words: f32 = self
            .boxes
            .iter()
            .map(|at| {
                let wide = label.right().min(at.right()) - label.x.max(at.x);
                let high = label.bottom().min(at.bottom()) - label.y.max(at.y);
                if wide > 0.0 && high > 0.0 {
                    (wide * high / own.min(at.width * at.height).max(1e-3)).max(0.2)
                } else {
                    0.0
                }
            })
            .sum();
        let around = label.width + label.height;
        let lines: f32 = self
            .lines
            .iter()
            .map(|(a, b)| stretch_in(*a, *b, label))
            .sum();
        words + lines / around.max(1e-3) * 0.8
    }
}

/// Where the letters of a line of text are, without the room above and
/// below them.
pub(crate) fn ink_of(line: Rect) -> Rect {
    let room = line.height * 0.18;
    Rect::new(line.x, line.y + room, line.width, line.height - 2.0 * room)
}

/// How much of a line is inside a box.
fn stretch_in((ax, ay): Place, (bx, by): Place, at: Rect) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for (start, step, low, high) in [(ax, dx, at.x, at.right()), (ay, dy, at.y, at.bottom())] {
        if step.abs() < 1e-6 {
            if start < low || start > high {
                return 0.0;
            }
            continue;
        }
        let (a, b) = ((low - start) / step, (high - start) / step);
        from = from.max(a.min(b));
        to = to.min(a.max(b));
    }
    (to - from).max(0.0) * dx.hypot(dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_counts_as_far_as_it_is_inside() {
        let at = Rect::new(10.0, 10.0, 20.0, 10.0);
        assert_eq!(stretch_in((0.0, 15.0), (40.0, 15.0), at), 20.0);
        assert_eq!(stretch_in((0.0, 5.0), (40.0, 5.0), at), 0.0);
        assert!((stretch_in((0.0, 15.0), (12.0, 15.0), at) - 2.0).abs() < 1e-4);
        let mut taken = Taken::default();
        assert_eq!(taken.under(at), 0.0);
        taken.add_words(Rect::new(15.0, 12.0, 5.0, 5.0));
        assert_eq!(taken.under(at), 1.0);
    }
}
