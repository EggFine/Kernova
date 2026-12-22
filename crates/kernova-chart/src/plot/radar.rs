//! Radar charts: a value axis from the middle out, a category to each
//! spoke.

use super::Drawing;
use crate::data::{self, Range};
use crate::labels::Anchor;
use crate::layout::Layout;
use crate::look;
use crate::model::{Axis, Blanks, Categories};
use crate::picture::Part;
use crate::scale::{Scale, Wanted};
use crate::taken::ink_of;
use crate::text::{Block, Flush};
use kernova_drawing::style::{Effects, Fill};
use kernova_drawing::{Path, Rect};

pub(super) fn draw(layout: &mut Layout, drawing: &mut Drawing, filled: bool, plot: Rect) {
    let chart = layout.chart;
    let group = drawing.group;
    let count = data::count(group);
    if count == 0 {
        return;
    }
    let axis_at = |i: usize| {
        let id = group.axes.get(i)?;
        let index = chart.axes.iter().position(|axis| axis.id == *id)?;
        Some((index, &chart.axes[index]))
    };
    let (names_axis, up_axis) = (axis_at(0), axis_at(1));
    let own = Axis::default();
    let up = up_axis.map_or(&own, |(_, axis)| axis);

    // The categories' names around the outside take their room first.
    let fonts = layout.env.fonts;
    let hand = layout.hand(&names_axis.map_or(&own, |(_, axis)| axis).text);
    let categories = group.series.iter().map(|series| &series.categories);
    let categories = categories.clone().find(|c| !c.is_empty());
    let name = |i: usize| match categories {
        Some(Categories::Names { levels, .. }) => levels
            .first()
            .and_then(|level| level.get(i).cloned().flatten())
            .unwrap_or_default(),
        Some(Categories::Numbers(numbers)) => numbers.get(i).map_or(String::new(), |value| {
            layout.env.numerals.format(value, &numbers.format)
        }),
        None => (i + 1).to_string(),
    };
    let hidden = names_axis.is_some_and(|(_, axis)| axis.deleted);
    let blocks: Vec<Block> = (0..count)
        .map(|i| {
            let name = if hidden { String::new() } else { name(i) };
            Block::of(&name, &hand, plot.width * 0.25, fonts)
        })
        .collect();
    let direction = |i: usize| {
        let angle = (i as f32 / count as f32 * 360.0 - 90.0).to_radians();
        (angle.cos(), angle.sin())
    };
    const AWAY: f32 = 5.0;
    // In the middle of what is drawn, which for an odd number of spokes is
    // not the middle of the circle.
    let lowest = (0..count).map(|i| direction(i).1).fold(0.0, f32::max);
    let high = blocks.iter().map(|block| block.height).fold(0.0, f32::max);
    let mut radius = (plot.height - 2.0 * (AWAY + high)) / (1.0 + lowest);
    for (i, block) in blocks.iter().enumerate() {
        let (cos, _) = direction(i);
        if cos.abs() > 0.05 {
            radius = radius.min((plot.width / 2.0 - AWAY - block.width) / cos.abs());
        }
    }
    let radius = radius.max(plot.width.min(plot.height) * 0.1);
    let (cx, cy) = plot.center();
    let cy = cy + (1.0 - lowest) * radius / 2.0;

    let (range, whole) = up_axis.map_or((Range::default(), false), |(_, axis)| {
        data::value_range(chart, axis.id)
    });
    let up_hand = layout.hand(&up.text);
    let line_high = fonts.measure("0", &up_hand.font).height();
    let wanted = Wanted {
        min: up.min,
        max: up.max,
        major: up.major,
        minor: up.minor,
        log: up.log,
        reversed: up.reversed,
    };
    let most = f64::from(radius / (line_high * 1.4));
    let scale = Scale::of(range.0, &wanted, most.max(3.0), whole);
    let at = |i: usize, share: f64| {
        let (cos, sin) = direction(i);
        let far = radius * share as f32;
        (cx + cos * far, cy + sin * far)
    };

    // The web, its spokes, and the scale up the first of them.
    if let (Some((index, axis)), false) = (up_axis, up.deleted) {
        if let Some(look) = &axis.major_gridlines {
            let mut path = Path::new();
            for share in scale.ticks().iter().filter_map(|value| scale.share(*value)) {
                let ring: Vec<(f32, f32)> = (0..count).map(|i| at(i, share)).collect();
                if share > 0.0 && count > 2 {
                    path.extend(&Path::polygon(&ring));
                }
            }
            let line = look::rule(look, 0.15);
            let part = Part::MajorGridlines(index);
            drawing.shape(part, path, Fill::None, line, look.effects.clone());
        }
        let mut path = Path::new();
        for i in 0..count {
            let (x, y) = at(i, 1.0);
            path.move_to(cx, cy).line_to(x, y);
        }
        let line = look::rule(&axis.look, 0.15);
        let effects = axis.look.effects.clone();
        drawing.shape(Part::Axis(index), path, Fill::None, line, effects);
    }

    // The numbers up the first spoke: under lines, but over what is filled.
    let numbers = |layout: &Layout, drawing: &mut Drawing| {
        if let (Some((index, axis)), false) = (up_axis, up.deleted) {
            let format = axis.format.clone().unwrap_or_else(|| {
                let series = group.series.first();
                series.map_or(String::new(), |series| series.values.format.clone())
            });
            for value in scale.ticks() {
                let Some(share) = scale.share(value) else {
                    continue;
                };
                let text = layout.env.numerals.format(value, &format);
                let block = Block::of(&text, &up_hand, f32::INFINITY, fonts);
                let (x, y) = at(0, share);
                let left = x - 4.0 - block.width;
                let top = y - block.height / 2.0;
                // On the page's own colour, or the web runs through it.
                let at = Rect::new(left, top, block.width, block.height);
                if let Some(paper) = layout.paper().filter(|_| !filled) {
                    let (part, behind) = (Part::Axis(index), Path::rect(ink_of(at).grow(1.0)));
                    drawing.shape(part, behind, paper, None, Effects::default());
                }
                block.place_at(
                    Part::Axis(index),
                    left,
                    top,
                    Flush::Right,
                    &mut drawing.marks,
                );
            }
        }
    };
    if !filled {
        numbers(layout, drawing);
    }

    let spans = data::spans(group, Blanks::Zero);
    let mut dots = Vec::new();
    for (s, (series, spans)) in group.series.iter().zip(&spans).enumerate() {
        let places: Vec<(f32, f32)> = spans
            .iter()
            .enumerate()
            .map(|(i, span)| at(i, scale.share_within(span.map_or(0.0, |(_, to)| to))))
            .collect();
        let part = Part::Series(drawing.at(s));
        let path = Path::polygon(&places);
        if filled {
            let (fill, line, effects) = look::body(chart, group, series, None, false);
            drawing.shape(part, path, fill, line, effects);
        } else {
            let line = look::line(chart, group, series, None);
            drawing.shape(part, path, Fill::None, line, series.look.effects.clone());
        }
        dots.push(places);
    }
    for (s, (series, places)) in group.series.iter().zip(dots).enumerate() {
        for (i, (x, y)) in places.into_iter().enumerate() {
            let mut radius = 0.0;
            if !filled && let Some(mark) = look::marker(chart, group, series, i) {
                radius = mark.size / 2.0;
                drawing.marker(Part::Point(drawing.at(s), i), (x, y), mark);
            }
            let angle = i as f32 / count as f32 * 360.0 - 90.0;
            let anchor = Anchor::Spoke {
                x,
                y,
                radius,
                angle,
            };
            drawing.anchor(s, i, anchor);
        }
    }

    if filled {
        numbers(layout, drawing);
    }
    let part = names_axis.map_or(Part::PlotArea, |(index, _)| Part::Axis(index));
    for (i, block) in blocks.into_iter().enumerate() {
        let (cos, sin) = direction(i);
        let far = radius + AWAY;
        // Beside a spoke that goes sideways, over one that goes up.
        let x = cx + cos * far + cos.signum() * block.width / 2.0 * cos.abs().sqrt().min(1.0);
        let y = cy + sin * far + sin * block.height / 2.0;
        let x = if cos.abs() < 0.05 { cx } else { x };
        block.place(part, (x, y), 0.0, Flush::Center, &mut drawing.marks);
    }
}
