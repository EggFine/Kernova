//! Pies, doughnuts, and pies with a second pie or bar.

use super::Drawing;
use crate::labels::{self, Anchor, Lying};
use crate::layout::{Layout, push_shape};
use crate::look;
use crate::model::{Group, Pie, PieOfPie, Series, Split};
use crate::picture::{Ink, Mark, Part};
use crate::solid;
use kernova_drawing::style::{Effects, Fill, Gradient, GradientShape, Stop};
use kernova_drawing::{Affine, Color, Path, Rect};

/// One slice, its angles in degrees clockwise from the top.
struct Slice {
    point: usize,
    from: f32,
    sweep: f32,
}

/// The size of each point of a pie: values below zero count as far.
fn sizes(series: &Series) -> Vec<f64> {
    (0..series.values.values.len())
        .map(|i| series.values.get(i).unwrap_or(0.0).abs())
        .collect()
}

fn slices(sizes: &[(usize, f64)], start: f32) -> Vec<Slice> {
    let whole: f64 = sizes.iter().map(|(_, size)| size).sum();
    if whole <= 0.0 {
        return Vec::new();
    }
    let mut so_far = 0.0;
    sizes
        .iter()
        .map(|(point, size)| {
            let from = start + (so_far / whole * 360.0) as f32;
            so_far += size;
            Slice {
                point: *point,
                from,
                sweep: (size / whole * 360.0) as f32,
            }
        })
        .collect()
}

fn explosion(series: &Series, point: usize) -> f32 {
    series
        .points
        .get(&(point as u32))
        .and_then(|point| point.explosion)
        .unwrap_or(series.explosion)
        .clamp(0.0, 4.0)
}

/// Draws slices about a middle. `room` is how far they reach when they are
/// pulled out.
#[allow(clippy::too_many_arguments)]
fn ring(
    layout: &Layout,
    drawing: &mut Drawing,
    s: usize,
    slices: &[Slice],
    (cx, cy): (f32, f32),
    inner: f32,
    outer: f32,
    lone: bool,
) {
    let group: &Group = drawing.group;
    let series = &group.series[s];
    let whole = Rect::new(cx - outer, cy - outer, outer * 2.0, outer * 2.0);
    for slice in slices {
        let away = explosion(series, slice.point) * if lone { outer } else { 0.0 };
        let middle = (slice.from + slice.sweep / 2.0 - 90.0).to_radians();
        let (sin, cos) = middle.sin_cos();
        let (x, y) = (cx + cos * away, cy + sin * away);
        if slice.sweep > 0.0 {
            let path = Path::ring_slice(x, y, inner, outer, slice.from - 90.0, slice.sweep);
            let (fill, line, effects) =
                look::body(layout.chart, group, series, Some(slice.point), false);
            let part = Part::Point(drawing.at(s), slice.point);
            drawing.boxed(part, path, Some(whole), fill, line, effects);
        }
        drawing.anchor(
            s,
            slice.point,
            Anchor::Slice {
                x,
                y,
                inner,
                outer,
                angle: middle.to_degrees(),
                sweep: slice.sweep,
                lying: Lying::FLAT,
            },
        );
    }
}

pub(super) fn draw(layout: &Layout, drawing: &mut Drawing, pie: &Pie, plot: Rect) {
    let group = drawing.group;
    let view = layout.chart.view.filter(|_| pie.deep);
    // Lying down, it starts where the view is turned to.
    let start = pie.start + view.map_or(0.0, |view| view.rotation);
    let hole = if pie.deep {
        0.0
    } else {
        pie.hole.clamp(0.0, 0.9)
    };
    // How it lies for each step its edge is from its middle.
    let lying = view.map_or(Lying::FLAT, |view| {
        let (sin, cos) = view.elevation.clamp(10.0, 90.0).to_radians().sin_cos();
        Lying {
            squash: sin,
            thick: 0.26 * view.height.unwrap_or(1.0).clamp(0.05, 5.0) * cos,
        }
    });
    // A pie shows its first series only; a doughnut has a ring for each,
    // the first innermost.
    let rings = if hole > 0.0 { group.series.len() } else { 1 };
    let pulled = group.series.iter().take(rings).map(|series| {
        (0..series.values.values.len())
            .map(|i| explosion(series, i))
            .fold(0.0, f32::max)
    });
    let pulled = pulled.fold(0.0, f32::max);
    let made: Vec<Vec<Slice>> = group
        .series
        .iter()
        .take(rings)
        .map(|series| {
            let sizes: Vec<(usize, f64)> = sizes(series).into_iter().enumerate().collect();
            slices(&sizes, start)
        })
        .collect();
    let ring_at = |radius: f32, s: usize| {
        if hole > 0.0 {
            let thick = radius * (1.0 - hole) / rings as f32;
            let inner = radius * hole + thick * s as f32;
            (inner, inner + thick)
        } else {
            (0.0, radius)
        }
    };
    // The largest circle that leaves the labels outside it in the plot,
    // moved to where the labels are not. The smaller it is, the more labels
    // are outside.
    let pull = 1.0 + pulled;
    let tall = 2.0 * lying.squash * pull + lying.thick;
    let most = (plot.width / 2.0 / pull).min(plot.height / tall).max(1.0);
    let mut radius = most;
    let mut middle = plot.center();
    for _ in 0..12 {
        let last = rings.saturating_sub(1);
        let (inner, outer) = ring_at(radius, last);
        let anchors: Vec<(usize, usize, Anchor)> = made
            .get(last)
            .into_iter()
            .flatten()
            .map(|slice| {
                let anchor = Anchor::Slice {
                    x: 0.0,
                    y: 0.0,
                    inner,
                    outer,
                    angle: slice.from + slice.sweep / 2.0 - 90.0,
                    sweep: slice.sweep,
                    lying: Lying {
                        thick: lying.thick * outer,
                        ..lying
                    },
                };
                (last, slice.point, anchor)
            })
            .collect();
        let reach = labels::reach_of_labels(layout, group, &anchors);
        let high = outer * lying.squash;
        let own = [outer, high, outer, high + lying.thick * outer / pull];
        let [left, up, right, down] =
            std::array::from_fn(|side| f32::max(reach[side], own[side]) * pull);
        let over =
            (left + right - plot.width).max((up + down - plot.height) / lying.squash.max(0.2));
        if over <= 0.5 || radius <= most * 0.35 {
            // In the middle, as far as the labels allow.
            let between = |start: f32, length: f32, before: f32, after: f32| {
                let own = start + length / 2.0;
                own.max(start + before).min(start + length - after)
            };
            middle = (
                between(plot.x, plot.width, left, right),
                between(plot.y, plot.height, up, down),
            );
            break;
        }
        radius = (radius - over / 2.0 / pull).max(most * 0.35);
    }
    let (cx, cy) = middle;
    if let (true, Some(slices)) = (pie.deep, made.first()) {
        let lying = Lying {
            thick: lying.thick * radius,
            ..lying
        };
        lying_pie(layout, drawing, slices, middle, radius, lying);
        return;
    }
    for (s, slices) in made.iter().enumerate() {
        let (inner, outer) = ring_at(radius, s);
        ring(
            layout,
            drawing,
            s,
            slices,
            (cx, cy),
            inner,
            outer,
            s + 1 == rings,
        );
    }
}

/// Draws a pie that lies down: the sides one sees first, from the back to
/// the front, and its top over them.
fn lying_pie(
    layout: &Layout,
    drawing: &mut Drawing,
    slices: &[Slice],
    (cx, cy): (f32, f32),
    radius: f32,
    lying: Lying,
) {
    let Lying { squash, thick } = lying;
    let group = drawing.group;
    let Some(series) = group.series.first() else {
        return;
    };
    let whole = Rect::new(
        cx - radius,
        cy - radius * squash,
        radius * 2.0,
        radius * 2.0 * squash,
    );
    let ground = Rect::new(whole.x, whole.y, whole.width, whole.height + thick);
    let apart = slices
        .iter()
        .any(|slice| explosion(series, slice.point) > 0.0);
    let mut sides: Vec<(f32, Vec<Mark>)> = Vec::new();
    let mut tops = Vec::new();
    for slice in slices {
        let away = explosion(series, slice.point) * radius;
        let middle = (slice.from + slice.sweep / 2.0 - 90.0).to_radians();
        let (sin, cos) = middle.sin_cos();
        let (x, y) = (cx + cos * away, cy + sin * away * squash);
        let at = |angle: f32, far: f32| {
            let (sin, cos) = angle.to_radians().sin_cos();
            (x + cos * radius * far, y + sin * radius * squash * far)
        };
        let (from, to) = (slice.from - 90.0, slice.from - 90.0 + slice.sweep);
        if slice.sweep > 0.0 {
            let (fill, line, effects) =
                look::body(layout.chart, group, series, Some(slice.point), false);
            let part = Part::Point(drawing.at(0), slice.point);
            let mut side = |path: Path, fill: Fill, shade: f32, near: f32| {
                let mut marks = Vec::new();
                push_shape(
                    &mut marks,
                    part,
                    path,
                    fill,
                    line.clone(),
                    Effects::default(),
                );
                for mark in &mut marks {
                    if let Ink::Shape {
                        whole, shade: own, ..
                    } = &mut mark.ink
                    {
                        *whole = Some(ground);
                        *own = shade;
                    }
                }
                sides.push((near, marks));
            };
            // The cuts, where slices are pulled apart: one sees those that
            // face the front.
            if apart && slice.sweep < 359.9 {
                for (angle, faces) in [(from, 1.0), (to, -1.0)] {
                    let (sin, cos) = angle.to_radians().sin_cos();
                    // The way the cut looks, down the page.
                    if -cos * faces <= 0.0 {
                        continue;
                    }
                    let (a, b) = (at(angle, 0.0), at(angle, 1.0));
                    let path = Path::polygon(&[a, b, (b.0, b.1 + thick), (a.0, a.1 + thick)]);
                    let shade = -0.2 - 0.14 * (sin * faces).max(0.0);
                    side(path, fill.clone(), shade, (a.1 + b.1) / 2.0);
                }
            }
            // The rim, as far as it is in front.
            for turn in [-1.0, 0.0, 1.0] {
                let start = from.max(turn * 360.0);
                let end = to.min(turn * 360.0 + 180.0);
                if end - start <= 0.01 {
                    continue;
                }
                let mut path = Path::new();
                let first = at(start, 1.0);
                path.move_to(first.0, first.1);
                path.arc(x, y, radius, radius * squash, start, end - start);
                let last = at(end, 1.0);
                path.line_to(last.0, last.1 + thick);
                path.arc(x, y + thick, radius, radius * squash, end, start - end);
                path.close();
                let near = at((start + end) / 2.0, 1.0).1;
                match &fill {
                    // One light over all of it, from the left to the right.
                    Fill::Solid(color) => {
                        let stops = [(0.0, -0.3), (0.3, -0.16), (0.7, -0.26), (1.0, -0.42)];
                        side(path, sheen(*color, &stops), 0.0, near);
                    }
                    fill => side(path, fill.clone(), -0.25, near),
                }
            }
            tops.push((part, slice, fill, line, effects, (x, y)));
        }
        drawing.anchor(
            0,
            slice.point,
            Anchor::Slice {
                x,
                y,
                inner: 0.0,
                outer: radius,
                angle: middle.to_degrees(),
                sweep: slice.sweep,
                lying,
            },
        );
    }
    sides.sort_by(|a, b| a.0.total_cmp(&b.0));
    drawing
        .marks
        .extend(sides.into_iter().flat_map(|(_, marks)| marks));
    for (part, slice, fill, line, effects, (x, y)) in tops {
        let round = Path::ring_slice(0.0, 0.0, 0.0, radius, slice.from - 90.0, slice.sweep);
        let path = round.transformed(Affine::translate(x, y).then(Affine::scale(1.0, squash)));
        drawing.boxed(part, path, Some(whole), fill, line, effects);
    }
}

/// A colour shaded across what it fills: at these places so much lighter, or
/// darker below zero.
fn sheen(color: Color, shades: &[(f32, f32)]) -> Fill {
    let stops = shades.iter().map(|(at, more)| Stop {
        at: *at,
        color: solid::lit(color, *more),
    });
    Fill::Gradient(Gradient {
        stops: stops.collect(),
        shape: GradientShape::Linear {
            angle: 0.0,
            scaled: false,
        },
        turns: false,
    })
}

/// Where a line from a place touches a circle: above its middle for a
/// `side` below zero, below it for one above.
fn tangent(from: (f32, f32), middle: (f32, f32), radius: f32, side: f32) -> (f32, f32) {
    let (dx, dy) = (from.0 - middle.0, from.1 - middle.1);
    let far = dx.hypot(dy);
    if far <= radius {
        return (middle.0, middle.1 + side * radius);
    }
    // The angle at the middle between the place and where the line touches.
    let open = (radius / far).acos();
    let angle = dy.atan2(dx) - side * open;
    (
        middle.0 + radius * angle.cos(),
        middle.1 + radius * angle.sin(),
    )
}

/// Which points go into the second pie.
pub(crate) fn second(series: &Series, split: &Split) -> Vec<usize> {
    let sizes = sizes(series);
    let count = sizes.len();
    let whole: f64 = sizes.iter().sum();
    let below = |limit: f64| -> Vec<usize> { (0..count).filter(|i| sizes[*i] < limit).collect() };
    let last = |n: usize| (count.saturating_sub(n)..count).collect();
    match split {
        Split::Auto => last(count.div_ceil(3)),
        Split::Position(n) => last(*n as usize),
        Split::Value(limit) => below(*limit),
        Split::Percent(percent) => below(whole * percent / 100.0),
        Split::Points(points) => {
            let mut points: Vec<usize> = points.iter().map(|point| *point as usize).collect();
            points.retain(|point| *point < count);
            points
        }
    }
}

pub(super) fn draw_two(layout: &Layout, drawing: &mut Drawing, pie: &PieOfPie, plot: Rect) {
    let group = drawing.group;
    let Some(series) = group.series.first() else {
        return;
    };
    let sizes = sizes(series);
    let apart = second(series, &pie.split);
    let small = pie.second_size.clamp(0.05, 2.0);
    let gap = pie.gap.clamp(0.0, 5.0);
    // First pie, gap, second pie, in the first's radius.
    let second_wide = if pie.bar { small } else { small * 2.0 };
    let wide = 2.0 + gap * small + second_wide;
    let tall = 2.0 * small.max(1.0);
    let moved: f64 = apart.iter().map(|i| sizes[*i]).sum();
    let mut first: Vec<(usize, f64)> = sizes
        .iter()
        .copied()
        .enumerate()
        .filter(|(i, _)| !apart.contains(i))
        .collect();
    // The slice that stands for the second pie faces it; it comes after
    // the last point.
    first.push((sizes.len(), moved));
    let whole: f64 = first.iter().map(|(_, size)| size).sum();
    if whole <= 0.0 {
        return;
    }
    let half = (moved / whole * 180.0) as f32;
    let first = slices(&first, 90.0 + half);
    let own: Vec<(usize, f64)> = apart.iter().map(|i| (*i, sizes[*i])).collect();
    let second = slices(&own, 0.0);
    // The labels outside them need room: the more, the smaller they are.
    let reach = |slices: &[Slice], outer: f32| {
        let anchors: Vec<(usize, usize, Anchor)> = slices
            .iter()
            .map(|slice| {
                let anchor = Anchor::Slice {
                    x: 0.0,
                    y: 0.0,
                    inner: 0.0,
                    outer,
                    angle: slice.from + slice.sweep / 2.0 - 90.0,
                    sweep: slice.sweep,
                    lying: Lying::FLAT,
                };
                (0, slice.point, anchor)
            })
            .collect();
        labels::reach_of_labels(layout, group, &anchors).map(|reach| (reach - outer).max(0.0))
    };
    let mut radius = (plot.width * 0.96 / wide).min(plot.height / tall).max(0.5);
    let mut before = 0.0;
    for _ in 0..3 {
        let [left, up, _, down] = reach(&first, radius);
        let past = if pie.bar {
            if labels::has_labels(group) {
                plot.width * 0.1
            } else {
                0.0
            }
        } else {
            reach(&second, radius * small)[2]
        };
        before = left;
        radius = ((plot.width - left - past) / wide)
            .min((plot.height - up - down) / tall)
            .max(0.5)
            .min(radius);
    }
    let left = (plot.x + (plot.width - radius * wide) / 2.0).max(plot.x + before);
    let cy = plot.y + plot.height / 2.0;
    let cx = left + radius;
    ring(layout, drawing, 0, &first, (cx, cy), 0.0, radius, false);

    let own = radius * small;
    let x = cx + radius + own * gap;
    let round = if pie.bar {
        let mut top = cy - own;
        for i in &apart {
            let high = (sizes[*i] / moved.max(f64::MIN_POSITIVE)) as f32 * own * 2.0;
            let rect = Rect::new(x, top, own, high);
            let (fill, line, effects) = look::body(layout.chart, group, series, Some(*i), false);
            let part = Part::Point(drawing.at(0), *i);
            drawing.shape(part, Path::rect(rect), fill, line, effects);
            drawing.anchor(
                0,
                *i,
                Anchor::Bar {
                    rect,
                    away: (1.0, 0.0),
                    past: 0.0,
                },
            );
            top += high;
        }
        None
    } else {
        ring(layout, drawing, 0, &second, (x + own, cy), 0.0, own, false);
        Some((x + own, cy))
    };
    if let Some(lines) = &pie.series_lines {
        let mut path = Path::new();
        for side in [-1.0f32, 1.0] {
            let (sin, cos) = (side * half).to_radians().sin_cos();
            let from = (cx + radius * cos, cy + radius * sin);
            let to = match round {
                Some(middle) => tangent(from, middle, own, side),
                None => (x, cy + side * own),
            };
            path.move_to(from.0, from.1).line_to(to.0, to.1);
        }
        let line = look::rule(lines, 0.35);
        let part = Part::SeriesLines(drawing.index);
        drawing.shape(part, path, Fill::None, line, lines.effects.clone());
    }
}
