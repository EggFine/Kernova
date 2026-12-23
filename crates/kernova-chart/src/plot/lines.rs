//! Lines, areas and scattered points.

use super::Drawing;
use crate::axes::Plane;
use crate::data;
use crate::dense::MOST_SMOOTH;
use crate::labels::Anchor;
use crate::layout::Layout;
use crate::look;
use crate::model::{Areas, Blanks, Grouping, Lines, Series, Symbol};
use crate::picture::Part;
use kernova_drawing::style::{Fill, Outline};
use kernova_drawing::{Path, Rect};

/// A point on the page, with its index in its series.
type Place = (usize, (f32, f32));

/// Pieces of a line: broken at points without a value, unless blanks are
/// spanned.
fn pieces(places: &[Option<(f32, f32)>], blanks: Blanks) -> Vec<Vec<Place>> {
    let mut pieces = vec![Vec::new()];
    for (i, place) in places.iter().enumerate() {
        match place {
            Some(place) => {
                if let Some(piece) = pieces.last_mut() {
                    piece.push((i, *place));
                }
            }
            None if blanks == Blanks::Span => {}
            None => pieces.push(Vec::new()),
        }
    }
    pieces.retain(|piece| !piece.is_empty());
    pieces
}

/// The two control points of the curve from `b` to `c`, with `a` before and
/// `d` after them: each a sixth of the way its neighbours are apart, but
/// never more than half the piece itself, as Excel draws smoothed lines.
fn controls(
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
    d: (f32, f32),
) -> ((f32, f32), (f32, f32)) {
    let own = (c.0 - b.0).hypot(c.1 - b.1);
    let toward = |from: (f32, f32), p: (f32, f32), q: (f32, f32), sign: f32| {
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let apart = dx.hypot(dy);
        let length = (apart / 6.0).min(own / 2.0);
        if apart > 0.0 {
            (
                from.0 + sign * dx / apart * length,
                from.1 + sign * dy / apart * length,
            )
        } else {
            from
        }
    };
    (toward(b, a, c, 1.0), toward(c, b, d, -1.0))
}

/// Draws a path through points, straight or smoothed.
fn follow(path: &mut Path, places: &[(f32, f32)], smooth: bool, start: bool) {
    for (i, &(x, y)) in places.iter().enumerate() {
        if i == 0 {
            if start {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        } else if smooth && places.len() > 2 {
            let at = |i: usize| places[i.min(places.len() - 1)];
            let ((x1, y1), (x2, y2)) =
                controls(at(i.saturating_sub(2)), at(i - 1), at(i), at(i + 1));
            path.cubic_to(x1, y1, x2, y2, x, y);
        } else {
            path.line_to(x, y);
        }
    }
}

/// A series as a line with its markers.
fn series_line(
    layout: &Layout,
    drawing: &mut Drawing,
    s: usize,
    series: &Series,
    places: &[Option<(f32, f32)>],
) {
    let chart = layout.chart;
    let group = drawing.group;
    let at = drawing.at(s);
    for piece in pieces(places, chart.blanks) {
        // A run of points whose line looks the same is one path, or dashes
        // would start again at each.
        let mut run = Path::new();
        let mut ink: Option<Outline> = None;
        let on_page: Vec<(f32, f32)> = piece.iter().map(|(_, place)| *place).collect();
        let mut whole = Path::new();
        let smooth = series.smooth && on_page.len() <= MOST_SMOOTH;
        follow(&mut whole, &on_page, smooth, true);
        for (i, segment) in whole.segments.iter().enumerate().skip(1) {
            let line = look::line(chart, group, series, Some(piece[i].0));
            if line != ink || run.is_empty() {
                let (x, y) = on_page[i - 1];
                let done = std::mem::take(&mut run);
                let old = std::mem::replace(&mut ink, line);
                drawing.shape(
                    Part::Series(at),
                    done,
                    Fill::None,
                    old,
                    series.look.effects.clone(),
                );
                run.move_to(x, y);
            }
            run.segments.push(*segment);
        }
        drawing.shape(
            Part::Series(at),
            run,
            Fill::None,
            ink,
            series.look.effects.clone(),
        );
    }
    for (i, place) in places.iter().enumerate() {
        let Some((x, y)) = *place else { continue };
        let mut radius = 0.0;
        if let Some(mark) = look::marker(chart, group, series, i) {
            radius = mark.size / 2.0;
            drawing.marker(Part::Point(at, i), (x, y), mark);
        }
        drawing.anchor(s, i, Anchor::Dot { x, y, radius });
    }
}

/// A marker about `(x, y)`.
pub(crate) fn symbol(symbol: Symbol, x: f32, y: f32, r: f32) -> Path {
    let mut path = Path::new();
    match symbol {
        Symbol::None => {}
        Symbol::Circle => path = Path::ellipse(x, y, r, r),
        Symbol::Square => path = Path::rect(Rect::new(x - r, y - r, r * 2.0, r * 2.0)),
        Symbol::Diamond => {
            path = Path::polygon(&[(x, y - r), (x + r, y), (x, y + r), (x - r, y)]);
        }
        Symbol::Triangle => path = Path::polygon(&[(x, y - r), (x + r, y + r), (x - r, y + r)]),
        Symbol::Dash => {
            path = Path::rect(Rect::new(x - r, y - r / 4.0, r * 2.0, r / 2.0));
        }
        Symbol::Dot => path = Path::rect(Rect::new(x, y - r / 4.0, r, r / 2.0)),
        Symbol::Plus | Symbol::X | Symbol::Star => {
            if symbol != Symbol::X {
                path.move_to(x, y - r).line_to(x, y + r);
            }
            if symbol == Symbol::Plus {
                path.move_to(x - r, y).line_to(x + r, y);
            } else {
                path.move_to(x - r, y - r).line_to(x + r, y + r);
                path.move_to(x - r, y + r).line_to(x + r, y - r);
            }
        }
    }
    path
}

/// Where each series' points are on the page.
fn places(layout: &Layout, drawing: &Drawing, plane: &Plane) -> Vec<Vec<Option<(f32, f32)>>> {
    let group = drawing.group;
    data::spans(group, layout.chart.blanks)
        .iter()
        .enumerate()
        .map(|(s, spans)| {
            let place = |(i, span): (usize, &data::Span)| {
                let up = plane.up_of((*span)?.1)?;
                Some(plane.at(plane.along_of(group, s, i)?, up))
            };
            spans.iter().enumerate().map(place).collect()
        })
        .collect()
}

pub(super) fn draw_lines(layout: &Layout, drawing: &mut Drawing, lines: &Lines, plane: &Plane) {
    let group = drawing.group;
    let index = drawing.index;
    let places = places(layout, drawing, plane);
    let count = data::count(group);
    // The highest and lowest point of each category, along the value axis.
    let ends = |i: usize| {
        let mut here = places.iter().filter_map(|series| series[i]);
        let first = here.next()?;
        Some(here.fold((first, first), |(low, high), at| {
            let less = |a: (f32, f32), b: (f32, f32)| {
                if plane.along.across {
                    a.1 < b.1
                } else {
                    a.0 < b.0
                }
            };
            (
                if less(at, low) { at } else { low },
                if less(high, at) { at } else { high },
            )
        }))
    };
    if let Some(look) = &lines.drop_lines {
        let mut path = Path::new();
        for i in 0..count {
            let Some((top, low)) = ends(i) else { continue };
            let foot = plane.at(0.0, plane.floor());
            let (to, far) = if plane.along.across {
                let far = if (top.1 - foot.1).abs() > (low.1 - foot.1).abs() {
                    top
                } else {
                    low
                };
                ((far.0, foot.1), far)
            } else {
                let far = if (top.0 - foot.0).abs() > (low.0 - foot.0).abs() {
                    top
                } else {
                    low
                };
                ((foot.0, far.1), far)
            };
            path.move_to(far.0, far.1).line_to(to.0, to.1);
        }
        let line = look::rule(look, 0.35);
        let part = Part::DropLines(index);
        drawing.shape(part, path, Fill::None, line, look.effects.clone());
    }
    if let Some(look) = &lines.high_low_lines {
        let mut path = Path::new();
        for (from, to) in (0..count).filter_map(ends) {
            path.move_to(from.0, from.1).line_to(to.0, to.1);
        }
        let line = look::rule(look, 0.75);
        let part = Part::HighLowLines(index);
        drawing.shape(part, path, Fill::None, line, look.effects.clone());
    }
    if let (Some(bars), Some(first), Some(last), Some(bands)) = (
        &lines.up_down_bars,
        places.first(),
        places.last(),
        plane.along.bands(),
    ) {
        let length = if plane.along.across {
            plane.plot.width
        } else {
            plane.plot.height
        };
        let wide = bands.width() as f32 * length / (1.0 + bars.gap.max(0.0));
        let values = |s: usize, i: usize| group.series[s].values.get(i);
        for i in 0..count {
            let (Some(a), Some(b)) = (first[i], last[i]) else {
                continue;
            };
            let (from, to) = (values(0, i), values(group.series.len() - 1, i));
            let rises = to >= from;
            let rect = if plane.along.across {
                Rect::new(a.0 - wide / 2.0, a.1.min(b.1), wide, (a.1 - b.1).abs())
            } else {
                Rect::new(a.0.min(b.0), a.1 - wide / 2.0, (a.0 - b.0).abs(), wide)
            };
            let (part, look) = if rises {
                (Part::UpBars(index), &bars.up)
            } else {
                (Part::DownBars(index), &bars.down)
            };
            let paper = if rises {
                kernova_drawing::Color::theme(kernova_drawing::ThemeSlot::Background1)
            } else {
                kernova_drawing::Color::theme(kernova_drawing::ThemeSlot::Text1).lit(0.65, 0.35)
            };
            let fill = look.fill.clone().unwrap_or_else(|| paper.into());
            let line = look::rule(look, 0.65);
            drawing.shape(part, Path::rect(rect), fill, line, look.effects.clone());
        }
    }
    for (s, series) in group.series.iter().enumerate() {
        series_line(layout, drawing, s, series, &places[s]);
    }
}

pub(super) fn draw_scatter(layout: &Layout, drawing: &mut Drawing, plane: &Plane) {
    let group = drawing.group;
    let places = places(layout, drawing, plane);
    for (s, series) in group.series.iter().enumerate() {
        series_line(layout, drawing, s, series, &places[s]);
    }
}

pub(super) fn draw_areas(layout: &Layout, drawing: &mut Drawing, areas: &Areas, plane: &Plane) {
    let chart = layout.chart;
    let group = drawing.group;
    let spans = data::spans(group, chart.blanks);
    let floor = plane.floor();
    let mut edges = Vec::new();
    for (s, spans) in spans.iter().enumerate() {
        // Dates need not be in order, but an area is drawn from left to
        // right.
        let mut points: Vec<(usize, f64, f64, f64)> = spans
            .iter()
            .enumerate()
            .filter_map(|(i, span)| {
                let (from, to) = (*span)?;
                let foot = if areas.grouping == Grouping::Standard {
                    floor
                } else {
                    plane.up_of(from).unwrap_or(floor)
                };
                let top = plane.up_of(to).unwrap_or(floor);
                Some((i, plane.along_of(group, s, i)?, foot, top))
            })
            .collect();
        points.sort_by(|a, b| a.1.total_cmp(&b.1));
        edges.push(points);
    }
    if let Some(look) = &areas.drop_lines {
        let mut path = Path::new();
        for i in 0..data::count(group) {
            let tops = edges
                .iter()
                .flat_map(|points| points.iter().find(|(at, ..)| *at == i));
            if let Some((_, along, _, top)) =
                tops.max_by(|a, b| (a.3 - floor).abs().total_cmp(&(b.3 - floor).abs()))
            {
                let (from, to) = (plane.at(*along, *top), plane.at(*along, floor));
                path.move_to(from.0, from.1).line_to(to.0, to.1);
            }
        }
        let line = look::rule(look, 0.35);
        let part = Part::DropLines(drawing.index);
        drawing.shape(part, path, Fill::None, line, look.effects.clone());
    }
    for (s, (series, points)) in group.series.iter().zip(&edges).enumerate() {
        let mut path = Path::new();
        for (i, (_, along, _, top)) in points.iter().enumerate() {
            let (x, y) = plane.at(*along, *top);
            if i == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        for (_, along, foot, _) in points.iter().rev() {
            let (x, y) = plane.at(*along, *foot);
            path.line_to(x, y);
        }
        if !path.is_empty() {
            path.close();
        }
        let (fill, line, effects) = look::body(chart, group, series, None, false);
        let part = Part::Series(drawing.at(s));
        drawing.shape(part, path, fill, line, effects);
        // An area is labelled in its middle.
        for (i, along, foot, top) in points {
            let (x, y) = plane.at(*along, (foot + top) / 2.0);
            drawing.anchor(s, *i, Anchor::Within { x, y });
        }
    }
}
