//! The kinds Office added in 2016 that have axes: histograms, Pareto
//! charts, box plots, waterfalls and funnels.

use super::Drawing;
use crate::axes::Plane;
use crate::data;
use crate::labels::Anchor;
use crate::layout::Layout;
use crate::look;
use crate::model::{Boxes, Group, Look, Series, Symbol};
use crate::picture::Part;
use crate::stats;
use kernova_drawing::style::{Cap, Fill, Outline};
use kernova_drawing::{Path, Rect};

/// The bars of a histogram, side by side. `line` adds them up from bar to
/// bar, against the second axes.
pub(super) fn draw_histogram(
    layout: &Layout,
    drawing: &mut Drawing,
    plane: &Plane,
    line: Option<&Plane>,
) {
    let chart = layout.chart;
    let group = drawing.group;
    let (Some(series), Some(bands)) = (group.series.first(), plane.along.bands()) else {
        return;
    };
    let columns = data::columns(layout.env.numerals, group);
    // A sliver between bars, unless they are of categories.
    let gap = if columns.binned { 0.03 } else { 0.2 };
    let floor = plane.floor();
    for (i, value) in columns.values.iter().enumerate() {
        let Some(middle) = bands.of_point(i) else {
            continue;
        };
        let half = bands.width() * (1.0 - gap) / 2.0;
        let top = plane.up_of(*value).unwrap_or(floor);
        let rect = plane.rect((middle - half, middle + half), (floor, top));
        let (fill, line, effects) = look::body(chart, group, series, Some(i), false);
        let part = Part::Point(drawing.at(0), i);
        drawing.shape(part, Path::rect(rect), fill, line, effects);
        let away = if plane.along.across {
            (0.0, -1.0)
        } else {
            (1.0, 0.0)
        };
        drawing.stands(
            0,
            i,
            Anchor::Bar {
                rect,
                away,
                past: 0.0,
            },
            Some(*value),
        );
    }
    let Some(plane) = line else { return };
    let whole: f64 = columns.values.iter().sum();
    if whole <= 0.0 {
        return;
    }
    let mut sum = 0.0;
    let places: Vec<(f32, f32)> = columns
        .values
        .iter()
        .enumerate()
        .filter_map(|(i, value)| {
            sum += value;
            Some(plane.at(bands.of_point(i)?, plane.up_of(sum / whole)?))
        })
        .collect();
    // Its look is that of a second series, where there is one.
    let own = group.series.get(1).and_then(|line| line.look.line.clone());
    let ink = own.unwrap_or_else(|| Outline {
        cap: Cap::Round,
        ..Outline::new(look::series_color(chart, 1), 9 * look::POINT / 4)
    });
    let part = Part::Series(drawing.at(1));
    let line = look::visible(ink);
    drawing.shape(
        part,
        Path::polyline(&places),
        Fill::None,
        line,
        Default::default(),
    );
}

/// What a waterfall's column is by itself coloured for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Up,
    Down,
    Total,
}

pub(crate) fn step_look(layout: &Layout, series: &Series, step: Step) -> (Fill, Option<Outline>) {
    let color = look::series_color(layout.chart, step as usize);
    let line = series.look.line.clone().and_then(look::visible);
    let fill = match &series.look.fill {
        // One fill for all of them, where it was chosen.
        Some(fill) => fill.clone(),
        None => color.into(),
    };
    (fill, line)
}

pub(super) fn draw_waterfall(
    layout: &Layout,
    drawing: &mut Drawing,
    connectors: bool,
    plane: &Plane,
) {
    let group = drawing.group;
    let Some(bands) = plane.along.bands() else {
        return;
    };
    let floor = plane.floor();
    let share = |value: f64| plane.up_of(value).unwrap_or(floor);
    for (s, series) in group.series.iter().enumerate() {
        let spans = data::waterfall(series);
        let half = bands.width() / 1.5 / 2.0;
        let mut ends: Option<(f64, f64)> = None;
        let mut path = Path::new();
        for (i, span) in spans.iter().enumerate() {
            let (Some((from, to)), Some(middle)) = (*span, bands.of_point(i)) else {
                continue;
            };
            let point = series.points.get(&(i as u32));
            let step = match (point.is_some_and(|point| point.total), to < from) {
                (true, _) => Step::Total,
                (false, true) => Step::Down,
                (false, false) => Step::Up,
            };
            let rect = plane.rect((middle - half, middle + half), (share(from), share(to)));
            let (own_fill, own_line) = step_look(layout, series, step);
            let own = point.map(|point| &point.look);
            let fill = own.and_then(|look| look.fill.clone()).unwrap_or(own_fill);
            let line = match own.and_then(|look| look.line.clone()) {
                Some(line) => look::visible(line),
                None => own_line,
            };
            let part = Part::Point(drawing.at(s), i);
            drawing.shape(
                part,
                Path::rect(rect),
                fill,
                line,
                series.look.effects.clone(),
            );
            let up = share(to) >= share(from);
            let away = match (plane.along.across, up) {
                (true, true) => (0.0, -1.0),
                (true, false) => (0.0, 1.0),
                (false, true) => (1.0, 0.0),
                (false, false) => (-1.0, 0.0),
            };
            drawing.anchor(
                s,
                i,
                Anchor::Bar {
                    rect,
                    away,
                    past: 0.0,
                },
            );
            // From where the one before ended.
            if let Some((level, edge)) = ends {
                let (a, b) = (plane.at(edge, level), plane.at(middle - half, level));
                path.move_to(a.0, a.1).line_to(b.0, b.1);
            }
            ends = Some((share(to), middle + half));
        }
        if connectors {
            let line = look::rule(&Look::default(), 0.35);
            let part = Part::SeriesLines(drawing.index);
            drawing.shape(part, path, Fill::None, line, Default::default());
        }
    }
}

pub(super) fn draw_boxes(layout: &Layout, drawing: &mut Drawing, boxes: &Boxes, plane: &Plane) {
    let chart = layout.chart;
    let group = drawing.group;
    let Some(bands) = plane.along.bands() else {
        return;
    };
    let count = group.series.len() as f64;
    let wide = bands.width() / (count + f64::from(boxes.gap.max(0.0)));
    let names = data::distinct(group);
    let across = |along: f64, value: f64| Some(plane.at(along, plane.up_of(value)?));
    for (s, series) in group.series.iter().enumerate() {
        let color = look::own_color(chart, group, series, None);
        let mut means = Vec::new();
        for (c, name) in names.iter().enumerate() {
            let values: Vec<f64> = data::of_name(series, name.as_deref()).collect();
            let (Some(made), Some(middle)) =
                (stats::box_of(&values, boxes.inclusive), bands.of_point(c))
            else {
                continue;
            };
            let along = middle + wide * (s as f64 + 0.5 - count / 2.0);
            let half = wide * 0.4;
            let (Some(first), Some(third)) = (plane.up_of(made.first), plane.up_of(made.third))
            else {
                continue;
            };
            let rect = plane.rect((along - half, along + half), (first, third));
            let (fill, own_line, effects) = look::body(chart, group, series, Some(c), false);
            // The lines in the box's own colour, darker, unless they have
            // one.
            let line = own_line.unwrap_or_else(|| Outline::new(color.lum(0.6, 0.0), look::POINT));
            let part = Part::Point(drawing.at(s), c);
            let mut whiskers = Path::new();
            let mut through = |from: (f64, f64), to: (f64, f64)| {
                if let (Some(a), Some(b)) = (across(from.0, from.1), across(to.0, to.1)) {
                    whiskers.move_to(a.0, a.1).line_to(b.0, b.1);
                }
            };
            let cap = half * 0.5;
            through((along, made.first), (along, made.low));
            through((along, made.third), (along, made.high));
            through((along - cap, made.low), (along + cap, made.low));
            through((along - cap, made.high), (along + cap, made.high));
            let thin = Some(line.clone());
            drawing.shape(part, whiskers, Fill::None, thin.clone(), effects.clone());
            drawing.shape(part, Path::rect(rect), fill, thin.clone(), effects);
            if let (Some(a), Some(b)) = (
                across(along - half, made.median),
                across(along + half, made.median),
            ) {
                let median = Path::polyline(&[a, b]);
                drawing.shape(part, median, Fill::None, thin.clone(), Default::default());
            }
            let mut dots = Vec::new();
            if boxes.inner_points {
                dots.extend(&made.inside);
            }
            if boxes.outliers {
                dots.extend(&made.outliers);
            }
            for value in dots {
                if let Some(at) = across(along, value) {
                    let mark = look::Mark {
                        symbol: Symbol::Circle,
                        size: 4.0,
                        fill: color.into(),
                        line: None,
                        effects: Default::default(),
                    };
                    drawing.marker(part, at, mark);
                }
            }
            if let Some(at) = across(along, made.mean) {
                means.push(at);
                if boxes.mean_marker {
                    let mark = look::Mark {
                        symbol: Symbol::X,
                        size: 5.0,
                        fill: Fill::None,
                        line: thin,
                        effects: Default::default(),
                    };
                    drawing.marker(part, at, mark);
                }
            }
            // Each of its lines is labelled beside it.
            for value in [made.low, made.first, made.median, made.third, made.high] {
                let Some(at) = plane.up_of(value) else {
                    continue;
                };
                let line = plane.rect((along - half, along + half), (at, at));
                let away = if plane.along.across {
                    (1.0, 0.0)
                } else {
                    (0.0, -1.0)
                };
                drawing.stands(
                    s,
                    c,
                    Anchor::Bar {
                        rect: line,
                        away,
                        past: 0.0,
                    },
                    Some(value),
                );
            }
        }
        if boxes.mean_line && means.len() > 1 {
            let line = Outline::new(color, look::POINT);
            let part = Part::Series(drawing.at(s));
            let path = Path::polyline(&means);
            drawing.shape(part, path, Fill::None, Some(line), Default::default());
        }
    }
}

pub(super) fn draw_funnel(layout: &Layout, drawing: &mut Drawing, gap: f32, plane: &Plane) {
    let group: &Group = drawing.group;
    let Some(bands) = plane.along.bands() else {
        return;
    };
    let plot = plane.plot;
    for (s, series) in group.series.iter().enumerate().take(1) {
        let most = (0..series.values.values.len())
            .filter_map(|i| series.values.get(i))
            .fold(0.0, f64::max);
        if most <= 0.0 {
            return;
        }
        let half = bands.width() / f64::from(1.0 + gap.max(0.0)) / 2.0;
        for i in 0..series.values.values.len() {
            let (Some(value), Some(middle)) = (series.values.get(i), bands.of_point(i)) else {
                continue;
            };
            // Each bar in the middle, as wide as its share of the largest.
            let share = (value / most).clamp(0.0, 1.0) as f32 / 2.0;
            let ends = [middle - half, middle + half].map(|along| plane.along.place(along, plot));
            let (low, high) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
            let (cx, cy) = plot.center();
            let rect = if plane.along.across {
                let tall = plot.height * share;
                Rect::new(low, cy - tall, high - low, tall * 2.0)
            } else {
                let wide = plot.width * share;
                Rect::new(cx - wide, low, wide * 2.0, high - low)
            };
            let (fill, line, effects) = look::body(layout.chart, group, series, Some(i), false);
            let part = Part::Point(drawing.at(s), i);
            drawing.shape(part, Path::rect(rect), fill, line, effects);
            drawing.anchor(
                s,
                i,
                Anchor::Bar {
                    rect,
                    away: (1.0, 0.0),
                    past: 0.0,
                },
            );
        }
    }
}
