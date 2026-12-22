//! What goes with a series: trendlines and error bars.

use super::Drawing;
use crate::axes::Plane;
use crate::data;
use crate::layout::{Layout, push_look};
use crate::look;
use crate::model::{Grouping, Kind, Series, Trend, Trendline, soft_text};
use crate::numerals::general;
use crate::picture::Part;
use crate::stats;
use crate::text::{Block, Flush, Hand};
use kernova_drawing::style::{Cap, Dash, Fill, Outline};
use kernova_drawing::{Path, Rect};

pub(super) fn draw(layout: &Layout, drawing: &mut Drawing, plane: &Plane) {
    let group = drawing.group;
    // Stacked series have neither, as in Office.
    if data::grouping(&group.kind) != Grouping::Standard {
        return;
    }
    for (s, series) in group.series.iter().enumerate() {
        error_bars(layout, drawing, s, series, plane);
        for (t, trend) in series.trendlines.iter().enumerate() {
            trendline(layout, drawing, s, t, trend, plane);
        }
    }
}

/// How far along a series' bars are from the middle of their category.
fn beside(drawing: &Drawing, s: usize, plane: &Plane) -> f64 {
    let (Kind::Bar(bars), Some(bands)) = (&drawing.group.kind, plane.along.bands()) else {
        return 0.0;
    };
    let count = drawing.group.series.len();
    let step = 1.0 - f64::from(bars.overlap.clamp(-1.0, 1.0));
    let across = 1.0 + step * (count.saturating_sub(1)) as f64;
    let width = bands.width() / (across + f64::from(bars.gap.max(0.0)));
    let off = width * (step * s as f64 - across / 2.0 + 0.5);
    if bands.reversed { -off } else { off }
}

fn error_bars(layout: &Layout, drawing: &mut Drawing, s: usize, series: &Series, plane: &Plane) {
    let group = drawing.group;
    let off = beside(drawing, s, plane);
    for (e, errors) in series.errors.iter().enumerate() {
        let xs: Vec<Option<f64>>;
        let values = if errors.along_x {
            xs = (0..series.values.values.len())
                .map(|i| data::x_of(series, i))
                .collect();
            &xs
        } else {
            &series.values.values
        };
        let mut path = Path::new();
        for i in 0..series.values.values.len() {
            let (Some(value), Some((plus, minus))) =
                (series.values.get(i), data::error_reach(errors, values, i))
            else {
                continue;
            };
            let Some(along) = plane.along_of(group, s, i) else {
                continue;
            };
            let place = |by: f64| {
                if errors.along_x {
                    let x = data::x_of(series, i)? + by;
                    Some(plane.at(plane.along.scale()?.share(x)?, plane.up_of(value)?))
                } else {
                    let floor = plane.floor();
                    let up = plane.up_of(value + by).unwrap_or(floor);
                    Some(plane.at(along + off, up))
                }
            };
            for by in [plus, -minus] {
                let (Some(from), Some(to)) = (place(0.0), place(by)) else {
                    continue;
                };
                if by == 0.0 {
                    continue;
                }
                path.move_to(from.0, from.1).line_to(to.0, to.1);
                if !errors.no_caps {
                    const CAP: f32 = 3.0;
                    if (from.0 - to.0).abs() < (from.1 - to.1).abs() {
                        path.move_to(to.0 - CAP, to.1).line_to(to.0 + CAP, to.1);
                    } else {
                        path.move_to(to.0, to.1 - CAP).line_to(to.0, to.1 + CAP);
                    }
                }
            }
        }
        let line = look::rule(&errors.look, 0.65);
        let part = Part::ErrorBars(drawing.at(s), e);
        drawing.shape(part, path, Fill::None, line, errors.look.effects.clone());
    }
    let _ = layout;
}

/// The line of a trend: dotted, in its series' colour, by itself.
pub(crate) fn trend_line(
    layout: &Layout,
    group: &crate::model::Group,
    series: &Series,
    trend: &Trendline,
) -> Option<Outline> {
    look::visible(trend.look.line.clone().unwrap_or_else(|| Outline {
        dash: Dash::SystemDot,
        cap: Cap::Round,
        ..Outline::new(
            look::own_color(layout.chart, group, series, None),
            3 * look::POINT / 2,
        )
    }))
}

fn trendline(
    layout: &Layout,
    drawing: &mut Drawing,
    s: usize,
    index: usize,
    trend: &Trendline,
    plane: &Plane,
) {
    let group = drawing.group;
    let series = &group.series[s];
    let points = data::trend_points(group, series);
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    let mut path = Path::new();
    let mut end = None;
    let mut said = String::new();
    let place = |x: f64, y: f64| Some(plane.at(plane.along_of_x(x)?, plane.up_of(y)?));
    let through = |path: &mut Path, end: &mut Option<(f32, f32)>, at: Option<(f32, f32)>| {
        if let Some((x, y)) = at {
            if end.is_none() {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
            *end = Some((x, y));
        }
    };
    if let Trend::MovingAverage(period) = trend.trend {
        for (x, y) in stats::moving_average(period, &points) {
            through(&mut path, &mut end, place(x, y));
        }
    } else {
        let Some((fit, r_squared)) = stats::fit(trend.trend, trend.intercept, &points) else {
            return;
        };
        let from = first.0 - trend.backward.max(0.0);
        let to = last.0 + trend.forward.max(0.0);
        // A straight line has two ends; a curve is drawn finely enough to
        // look like one.
        let straight = trend.trend == Trend::Linear
            && plane.up.scale().is_some_and(|scale| scale.log.is_none())
            && plane.along.scale().is_none_or(|scale| scale.log.is_none());
        let steps = if straight { 1 } else { 96 };
        for i in 0..=steps {
            let x = from + (to - from) * f64::from(i) / f64::from(steps);
            through(&mut path, &mut end, fit.at(x).and_then(|y| place(x, y)));
        }
        let number = |value: f64| {
            // As many digits as Excel's General leaves on a label.
            let size = value.abs().log10().floor() as i32;
            let decimals = if value == 0.0 {
                0
            } else {
                (4 - size.max(0)).clamp(0, 6)
            };
            let power = 10f64.powi(decimals);
            general((value * power).round() / power)
        };
        if trend.show_equation {
            said = fit.equation(&number);
        }
        if trend.show_r_squared {
            if !said.is_empty() {
                said.push('\n');
            }
            said.push_str(&format!("R² = {}", number(r_squared)));
        }
    }
    // The line's places, for its label to be by.
    let trodden: Vec<(f32, f32)> = path
        .flatten(1.0)
        .into_iter()
        .flat_map(|(points, _)| {
            let between = |pair: &[(f32, f32)]| {
                let (a, b) = (pair[0], pair[1]);
                std::array::from_fn::<_, 12, _>(|i| {
                    let share = i as f32 / 11.0;
                    (a.0 + (b.0 - a.0) * share, a.1 + (b.1 - a.1) * share)
                })
            };
            points.windows(2).flat_map(between).collect::<Vec<_>>()
        })
        .collect();
    let start = trodden.first().copied().unwrap_or_default();
    let part = Part::Trendline(drawing.at(s), index);
    let line = trend_line(layout, group, series, trend);
    drawing.shape(part, path, Fill::None, line, trend.look.effects.clone());
    if let (false, Some((x, y))) = (said.is_empty(), end) {
        let look = trend.text.over(&layout.chart.text);
        let fonts = (layout.env.family, layout.env.east_asian);
        let hand = Hand::new(&look, fonts, 10.0, soft_text(0.65));
        let block = Block::of(&said, &hand, f32::INFINITY, layout.env.fonts);
        let plot = plane.plot;
        let place = |(x, y): (f32, f32), far: f32| {
            let left = (x - block.width).clamp(plot.x, (plot.right() - block.width).max(plot.x));
            let far = if far < 0.0 { far - block.height } else { far };
            let top = (y + far).clamp(plot.y, (plot.bottom() - block.height).max(plot.y));
            Rect::new(left, top, block.width, block.height)
        };
        // Above the line's end, inside the plot; or, where something is
        // there, wherever along the line there is nothing.
        let own = place((x, y), -6.0);
        let at = if trend.label_place.is_some() {
            layout.set_place(trend.label_place, own)
        } else {
            let mut taken = layout.taken.clone();
            taken.add(&drawing.marks);
            let along = |share: f32| {
                let x = x + (start.0 - x) * share;
                let near =
                    |a: &&(f32, f32), b: &&(f32, f32)| (a.0 - x).abs().total_cmp(&(b.0 - x).abs());
                trodden.iter().min_by(near).copied().unwrap_or((x, y))
            };
            let mut best = (own, taken.under(own.grow(1.0)));
            for (row, far) in [-6.0, 6.0, -16.0, 16.0, -28.0, 28.0, -44.0, 44.0]
                .into_iter()
                .enumerate()
            {
                for step in 0..=16 {
                    let at = place(along(step as f32 / 16.0), far);
                    // The further away, the less it seems to belong.
                    let cost = taken.under(at.grow(1.0)) + 0.01 * row as f32;
                    if cost < best.1 - 0.02 {
                        best = (at, cost);
                    }
                }
            }
            best.0
        };
        let part = Part::TrendlineLabel(drawing.at(s), index);
        push_look(&mut drawing.marks, part, at.grow(2.0), &Default::default());
        block.place_at(part, at.x, at.y, Flush::Left, &mut drawing.marks);
    }
}
