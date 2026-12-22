//! Pies, doughnuts, and pies with a second pie or bar.

use super::Drawing;
use crate::labels::{self, Anchor};
use crate::layout::Layout;
use crate::look;
use crate::model::{Group, Pie, PieOfPie, Series, Split};
use crate::picture::Part;
use kernova_drawing::style::Fill;
use kernova_drawing::{Path, Rect};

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
            },
        );
    }
}

pub(super) fn draw(layout: &Layout, drawing: &mut Drawing, pie: &Pie, plot: Rect) {
    let group = drawing.group;
    let hole = pie.hole.clamp(0.0, 0.9);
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
            slices(&sizes, pie.start)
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
    let most = (plot.width.min(plot.height) / 2.0 / pull).max(1.0);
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
                };
                (last, slice.point, anchor)
            })
            .collect();
        let reach = labels::reach_of_labels(layout, group, &anchors);
        let [left, up, right, down] = reach.map(|reach| reach.max(outer) * pull);
        let over = (left + right - plot.width).max(up + down - plot.height);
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
    // Its labels are mostly on the slices; a few beside them need a little
    // room.
    let outside = if labels::has_labels(group) { 0.1 } else { 0.0 };
    let (outside_x, outside_y) = (plot.width * outside, plot.height * outside);
    // First pie, gap, second pie, in the first's radius.
    let second_wide = if pie.bar { small } else { small * 2.0 };
    let wide = 2.0 + gap * small + second_wide;
    let across = (plot.width - outside_x * 2.0).max(plot.width * 0.3);
    let up = (plot.height - outside_y * 2.0).max(plot.height * 0.3);
    let radius = (across / wide).min(up / 2.0 / small.max(1.0)).max(0.5);
    let left = plot.x + (plot.width - radius * wide) / 2.0;
    let cy = plot.y + plot.height / 2.0;
    let cx = left + radius;
    // The slice that stands for the second pie faces it; it comes after
    // the last point.
    let stands_for = sizes.len();
    let moved: f64 = apart.iter().map(|i| sizes[*i]).sum();
    let mut first: Vec<(usize, f64)> = sizes
        .iter()
        .copied()
        .enumerate()
        .filter(|(i, _)| !apart.contains(i))
        .collect();
    first.push((stands_for, moved));
    let whole: f64 = first.iter().map(|(_, size)| size).sum();
    if whole <= 0.0 {
        return;
    }
    let half = (moved / whole * 180.0) as f32;
    let first = slices(&first, 90.0 + half);
    ring(layout, drawing, 0, &first, (cx, cy), 0.0, radius, false);

    let own = radius * small;
    let x = cx + radius + own * gap;
    let ends = if pie.bar {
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
                },
            );
            top += high;
        }
        [(x, cy - own), (x, cy + own)]
    } else {
        let sizes: Vec<(usize, f64)> = apart.iter().map(|i| (*i, sizes[*i])).collect();
        let slices = slices(&sizes, 0.0);
        ring(layout, drawing, 0, &slices, (x + own, cy), 0.0, own, false);
        [(x + own, cy - own), (x + own, cy + own)]
    };
    if let Some(lines) = &pie.series_lines {
        let mut path = Path::new();
        for (side, end) in [(-1.0f32, ends[0]), (1.0, ends[1])] {
            let (sin, cos) = (side * half).to_radians().sin_cos();
            path.move_to(cx + radius * cos, cy + radius * sin)
                .line_to(end.0, end.1);
        }
        let line = look::rule(lines, 0.35);
        let part = Part::SeriesLines(drawing.index);
        drawing.shape(part, path, Fill::None, line, lines.effects.clone());
    }
}
