//! Charts of more points than there are dots to show them on. What falls
//! on the same dots is drawn once, so that a series of a hundred thousand
//! points takes no longer to draw than one of a thousand, and looks the
//! same.

use crate::picture::{Ink, Mark, Part, SeriesAt};
use kernova_drawing::style::Fill;
use kernova_drawing::{Path, Rect, Segment};
use std::collections::HashSet;

/// Lines of fewer points and groups of fewer marks are drawn as they are.
const MANY: usize = 1_200;

/// What is this close together, in points, cannot be told apart: less than
/// a dot, and little more than half the width of the thinnest line.
const SLOT: f32 = 0.5;

/// A line through more points than this is drawn straight from one to the
/// next: they are too close for its curves to be seen.
pub(crate) const MOST_SMOOTH: usize = 2_000;

#[cfg(test)]
thread_local! {
    /// Draws everything, to see what leaving some of it out changes.
    static ALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Leaves out of what a group drew all that shows no difference.
pub(crate) fn thin(marks: &mut Vec<Mark>) {
    #[cfg(test)]
    if ALL.get() {
        return;
    }
    for mark in marks.iter_mut() {
        if let Ink::Shape { path, .. } = &mut mark.ink
            && path.segments.len() > MANY
        {
            path.segments = fewer(&path.segments);
        }
    }
    if marks.len() > MANY {
        let bars = merged(std::mem::take(marks));
        *marks = uncovered(bars);
    }
}

fn slot(x: f32) -> i32 {
    (x / SLOT).floor() as i32
}

/// The points of a line that lie over each other, as it goes on: the
/// highest and the lowest of them are kept, in their order.
#[derive(Default)]
struct Run {
    points: Vec<(f32, f32)>,
}

impl Run {
    fn holds(&self, x: f32) -> bool {
        self.points.first().is_some_and(|at| slot(at.0) == slot(x))
    }

    fn end(&mut self, out: &mut Vec<Segment>) {
        let points = std::mem::take(&mut self.points);
        if points.len() <= 2 {
            out.extend(points.iter().map(|(x, y)| Segment::LineTo(*x, *y)));
            return;
        }
        let at = |better: fn(f32, f32) -> bool| {
            let ends = points.iter().enumerate();
            let best = ends.reduce(|best, one| if better(one.1.1, best.1.1) { one } else { best });
            best.map_or(0, |(at, _)| at)
        };
        let mut kept = [at(|a, b| a < b), at(|a, b| a > b)];
        kept.sort_unstable();
        for (i, one) in kept.iter().enumerate() {
            if i == 0 || kept[i - 1] != *one {
                let (x, y) = points[*one];
                out.push(Segment::LineTo(x, y));
            }
        }
    }
}

fn fewer(segments: &[Segment]) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut run = Run::default();
    for segment in segments {
        if let Segment::LineTo(x, y) = *segment {
            if !run.holds(x) {
                run.end(&mut out);
            }
            run.points.push((x, y));
        } else {
            run.end(&mut out);
            out.push(*segment);
        }
    }
    run.end(&mut out);
    out
}

/// Which series a mark for one of its points is of.
fn series_of(mark: &Mark) -> Option<SeriesAt> {
    match mark.part {
        Part::Point(series, _) => Some(series),
        // Several of them already.
        Part::Series(series) => Some(series),
        _ => None,
    }
}

/// The box of a mark that is a bar: four corners along the axes.
fn bar(mark: &Mark) -> Option<Rect> {
    let Ink::Shape { path, effects, .. } = &mark.ink else {
        return None;
    };
    let [
        Segment::MoveTo(ax, ay),
        Segment::LineTo(bx, by),
        Segment::LineTo(cx, cy),
        Segment::LineTo(dx, dy),
        Segment::Close,
    ] = path.segments[..]
    else {
        return None;
    };
    let upright = ay == by && bx == cx && cy == dy && dx == ax;
    (upright && effects.is_none())
        .then(|| Rect::new(ax.min(bx), ay.min(cy), (ax - bx).abs(), (ay - cy).abs()))
}

/// Whether two marks are filled and lined alike, in one colour.
fn alike(a: &Mark, b: &Mark) -> bool {
    match (&a.ink, &b.ink) {
        (
            Ink::Shape { fill, line, .. },
            Ink::Shape {
                fill: other,
                line: other_line,
                ..
            },
        ) => matches!(fill, Fill::Solid(_)) && fill == other && line == other_line,
        _ => false,
    }
}

/// Makes one bar of those of a series that follow each other within a dot.
fn merged(marks: Vec<Mark>) -> Vec<Mark> {
    let mut out: Vec<Mark> = Vec::new();
    // The box of the last, if others can go into it, and which way the bars
    // stand.
    let mut last: Option<(Rect, bool)> = None;
    for mark in marks {
        let own = bar(&mark).and_then(|at| {
            let upright = at.width < SLOT;
            (upright || at.height < SLOT).then_some((at, upright))
        });
        if let (Some((at, upright)), Some((before, was)), Some(back)) = (own, last, out.last_mut())
            && was == upright
            && series_of(back).is_some()
            && series_of(back) == series_of(&mark)
            && alike(back, &mark)
        {
            let same = match upright {
                true => slot(at.x) == slot(before.x),
                false => slot(at.y) == slot(before.y),
            };
            if same {
                let whole = around(before, at);
                if let (Ink::Shape { path, .. }, Some(series)) = (&mut back.ink, series_of(&mark)) {
                    *path = Path::rect(whole);
                    back.part = Part::Series(series);
                    back.clip = back.clip.or(mark.clip);
                }
                last = Some((whole, upright));
                continue;
            }
        }
        last = own;
        out.push(mark);
    }
    out
}

fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let (right, bottom) = (a.right().max(b.right()), a.bottom().max(b.bottom()));
    Rect::new(x, y, right - x, bottom - y)
}

/// Leaves out markers that a later one of their series covers.
fn uncovered(marks: Vec<Mark>) -> Vec<Mark> {
    let mut seen: HashSet<(SeriesAt, i32, i32)> = HashSet::new();
    let mut kept: Vec<Mark> = Vec::new();
    for mark in marks.into_iter().rev() {
        let place = match (&mark.part, &mark.ink) {
            (Part::Point(series, _), Ink::Shape { path, effects, .. }) if effects.is_none() => {
                let at = path.bounds().filter(|_| bar(&mark).is_none());
                at.map(|at| {
                    let (x, y) = (at.x + at.width / 2.0, at.y + at.height / 2.0);
                    let cell = (at.width.max(at.height) / 4.0).max(SLOT);
                    (
                        *series,
                        (x / cell).round() as i32,
                        (y / cell).round() as i32,
                    )
                })
            }
            _ => None,
        };
        if place.is_none_or(|place| seen.insert(place)) {
            kept.push(mark);
        }
    }
    kept.reverse();
    kept
}

#[cfg(test)]
mod tests {
    use crate::model::{Categories, Name, Numbers};
    use crate::{Chart, ChartKind, Env, Phrases, PlainNumerals, Table};
    use kernova_drawing::canvas::{Font, Fonts, TextSize};
    use kernova_drawing::raster::RasterCanvas;
    use kernova_drawing::{Affine, NoPictures, Palette, Scene};

    struct Even;

    impl Fonts for Even {
        fn measure(&self, text: &str, font: &Font) -> TextSize {
            TextSize {
                width: text.chars().count() as f32 * font.size * 0.5,
                ascent: font.size * 0.8,
                descent: font.size * 0.2,
            }
        }
    }

    /// The marks and the dots of a chart of many points.
    fn drawn(kind: ChartKind, points: usize) -> (usize, Vec<u8>) {
        let wave = |i: usize, s: usize| {
            let x = i as f64 / points as f64 * 12.0 + s as f64;
            // Mostly smooth, and now and then a single point far off.
            let off = if i % 9_973 == 17 { 6.0 } else { 0.0 };
            x.sin() * 3.0 + 5.0 + off + (i * 7919 % 101) as f64 / 200.0
        };
        let table = Table {
            categories: Categories::names((0..points).map(|i| i.to_string())),
            series: (0..2)
                .map(|s| {
                    let values = Numbers::new((0..points).map(|i| wave(i, s)));
                    (Name::from(format!("s{s}")), values)
                })
                .collect(),
        };
        let palette = Palette::default();
        let env = Env {
            fonts: &Even,
            numerals: &PlainNumerals,
            family: "",
            east_asian: "",
            phrases: &Phrases::chinese(),
            palette: &palette,
        };
        let picture = Chart::new(kind, &table, 9.0).lay_out(360.0, 216.0, &env);
        let mut canvas = RasterCanvas::new(720, 432, Affine::scale(2.0, 2.0)).unwrap();
        let scene = Scene {
            palette: &palette,
            pictures: &NoPictures,
            kept: None,
        };
        picture.draw(&mut canvas, &scene);
        let dots = canvas.finish().unwrap().dots().to_vec();
        (picture.marks.len(), dots)
    }

    /// How much two pictures differ, as a share of all there could be.
    fn difference(a: &[u8], b: &[u8]) -> f64 {
        let apart = a.iter().zip(b).map(|(a, b)| f64::from(a.abs_diff(*b)));
        apart.sum::<f64>() / (a.len() as f64 * 255.0)
    }

    #[test]
    fn many_points_look_the_same_as_few_marks() {
        for (kind, most) in [
            // Bars far thinner than a dot are faint each, and full
            // together.
            (ChartKind::ColumnClustered, 0.1),
            (ChartKind::ColumnStacked, 0.1),
            (ChartKind::BarClustered, 0.1),
            (ChartKind::Line, 0.01),
            (ChartKind::AreaStacked, 0.01),
            (ChartKind::Scatter, 0.01),
        ] {
            let (marks, few) = drawn(kind, 6_000);
            assert!(marks < 7_000, "{kind:?}: {marks}");
            super::ALL.set(true);
            let (_, all) = drawn(kind, 6_000);
            super::ALL.set(false);
            let difference = difference(&few, &all);
            assert!(difference < most, "{kind:?}: {difference}");
        }
    }
}
