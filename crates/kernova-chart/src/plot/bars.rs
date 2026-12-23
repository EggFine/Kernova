//! Columns, bars and bubbles.

use super::Drawing;
use crate::axes::Plane;
use crate::data;
use crate::labels::Anchor;
use crate::layout::Layout;
use crate::look;
use crate::model::{Bars, Bubbles, Grouping, Series};
use crate::picture::Part;
use crate::solid;
use kernova_drawing::style::{Fill, Gradient, GradientShape, Insets, Stop};
use kernova_drawing::{Color, Path, Rect, ThemeSlot, style};

pub(super) fn draw(layout: &Layout, drawing: &mut Drawing, bars: &Bars, plane: &Plane) {
    let chart = layout.chart;
    let group = drawing.group;
    let spans = data::spans(group, chart.blanks);
    let count = group.series.len();
    let Some(bands) = plane.along.bands() else {
        return;
    };
    // Each bar is `step` further than the one before it, in bars.
    let step = 1.0 - f64::from(bars.overlap.clamp(-1.0, 1.0));
    let across = 1.0 + step * (count.saturating_sub(1)) as f64;
    let width = bands.width() / (across + f64::from(bars.gap.max(0.0)));
    let forward = if bands.reversed { -1.0 } else { 1.0 };
    let floor = plane.floor();
    let paper = Color::theme(ThemeSlot::Background1);
    let share = |value: f64| plane.up_of(value).unwrap_or(floor);
    let mut tops: Vec<Vec<Option<Rect>>> = vec![Vec::new(); count];
    for (s, (series, spans)) in group.series.iter().zip(&spans).enumerate() {
        for (i, span) in spans.iter().enumerate() {
            tops[s].push(None);
            let (Some((from, to)), Some(middle)) = (*span, bands.of_point(i)) else {
                continue;
            };
            let start = middle + forward * width * (step * s as f64 - across / 2.0);
            let along = (start, start + forward * width);
            // A bar that is not stacked stands where the axis is.
            let foot = if bars.grouping == Grouping::Standard {
                floor
            } else {
                share(from)
            };
            let rect = plane.rect(along, (foot, share(to)));
            tops[s][i] = Some(rect);
            let down = to < from;
            let (fill, line, effects) = look::body(chart, group, series, Some(i), down);
            let part = Part::Point(drawing.at(s), i);
            // What parts bars from those beside them would hide thin ones.
            let line = line.filter(|line| {
                let thick = match plane.along.across {
                    true => rect.width,
                    false => rect.height,
                };
                line.color() != Some(paper) || style::points(line.width) * 3.0 <= thick
            });
            drawing.shape(part, Path::rect(rect), fill, line, effects);
            let up = (share(to) >= foot) != plane_is_down(plane);
            let away = match (plane.along.across, up) {
                (true, true) => (0.0, -1.0),
                (true, false) => (0.0, 1.0),
                (false, true) => (1.0, 0.0),
                (false, false) => (-1.0, 0.0),
            };
            // A bar of nothing is still labelled on the side it would be.
            let past = past_errors(series, i, to < from, |value| {
                let end = plane.at(0.0, share(value));
                let own = plane.at(0.0, share(to));
                (end.0 - own.0).hypot(end.1 - own.1)
            });
            drawing.anchor(s, i, Anchor::Bar { rect, away, past });
        }
    }
    if let Some(lines) = &bars.series_lines {
        let mut path = Path::new();
        for tops in &tops {
            for pair in tops.windows(2) {
                let (Some(a), Some(b)) = (pair[0], pair[1]) else {
                    continue;
                };
                if plane.along.across {
                    path.move_to(a.right(), a.y).line_to(b.x, b.y);
                } else {
                    path.move_to(a.right(), a.y).line_to(b.right(), b.bottom());
                }
            }
        }
        let line = look::rule(lines, 0.35);
        let part = Part::SeriesLines(drawing.index);
        drawing.shape(part, path, Fill::None, line, lines.effects.clone());
    }
}

/// How far error bars go on past the end of a bar, as `length` measures
/// from there to a value.
fn past_errors(series: &Series, point: usize, down: bool, length: impl Fn(f64) -> f32) -> f32 {
    let Some(value) = series.values.get(point) else {
        return 0.0;
    };
    let values = &series.values.values;
    let upright = series.errors.iter().filter(|errors| !errors.along_x);
    upright
        .filter_map(|errors| data::error_reach(errors, values, point))
        .map(|(plus, minus)| if down { value - minus } else { value + plus })
        .filter(|end| (*end < value) == down && *end != value)
        .map(length)
        .fold(0.0, f32::max)
}

/// Whether larger values are drawn the other way.
fn plane_is_down(plane: &Plane) -> bool {
    plane.up.scale().is_some_and(|scale| scale.reversed)
}

/// A ball of a colour, lit from above on the left.
fn ball(color: Color) -> Fill {
    let shades = [
        (0.0, 0.5),
        (0.22, 0.22),
        (0.55, 0.0),
        (0.82, -0.2),
        (1.0, -0.36),
    ];
    let stops = shades.map(|(at, more)| Stop {
        at,
        color: solid::lit(color, more),
    });
    Fill::Gradient(Gradient {
        stops: stops.to_vec(),
        shape: GradientShape::Circle {
            focus: Insets {
                left: 0.34,
                top: 0.3,
                right: 0.66,
                bottom: 0.7,
            },
        },
        turns: false,
    })
}

pub(super) fn draw_bubbles(
    layout: &Layout,
    drawing: &mut Drawing,
    bubbles: &Bubbles,
    plane: &Plane,
) {
    let chart = layout.chart;
    let group = drawing.group;
    let size = |s: usize, i: usize| {
        let series = &group.series[s];
        if series.sizes.is_empty() {
            Some(1.0)
        } else {
            series.sizes.get(i)
        }
    };
    let shown = |size: f64| size > 0.0 || (bubbles.show_negative && size < 0.0);
    let mut all = Vec::new();
    for (s, series) in group.series.iter().enumerate() {
        for i in 0..series.values.values.len() {
            let (Some(size), Some(value)) = (size(s, i), series.values.get(i)) else {
                continue;
            };
            let (Some(along), Some(up)) = (plane.along_of(group, s, i), plane.up_of(value)) else {
                continue;
            };
            if shown(size) {
                all.push((s, i, size, plane.at(along, up)));
            }
        }
    }
    let largest = all
        .iter()
        .map(|(_, _, size, _)| size.abs())
        .fold(0.0, f64::max);
    if largest <= 0.0 {
        return;
    }
    // The largest is a quarter of the plot's shorter side across.
    let most = plane.plot.width.min(plane.plot.height) / 4.0 * bubbles.scale.clamp(0.0, 3.0);
    // Small ones over large ones, so that none is hidden.
    all.sort_by(|a, b| b.2.abs().total_cmp(&a.2.abs()));
    for (s, i, size, (x, y)) in all {
        let share = size.abs() / largest;
        let share = if bubbles.by_width {
            share
        } else {
            share.sqrt()
        };
        let radius = most * share as f32 / 2.0;
        let series = &group.series[s];
        let (mut fill, mut line, effects) = look::body(chart, group, series, Some(i), size < 0.0);
        if size < 0.0 && series.inverted.is_none() {
            let color = look::own_color(chart, group, series, Some(i));
            line = Some(kernova_drawing::style::Outline::new(color, look::POINT));
            fill = Fill::None;
        }
        if let (true, Fill::Solid(color)) = (bubbles.deep, &fill) {
            fill = ball(*color);
        }
        let part = Part::Point(drawing.at(s), i);
        drawing.shape(
            part,
            Path::ellipse(x, y, radius, radius),
            fill,
            line,
            effects,
        );
        drawing.anchor(s, i, Anchor::Dot { x, y, radius });
    }
}
