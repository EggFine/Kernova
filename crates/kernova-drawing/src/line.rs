//! Drawing lines: their dashes, their arrowheads, and lines made of several
//! side by side.

use crate::canvas::{Canvas, Paint, Stroke};
use crate::path::Path;
use crate::style::{Compound, Join, LineEnd, LineEndKind, Outline, points};

/// Points along a line, and whether it comes back to its start.
type Polyline = (Vec<(f32, f32)>, bool);

/// How near the straight pieces of a flattened curve stay to it, in points.
const TOLERANCE: f32 = 0.02;
/// Arrowheads of thin lines are as large as those of lines this wide, in
/// points, or they would be too small to see.
const LEAST_HEAD: f32 = 2.0;

/// An outline's width in points: one of no width is still drawn, as thin as
/// can be seen.
pub fn width(outline: &Outline) -> f32 {
    points(outline.width).max(0.25)
}

/// Strokes `path` as `outline` says, `ink` being its fill worked out.
pub(crate) fn draw(canvas: &mut dyn Canvas, path: &Path, outline: &Outline, ink: &Paint) {
    let width = width(outline);
    let has_ends = outline.head.kind != LineEndKind::None || outline.tail.kind != LineEndKind::None;
    let single = outline.compound == Compound::Single;
    let stroke = |line_width: f32| Stroke {
        width: line_width,
        cap: outline.cap,
        join: outline.join,
        // Dashes grow with the whole line, not with its parts.
        dashes: outline.dash.lengths().iter().map(|l| l * width).collect(),
    };
    if single && !has_ends {
        canvas.stroke(path, &stroke(width), ink);
        return;
    }

    let mut lines = path.flatten(TOLERANCE);
    let mut heads = Vec::new();
    if has_ends {
        for (line, closed) in &mut lines {
            if *closed {
                continue;
            }
            // Both heads are aimed before either cuts the line short.
            let tail = head(line, &outline.tail, width, true);
            let front = head(line, &outline.head, width, false);
            for (end, at_end) in [(front, false), (tail, true)] {
                if let Some(end) = end {
                    cut(line, end.covers, at_end);
                    heads.push(end);
                }
            }
        }
    }
    for (middle, share) in outline.compound.lines() {
        let mut together = Path::new();
        for line in &lines {
            let beside = beside(line, middle * width, outline.join);
            let mut one = Path::polyline(&beside.0);
            if beside.1 {
                one.close();
            }
            together.extend(&one);
        }
        if !together.is_empty() {
            canvas.stroke(&together, &stroke(share * width), ink);
        }
    }
    for head in &heads {
        if head.open {
            canvas.stroke(
                &head.path,
                &Stroke {
                    join: Join::Miter(10.0),
                    ..Stroke::new(width)
                },
                ink,
            );
        } else {
            canvas.fill(&head.path, ink);
        }
    }
}

/// Draws an outline around a shape rather than half over it, as a
/// picture's is.
pub(crate) fn draw_outside(canvas: &mut dyn Canvas, path: &Path, outline: &Outline, ink: &Paint) {
    let width = width(outline);
    if let Some(rect) = path.as_rect() {
        draw(canvas, &Path::rect(rect.grow(width / 2.0)), outline, ink);
        return;
    }
    let is_simple = outline.compound == Compound::Single;
    let Some(bounds) = path.bounds().filter(|_| is_simple) else {
        draw(canvas, path, outline, ink);
        return;
    };
    // Twice as wide, without the half that is over the shape.
    let mut around = Path::rect(bounds.grow(reach(outline) * 2.0 + 1.0));
    around.extend(path);
    canvas.push_clip(&around);
    canvas.stroke(
        path,
        &Stroke {
            width: width * 2.0,
            cap: outline.cap,
            join: outline.join,
            dashes: outline.dash.lengths().iter().map(|l| l * width).collect(),
        },
        ink,
    );
    canvas.pop();
}

/// How far lines reach beyond their path, at most: half their width, or an
/// arrowhead, or a pointed corner.
pub(crate) fn reach(outline: &Outline) -> f32 {
    let width = width(outline);
    let corner = match outline.join {
        Join::Miter(limit) => limit.clamp(1.0, 10.0),
        _ => 1.0,
    };
    let head = [outline.head, outline.tail]
        .iter()
        .filter(|end| end.kind != LineEndKind::None)
        .map(|end| end.width.widths().max(end.length.widths()) * width.max(LEAST_HEAD))
        .fold(0.0, f32::max);
    (width / 2.0 * corner * 1.42).max(head)
}

/// An end of a line, made.
struct Head {
    path: Path,
    /// Stroked, rather than filled.
    open: bool,
    /// How much of the line it takes the place of.
    covers: f32,
}

fn head(line: &[(f32, f32)], end: &LineEnd, width: f32, at_end: bool) -> Option<Head> {
    if end.kind == LineEndKind::None {
        return None;
    }
    let size = width.max(LEAST_HEAD);
    let (long, wide) = (end.length.widths() * size, end.width.widths() * size);
    let tip = if at_end {
        *line.last()?
    } else {
        *line.first()?
    };
    let from = along(line, long, at_end);
    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
    let length = dx.hypot(dy);
    if length < 1e-4 {
        return None;
    }
    let (ux, uy) = (dx / length, dy / length);
    // `back` from the tip against the line's direction, `side` across it.
    let at = |back: f32, side: f32| (tip.0 - ux * back - uy * side, tip.1 - uy * back + ux * side);
    let half = wide / 2.0;
    let (path, open, covers) = match end.kind {
        LineEndKind::None => return None,
        LineEndKind::Triangle => (
            Path::polygon(&[at(0.0, 0.0), at(long, half), at(long, -half)]),
            false,
            long * 0.95,
        ),
        LineEndKind::Stealth => (
            Path::polygon(&[
                at(0.0, 0.0),
                at(long, half),
                at(long * 0.6, 0.0),
                at(long, -half),
            ]),
            false,
            long * 0.55,
        ),
        LineEndKind::Diamond => (
            Path::polygon(&[
                at(-long / 2.0, 0.0),
                at(0.0, half),
                at(long / 2.0, 0.0),
                at(0.0, -half),
            ]),
            false,
            0.0,
        ),
        LineEndKind::Oval => {
            let turned = crate::Affine([ux, uy, -uy, ux, tip.0, tip.1]);
            (
                Path::ellipse(0.0, 0.0, long / 2.0, half).transformed(turned),
                false,
                0.0,
            )
        }
        LineEndKind::Arrow => {
            // The strokes' point, not their middle, touches the line's end.
            let point = width / 2.0 * (long.hypot(half) / half.max(0.1));
            (
                Path::polyline(&[
                    at(long + point, half),
                    at(point, 0.0),
                    at(long + point, -half),
                ]),
                true,
                point,
            )
        }
    };
    Some(Head { path, open, covers })
}

/// The point `distance` along the line from its end or its start, or the
/// line's other end if it is shorter.
fn along(line: &[(f32, f32)], distance: f32, from_end: bool) -> (f32, f32) {
    let points: Vec<(f32, f32)> = if from_end {
        line.iter().rev().copied().collect()
    } else {
        line.to_vec()
    };
    let mut left = distance;
    for pair in points.windows(2) {
        let length = (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1);
        if length >= left && length > 0.0 {
            let t = left / length;
            return (
                pair[0].0 + (pair[1].0 - pair[0].0) * t,
                pair[0].1 + (pair[1].1 - pair[0].1) * t,
            );
        }
        left -= length;
    }
    points.last().copied().unwrap_or_default()
}

/// Takes `distance` off one end of the line.
fn cut(line: &mut Vec<(f32, f32)>, distance: f32, at_end: bool) {
    if distance <= 0.0 {
        return;
    }
    if at_end {
        line.reverse();
    }
    let mut left = distance;
    while line.len() > 1 {
        let (a, b) = (line[0], line[1]);
        let length = (b.0 - a.0).hypot(b.1 - a.1);
        if length > left {
            let t = left / length;
            line[0] = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            break;
        }
        left -= length;
        line.remove(0);
    }
    if at_end {
        line.reverse();
    }
}

/// The line `offset` to the right of another as it runs, its corners
/// meeting.
fn beside((line, closed): &Polyline, offset: f32, join: Join) -> Polyline {
    let mut points: Vec<(f32, f32)> = line.clone();
    points.dedup_by(|a, b| (a.0 - b.0).hypot(a.1 - b.1) < 1e-4);
    if *closed && points.len() > 1 {
        let (first, last) = (points[0], points[points.len() - 1]);
        if (first.0 - last.0).hypot(first.1 - last.1) < 1e-4 {
            points.pop();
        }
    }
    if offset == 0.0 || points.len() < 2 {
        return (points, *closed);
    }
    let count = points.len();
    let normal = |a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy).max(1e-9);
        (-dy / length, dx / length)
    };
    let most = match join {
        Join::Miter(limit) => limit.max(1.0),
        _ => 4.0,
    };
    let moved = (0..count)
        .map(|i| {
            let at = points[i];
            let before = (i > 0 || *closed).then(|| normal(points[(i + count - 1) % count], at));
            let after = (i + 1 < count || *closed).then(|| normal(at, points[(i + 1) % count]));
            let (nx, ny) = match (before, after) {
                (Some(a), Some(b)) => {
                    // Along the corner's middle, far enough for both sides.
                    let (sx, sy) = (a.0 + b.0, a.1 + b.1);
                    let square = (sx * sx + sy * sy) / 2.0;
                    let grow = (1.0 / square.max(1e-3)).min(most);
                    (sx * grow, sy * grow)
                }
                (Some(n), None) | (None, Some(n)) => n,
                (None, None) => (0.0, 0.0),
            };
            (at.0 + nx * offset, at.1 + ny * offset)
        })
        .collect();
    (moved, *closed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_beside_a_square_is_a_smaller_square() {
        let square = (
            vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
            true,
        );
        // Clockwise as seen, so its right hand side is inside.
        let (points, closed) = beside(&square, 2.0, Join::Miter(8.0));
        assert!(closed);
        for (at, wanted) in points
            .iter()
            .zip([(2.0, 2.0), (8.0, 2.0), (8.0, 8.0), (2.0, 8.0)])
        {
            assert!((at.0 - wanted.0).abs() < 1e-3 && (at.1 - wanted.1).abs() < 1e-3);
        }
    }

    #[test]
    fn a_line_is_cut_short_from_either_end() {
        let mut line = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
        cut(&mut line, 12.0, true);
        assert_eq!(line, [(0.0, 0.0), (8.0, 0.0)]);
        cut(&mut line, 3.0, false);
        assert_eq!(line, [(3.0, 0.0), (8.0, 0.0)]);
        cut(&mut line, 30.0, false);
        assert_eq!(line.len(), 1);
    }

    #[test]
    fn a_head_points_the_way_the_line_goes() {
        let line = vec![(0.0, 0.0), (100.0, 0.0)];
        let end = LineEnd::from(LineEndKind::Triangle);
        let head = head(&line, &end, 4.0, true).unwrap();
        let bounds = head.path.bounds().unwrap();
        assert_eq!((bounds.x, bounds.right()), (88.0, 100.0));
        assert_eq!((bounds.y, bounds.bottom()), (-6.0, 6.0));
    }
}
