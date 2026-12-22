//! Data labels: what they say, where they go, and the lines back to their
//! points.

use crate::data;
use crate::layout::{Layout, push_look, push_shape};
use crate::look;
use crate::model::{
    Categories, DataLabels, Group, Grouping, Kind, LabelLook, LabelSide, Series, TextLook,
};
use crate::picture::{Mark, Part, SeriesAt};
use crate::taken::ink_of;
use crate::text::{Block, Flush, Hand};
use kernova_drawing::style::{Effects, Fill};
use kernova_drawing::{Color, Palette, Path, Rect, Rgba, ThemeSlot};

/// Where a point is, for its label to be put by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Anchor {
    /// A bar, and the direction it grows in; `past` is how far something of
    /// its own, such as an error bar, goes on past its end.
    Bar {
        rect: Rect,
        away: (f32, f32),
        past: f32,
    },
    /// A point with a marker or a bubble around it.
    Dot { x: f32, y: f32, radius: f32 },
    /// A point of a radar chart, on a spoke that goes this way: in degrees
    /// clockwise from the right.
    Spoke {
        x: f32,
        y: f32,
        radius: f32,
        angle: f32,
    },
    /// Somewhere in a filled area.
    Within { x: f32, y: f32 },
    /// A slice about a middle; the angle of its own middle is in degrees
    /// clockwise from the right.
    Slice {
        x: f32,
        y: f32,
        inner: f32,
        outer: f32,
        angle: f32,
        sweep: f32,
        lying: Lying,
    },
}

/// How a pie lies that is seen at a slant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lying {
    /// Its height on the page against its width.
    pub squash: f32,
    /// How much of its side shows below it.
    pub thick: f32,
}

impl Lying {
    /// Not at all: seen from above.
    pub const FLAT: Lying = Lying {
        squash: 1.0,
        thick: 0.0,
    };

    /// How far below a slice's edge its side goes, where its middle is
    /// `down` of the way to the front.
    fn below(self, down: f32) -> f32 {
        self.thick * down.max(0.0).sqrt()
    }
}

/// Somewhere a label can be.
pub(crate) struct Spot {
    pub at: SeriesAt,
    pub point: usize,
    pub anchor: Anchor,
    /// What stands there, when it is not the point's own value.
    pub value: Option<f64>,
}

/// How far labels keep from their points.
const AWAY: f32 = 3.0;

fn labels_of<'a>(group: &'a Group, series: &'a Series) -> Option<&'a DataLabels> {
    series.labels.as_ref().or(group.labels.as_ref())
}

pub(crate) fn has_labels(group: &Group) -> bool {
    let mut series = group.series.iter();
    series.any(|series| labels_of(group, series).is_some())
}

fn is_pie(kind: &Kind) -> bool {
    matches!(kind, Kind::Pie(_) | Kind::PieOfPie(_))
}

fn own_side(kind: &Kind) -> LabelSide {
    match kind {
        Kind::Bar(bars) if bars.grouping == Grouping::Standard => LabelSide::OutsideEnd,
        Kind::Bar(_) | Kind::Area(_) => LabelSide::Center,
        Kind::Pie(_) | Kind::PieOfPie(_) => LabelSide::BestFit,
        Kind::Radar { .. } => LabelSide::OutsideEnd,
        Kind::Waterfall { .. } | Kind::Histogram(_) | Kind::Pareto(_) | Kind::Boxes(_) => {
            LabelSide::OutsideEnd
        }
        Kind::Funnel { .. } => LabelSide::Center,
        _ => LabelSide::Right,
    }
}

/// The name of a point's category.
fn category(layout: &Layout, series: &Series, point: usize) -> String {
    match &series.categories {
        Categories::Names { levels, .. } if !levels.is_empty() => {
            // From the widest group in to the point's own name.
            let names = levels.iter().rev().filter_map(|level| {
                let known = level.iter().take(point + 1).rev();
                known.flatten().next().cloned()
            });
            names.collect::<Vec<_>>().join(" ")
        }
        Categories::Numbers(numbers) if !numbers.is_empty() => {
            numbers.get(point).map_or(String::new(), |value| {
                layout.env.numerals.format(value, &numbers.format)
            })
        }
        _ => (point + 1).to_string(),
    }
}

/// What a label says of its point.
fn says(
    layout: &Layout,
    group: &Group,
    at: SeriesAt,
    point: usize,
    labels: &DataLabels,
    look: &LabelLook,
    stands: Option<f64>,
) -> String {
    let series = &group.series[at.series];
    let numerals = layout.env.numerals;
    let mut parts = Vec::new();
    if let Some(Some(words)) = labels.from_cells.get(point) {
        parts.push(words.clone());
    }
    if look.series {
        parts.push(layout.series_name(&series.name.text, series.id as usize));
    }
    // The slice a second pie stands for comes after the last point.
    let stands_for = matches!(group.kind, Kind::PieOfPie(_)) && point == series.values.values.len();
    if look.category {
        parts.push(if stands_for {
            layout.env.phrases.other.clone()
        } else if matches!(group.kind, Kind::Scatter | Kind::Bubble(_)) {
            data::x_of(series, point).map_or(String::new(), |x| numerals.format(x, ""))
        } else if matches!(group.kind, Kind::Histogram(_) | Kind::Pareto(_)) {
            let names = data::columns(numerals, group).names;
            names.get(point).cloned().unwrap_or_default()
        } else {
            category(layout, series, point)
        });
    }
    let code = look.format.as_deref();
    let known = |i: usize| series.values.get(i).unwrap_or(0.0).abs();
    let whole: f64 = (0..series.values.values.len()).map(known).sum();
    let value = if stands_for {
        let apart = labels_apart(layout, group);
        Some(apart.iter().map(|i| known(*i)).sum())
    } else {
        stands.or_else(|| series.values.get(point))
    };
    if look.value
        && let Some(value) = value
    {
        parts.push(numerals.format(value, code.unwrap_or(&series.values.format)));
    }
    if look.percent
        && whole > 0.0
        && let Some(value) = value
    {
        let code = code.filter(|_| !look.value).unwrap_or("0%");
        parts.push(numerals.format(value.abs() / whole, code));
    }
    if look.size
        && let Some(size) = series.sizes.get(point)
    {
        parts.push(numerals.format(size, code.unwrap_or(&series.sizes.format)));
    }
    let own = if is_pie(&group.kind) { "\n" } else { ", " };
    parts.retain(|part| !part.is_empty());
    parts.join(look.separator.as_deref().unwrap_or(own))
}

fn labels_apart(_: &Layout, group: &Group) -> Vec<usize> {
    match (&group.kind, group.series.first()) {
        (Kind::PieOfPie(pie), Some(series)) => crate::plot::second_pie(series, &pie.split),
        _ => Vec::new(),
    }
}

/// A label ready to be placed.
struct Label {
    at: SeriesAt,
    point: usize,
    block: Block,
    look: LabelLook,
    side: LabelSide,
    /// Moved by hand, as shares of the chart.
    moved: Option<(f32, f32)>,
}

fn label(
    layout: &Layout,
    group: &Group,
    at: SeriesAt,
    point: usize,
    stands: Option<f64>,
    inside: bool,
) -> Option<Label> {
    let series = group.series.get(at.series)?;
    let labels = labels_of(group, series)?;
    let own = labels.points.get(&(point as u32));
    if own.is_some_and(|own| own.deleted) {
        return None;
    }
    let look = own
        .and_then(|own| own.look.as_ref())
        .unwrap_or(&labels.look);
    let own_text = look.text.over(&labels.look.text);
    let mut text = own_text.over(&layout.chart.text);
    if inside {
        // On a fill the chart's own text colour may well not be read.
        text.color = own_text.color;
    }
    let fonts = (layout.env.family, layout.env.east_asian);
    let color = if inside {
        readable_on(layout, group, series, point)
    } else {
        Color::theme(ThemeSlot::Dark1)
    };
    let room = (layout.width * 0.3).max(40.0);
    let block = match own.map(|own| &own.words).filter(|words| !words.is_empty()) {
        Some(words) => Block::of_runs(words, &text, fonts, 10.0, color, room, layout.env.fonts),
        None => {
            let says = says(layout, group, at, point, labels, look, stands);
            if says.is_empty() {
                return None;
            }
            let hand = Hand::new(&text, fonts, 10.0, color);
            Block::of(&says, &hand, room, layout.env.fonts)
        }
    };
    Some(Label {
        at,
        point,
        block,
        side: look.side.unwrap_or_else(|| own_side(&group.kind)),
        look: LabelLook {
            text: TextLook {
                rotation: text.rotation,
                ..look.text.clone()
            },
            ..look.clone()
        },
        moved: own
            .and_then(|own| own.place)
            .map(|place| (place.x.unwrap_or(0.0), place.y.unwrap_or(0.0))),
    })
}

/// Black or white, whichever can be read on a point's own fill.
fn readable_on(layout: &Layout, group: &Group, series: &Series, point: usize) -> Color {
    let below = series.values.get(point).is_some_and(|value| value < 0.0);
    let (fill, ..) = look::body(layout.chart, group, series, Some(point), below);
    let palette = layout.env.palette;
    let behind = match &fill {
        Fill::Solid(color) => color.resolve(palette),
        Fill::Gradient(gradient) => gradient
            .stops
            .get(gradient.stops.len() / 2)
            .map_or(Rgba::WHITE, |stop| stop.color.resolve(palette)),
        _ => return Color::theme(ThemeSlot::Dark1),
    };
    readable(palette, behind)
}

/// The theme's text or page colour, whichever can be read on `behind`.
pub(crate) fn readable(palette: &Palette, behind: Rgba) -> Color {
    let [dark, light] = [ThemeSlot::Dark1, ThemeSlot::Light1];
    // White on a strong colour reads better than its contrast says.
    let wants_white = behind.contrast(Rgba::WHITE) >= 2.6;
    let light_is_white = palette.get(light).luminance() > palette.get(dark).luminance();
    Color::theme(if wants_white == light_is_white {
        light
    } else {
        dark
    })
}

/// Where a slice's label is when it is on the slice.
fn on_slice(anchor: &Anchor) -> LabelSide {
    match anchor {
        Anchor::Slice { inner, .. } if *inner > 0.0 => LabelSide::Center,
        _ => LabelSide::InsideEnd,
    }
}

/// How far the labels outside a pie reach from its middle: left, up, right
/// and down. `slices` are its points as they would be drawn.
pub(crate) fn reach_of_labels(
    layout: &Layout,
    group: &Group,
    slices: &[(usize, usize, Anchor)],
) -> [f32; 4] {
    let mut reach = [0.0f32; 4];
    // The heights of what is on each side; all must be over each other.
    let mut heights = [0.0f32; 2];
    for (s, point, anchor) in slices {
        let Anchor::Slice { x, y, angle, .. } = *anchor else {
            continue;
        };
        let at = SeriesAt {
            group: 0,
            series: *s,
        };
        let Some(label) = label(layout, group, at, *point, None, false) else {
            continue;
        };
        let size = (label.block.width, label.block.height);
        let outside = match label.side {
            LabelSide::OutsideEnd => true,
            LabelSide::BestFit => !fits_in_slice(anchor, on_slice(anchor), size),
            _ => false,
        };
        if !outside {
            continue;
        }
        heights[usize::from(angle.to_radians().cos() >= 0.0)] += size.1 + 1.0;
        let (cx, cy) = middle(anchor, LabelSide::OutsideEnd, size);
        let far = [
            x - cx + size.0 / 2.0,
            y - cy + size.1 / 2.0,
            cx - x + size.0 / 2.0,
            cy - y + size.1 / 2.0,
        ];
        for (reach, far) in reach.iter_mut().zip(far) {
            *reach = reach.max(far + 1.0);
        }
    }
    // A side with more labels than the circle is high needs the height.
    let half = heights[0].max(heights[1]) / 2.0;
    reach[1] = reach[1].max(half);
    reach[3] = reach[3].max(half);
    reach
}

/// Draws the labels of a group.
pub(crate) fn draw(layout: &mut Layout, group: &Group, spots: &[Spot], plot: Rect) {
    let mut outside: Vec<(Label, Rect, Anchor)> = Vec::new();
    for Spot {
        at,
        point,
        anchor,
        value,
    } in spots
    {
        let Some(series) = group.series.get(at.series) else {
            continue;
        };
        let Some(labels) = labels_of(group, series) else {
            continue;
        };
        // A point off the axis has no label either.
        let seen = match anchor {
            Anchor::Bar { rect, .. } => {
                let (x, y) = rect.center();
                plot.grow(0.5).contains(
                    x.clamp(plot.x, plot.right()),
                    y.clamp(plot.y, plot.bottom()),
                ) && rect.x <= plot.right() + 0.5
                    && rect.right() >= plot.x - 0.5
                    && rect.y <= plot.bottom() + 0.5
                    && rect.bottom() >= plot.y - 0.5
            }
            Anchor::Dot { x, y, .. } | Anchor::Within { x, y } => plot.grow(0.5).contains(*x, *y),
            Anchor::Slice { .. } | Anchor::Spoke { .. } => true,
        };
        if !seen {
            continue;
        }
        let side = labels
            .points
            .get(&(*point as u32))
            .and_then(|own| own.look.as_ref())
            .unwrap_or(&labels.look)
            .side
            .unwrap_or_else(|| own_side(&group.kind));
        let filled = match anchor {
            Anchor::Dot { radius, .. } => *radius >= 8.0,
            Anchor::Spoke { .. } => false,
            _ => true,
        };
        let within = matches!(
            side,
            LabelSide::Center | LabelSide::InsideEnd | LabelSide::InsideBase
        ) || matches!(anchor, Anchor::Within { .. });
        let mut inside = filled && within;
        let Some(mut made) = label(layout, group, *at, *point, *value, inside) else {
            continue;
        };
        let angle = made.look.text.rotation.unwrap_or(0.0);
        let size = made.block.turned_size(angle);
        if let (LabelSide::BestFit, Anchor::Slice { .. }) = (side, anchor) {
            if fits_in_slice(anchor, on_slice(anchor), size) {
                made.side = on_slice(anchor);
                inside = true;
                // Written over the slice, in a colour that can be read
                // there.
                if let Some(again) = label(layout, group, *at, *point, *value, inside) {
                    made.block = again.block;
                }
            } else {
                made.side = LabelSide::OutsideEnd;
            }
        }
        let (x, y) = middle(anchor, made.side, size);
        let rect = Rect::new(x - size.0 / 2.0, y - size.1 / 2.0, size.0, size.1);
        if let (LabelSide::OutsideEnd, Anchor::Slice { .. }, None) = (made.side, anchor, made.moved)
        {
            outside.push((made, rect, *anchor));
            continue;
        }
        // Its own place, unless it was put there: another where that one is
        // taken.
        let own = labels.points.get(&(*point as u32));
        let set = own.and_then(|own| own.look.as_ref()?.side).is_some();
        let rect = if made.moved.is_some() || set || spots.len() > MOST_MOVED {
            rect
        } else {
            clear_place(layout, group, &mut made, (anchor, *value), side, rect)
        };
        let rect = match made.moved {
            Some((dx, dy)) => {
                let moved = Rect::new(
                    rect.x + dx * layout.width,
                    rect.y + dy * layout.height,
                    rect.width,
                    rect.height,
                );
                leader(layout, labels, *at, edge(anchor), moved);
                moved
            }
            None => rect,
        };
        put(layout, group, made, rect);
    }
    spread(&mut outside, (plot.y, plot.bottom()));
    for (label, rect, mut anchor) in outside {
        let rect = around_the_pie(layout, &mut anchor, rect, plot);
        let series = &group.series[label.at.series];
        if let Some(labels) = labels_of(group, series) {
            leader(layout, labels, label.at, edge(&anchor), rect);
        }
        put(layout, group, label, rect);
    }
}

/// The most labels that are moved out of each other's way: with more there
/// is no room to move them to.
const MOST_MOVED: usize = 400;

/// The place for a label where the least is under it: its own, `rect`, if
/// that is free.
fn clear_place(
    layout: &Layout,
    group: &Group,
    label: &mut Label,
    (anchor, value): (&Anchor, Option<f64>),
    side: LabelSide,
    rect: Rect,
) -> Rect {
    const FREE: f32 = 0.03;
    let size = (rect.width, rect.height);
    let centered =
        |(x, y): (f32, f32)| Rect::new(x - size.0 / 2.0, y - size.1 / 2.0, size.0, size.1);
    let under = |at: Rect| {
        // Off the chart is no place either.
        let whole = Rect::new(0.0, 0.0, layout.width, layout.height);
        let off = (whole.x - at.x).max(at.right() - whole.right()).max(0.0) / size.0.max(1.0)
            + (whole.y - at.y).max(at.bottom() - whole.bottom()).max(0.0) / size.1.max(1.0);
        layout.taken.under(ink_of(at)) + off
    };
    let mut best = (rect, under(rect));
    if best.1 <= FREE {
        return rect;
    }
    // Those further down the list have to be better by more.
    let mut consider = |at: Rect, cost: f32| {
        let better = cost < best.1 - 0.05;
        if better {
            best = (at, cost);
        }
        better
    };
    let explicit = labels_of(group, &group.series[label.at.series])
        .is_some_and(|labels| labels.look.side.is_some());
    match anchor {
        Anchor::Bar {
            rect: bar, away, ..
        } if side == LabelSide::OutsideEnd => {
            let long = if away.0 == 0.0 { bar.height } else { bar.width };
            let need = if away.0 == 0.0 { size.1 } else { size.0 };
            if long < need + AWAY {
                return rect;
            }
            let at = centered(middle(anchor, LabelSide::InsideEnd, size));
            if consider(at, under(at))
                && let Some(again) = self::label(layout, group, label.at, label.point, value, true)
            {
                label.block = again.block;
            }
        }
        Anchor::Dot { .. } if !explicit => {
            for other in [
                LabelSide::Above,
                LabelSide::Right,
                LabelSide::Below,
                LabelSide::Left,
            ] {
                let at = centered(middle(anchor, other, size));
                consider(at, under(at));
            }
        }
        Anchor::Spoke {
            x,
            y,
            radius,
            angle,
        } if !explicit => {
            for turn in [40.0, -40.0, 80.0, -80.0, 130.0, -130.0, 180.0] {
                let turned = Anchor::Spoke {
                    x: *x,
                    y: *y,
                    radius: *radius,
                    angle: angle + turn,
                };
                let at = centered(middle(&turned, side, size));
                consider(at, under(at));
            }
        }
        _ => {}
    }
    best.0
}

/// A label outside of a pie further around it, where something is under
/// it: its slice's middle stays where the line to it starts.
fn around_the_pie(layout: &Layout, anchor: &mut Anchor, rect: Rect, plot: Rect) -> Rect {
    let mut best = (rect, layout.taken.under(ink_of(rect)));
    if best.1 <= 0.0 {
        return rect;
    }
    let from = *anchor;
    for step in 1..=12 {
        for turn in [-5.0, 5.0] {
            let mut turned = from;
            if let Anchor::Slice { angle, .. } = &mut turned {
                *angle += turn * step as f32;
            }
            let size = (rect.width, rect.height);
            let (x, y) = middle(&turned, LabelSide::OutsideEnd, size);
            let at = Rect::new(x - size.0 / 2.0, y - size.1 / 2.0, size.0, size.1);
            let cost = layout.taken.under(ink_of(at));
            if at.y >= plot.y && at.bottom() <= plot.bottom() && cost < best.1 - 0.01 {
                best = (at, cost);
            }
        }
        if best.1 <= 0.0 {
            break;
        }
    }
    best.0
}

/// A line from a point to a label that is not beside it.
fn leader(layout: &mut Layout, labels: &DataLabels, at: SeriesAt, from: (f32, f32), to: Rect) {
    let Some(look) = &labels.leader_lines else {
        return;
    };
    let x = from.0.clamp(to.x, to.right());
    let y = from.1.clamp(to.y, to.bottom());
    // From the nearest side's middle, when it is beside; close by, there is
    // nothing to say.
    let near = (from.0 - x).hypot(from.1 - y);
    if near < 9.0 {
        return;
    }
    let end = if from.0 < to.x {
        (to.x - 1.5, to.y + to.height / 2.0)
    } else if from.0 > to.right() {
        (to.right() + 1.5, to.y + to.height / 2.0)
    } else {
        (x, y)
    };
    let line = look::rule(look, 0.35);
    let part = Part::LeaderLines(at);
    push_shape(
        &mut layout.marks,
        part,
        Path::polyline(&[from, end]),
        Fill::None,
        line,
        Effects::default(),
    );
}

fn put(layout: &mut Layout, group: &Group, label: Label, rect: Rect) {
    let part = Part::Label(label.at, label.point);
    let angle = label.look.text.rotation.unwrap_or(0.0);
    let mut marks: Vec<Mark> = Vec::new();
    // Never off the chart.
    let x = rect.x.min(layout.width - rect.width - 1.0).max(1.0);
    let y = rect.y.min(layout.height - rect.height - 1.0).max(1.0);
    let rect = Rect::new(x, y, rect.width, rect.height);
    layout.taken.add_words(ink_of(rect));
    push_look(&mut marks, part, rect.grow(1.5), &label.look.look);
    if label.look.key {
        let series = &group.series[label.at.series];
        let (fill, line, effects) =
            look::body(layout.chart, group, series, Some(label.point), false);
        let side = (rect.height * 0.5).min(7.0);
        let key = Rect::new(
            rect.x - side - 3.0,
            rect.center().1 - side / 2.0,
            side,
            side,
        );
        push_shape(&mut marks, part, Path::rect(key), fill, line, effects);
    }
    label
        .block
        .place(part, rect.center(), angle, Flush::Center, &mut marks);
    layout.marks.append(&mut marks);
}

/// The point of an anchor a leader line starts from.
fn edge(anchor: &Anchor) -> (f32, f32) {
    match *anchor {
        Anchor::Bar { rect, .. } => rect.center(),
        Anchor::Dot { x, y, .. } | Anchor::Within { x, y } | Anchor::Spoke { x, y, .. } => (x, y),
        Anchor::Slice {
            x,
            y,
            outer,
            angle,
            lying,
            ..
        } => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let down = sin * outer * lying.squash + lying.below(sin);
            (x + cos * outer, y + down)
        }
    }
}

/// Where the middle of a label is.
fn middle(anchor: &Anchor, side: LabelSide, (width, height): (f32, f32)) -> (f32, f32) {
    match *anchor {
        Anchor::Bar { rect, away, past } => {
            let (cx, cy) = rect.center();
            let (half_x, half_y) = (rect.width / 2.0, rect.height / 2.0);
            // From the bar's middle, towards its end and then on.
            let along = |ends: f32, on: f32| {
                (
                    cx + away.0 * (half_x * ends + on * (width / 2.0 + AWAY)),
                    cy + away.1 * (half_y * ends + on * (height / 2.0 + AWAY)),
                )
            };
            match side {
                LabelSide::Center => (cx, cy),
                LabelSide::InsideEnd => along(1.0, -1.0),
                LabelSide::InsideBase => along(-1.0, 1.0),
                _ => {
                    let (x, y) = along(1.0, 1.0);
                    (x + away.0 * past, y + away.1 * past)
                }
            }
        }
        Anchor::Within { x, y } => (x, y),
        Anchor::Spoke {
            x,
            y,
            radius,
            angle,
        } if side == LabelSide::OutsideEnd => {
            // Its box beside the point, on the way out.
            let (sin, cos) = angle.to_radians().sin_cos();
            let far = radius + AWAY;
            let (half_x, half_y) = (width / 2.0, height / 2.0 * 0.8);
            let reach = 1.0 / ((cos / half_x).powi(2) + (sin / half_y).powi(2)).sqrt();
            (x + cos * (far + reach), y + sin * (far + reach))
        }
        Anchor::Dot { x, y, radius } | Anchor::Spoke { x, y, radius, .. } => {
            let far = radius + AWAY;
            match side {
                LabelSide::Center => (x, y),
                LabelSide::Left => (x - far - width / 2.0, y),
                LabelSide::Above | LabelSide::OutsideEnd => (x, y - far - height / 2.0),
                LabelSide::Below => (x, y + far + height / 2.0),
                _ => (x + far + width / 2.0, y),
            }
        }
        Anchor::Slice {
            x,
            y,
            inner,
            outer,
            angle,
            sweep,
            lying,
        } => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let squash = lying.squash;
            let reach = (width * cos.abs() + height / squash.max(0.1) * sin.abs()) / 2.0;
            let far = match side {
                LabelSide::OutsideEnd if lying != Lying::FLAT => {
                    return outside_lying((x, y), outer, angle, lying, (width, height));
                }
                LabelSide::OutsideEnd => {
                    // Its box beside the circle, not only its middle.
                    let dx = cos * (outer + AWAY);
                    let dy = sin * (outer + AWAY);
                    let share = cos.abs().powf(0.6).min(1.0);
                    let down = sin.abs().powf(0.6).min(1.0);
                    return (
                        x + dx + cos.signum() * width / 2.0 * share,
                        y + dy + sin.signum() * height / 2.0 * down,
                    );
                }
                LabelSide::InsideEnd => (outer - reach - AWAY * 1.5).max(outer * 0.5),
                LabelSide::InsideBase => inner + reach + AWAY,
                // The middle of a wide slice is not the middle of its
                // middle line.
                _ if inner <= 0.0 && sweep < 180.0 => outer * 0.6,
                _ => (inner + outer) / 2.0,
            };
            (x + cos * far, y + sin * far * squash)
        }
    }
}

/// The middle of a label just outside of a pie that lies down, whose side
/// shows below it.
fn outside_lying(
    (x, y): (f32, f32),
    outer: f32,
    angle: f32,
    lying: Lying,
    (width, height): (f32, f32),
) -> (f32, f32) {
    let (sin, cos) = angle.to_radians().sin_cos();
    let (dx, dy) = (cos, sin * lying.squash);
    let length = dx.hypot(dy).max(1e-3);
    let (dx, dy) = (dx / length, dy / length);
    let from = (cos * outer, sin * outer * lying.squash + lying.below(sin));
    let is_clear = |(cx, cy): (f32, f32)| {
        // Where the box comes nearest to the pie's middle.
        let near = 0.0f32.clamp(cx - width / 2.0, cx + width / 2.0);
        let reach = outer + AWAY;
        if near.abs() >= reach {
            return true;
        }
        let half = (1.0 - (near / reach).powi(2)).sqrt() * (outer * lying.squash + AWAY);
        cy + height / 2.0 <= -half || cy - height / 2.0 >= half + lying.thick
    };
    let mut at = from;
    for _ in 0..200 {
        if is_clear(at) {
            break;
        }
        at = (at.0 + dx * 2.0, at.1 + dy * 2.0);
    }
    (x + at.0, y + at.1)
}

fn fits_in_slice(anchor: &Anchor, side: LabelSide, (width, height): (f32, f32)) -> bool {
    let Anchor::Slice {
        x,
        y,
        inner,
        outer,
        angle,
        sweep,
        lying,
    } = *anchor
    else {
        return true;
    };
    let (cx, cy) = middle(anchor, side, (width, height));
    let (w, h) = (width / 2.0 + 1.0, height / 2.0 + 0.5);
    [(-w, -h), (w, -h), (-w, h), (w, h)].iter().all(|(dx, dy)| {
        let (px, py) = (cx + dx - x, (cy + dy - y) / lying.squash.max(0.1));
        let far = px.hypot(py);
        let off = (py.atan2(px).to_degrees() - angle + 540.0).rem_euclid(360.0) - 180.0;
        far <= outer && far >= inner && off.abs() <= sweep / 2.0
    })
}

/// Moves the labels around a pie apart, each side of it on its own: over
/// each other, as near to their slices as that lets them, and beside the
/// circle at whatever height they come to.
fn spread(labels: &mut [(Label, Rect, Anchor)], ends: (f32, f32)) {
    const APART: f32 = 1.0;
    let around = |anchor: &Anchor| match *anchor {
        Anchor::Slice {
            x, y, outer, angle, ..
        } => (x, y, outer, angle.to_radians().cos() >= 0.0),
        _ => (0.0, 0.0, 0.0, true),
    };
    let lies = |anchor: &Anchor| match *anchor {
        Anchor::Slice { lying, .. } => lying,
        _ => Lying::FLAT,
    };
    // A pie of a pie has two circles, far enough apart to tell by.
    let mut sides: Vec<(i32, bool)> = labels
        .iter()
        .map(|(_, _, anchor)| {
            let (x, _, outer, right) = around(anchor);
            ((x / outer.max(1.0)).round() as i32, right)
        })
        .collect();
    let of_label = sides.clone();
    sides.sort_unstable();
    sides.dedup();
    for wanted in sides {
        let mut side: Vec<&mut (Label, Rect, Anchor)> = labels
            .iter_mut()
            .zip(&of_label)
            .filter(|(_, side)| **side == wanted)
            .map(|(label, _)| label)
            .collect();
        side.sort_by(|a, b| a.1.center().1.total_cmp(&b.1.center().1));
        let heights: Vec<f32> = side.iter().map(|(_, rect, _)| rect.height).collect();
        let tops: Vec<f32> = side.iter().map(|(_, rect, _)| rect.y).collect();
        let moved = apart(&tops, &heights, APART, ends);
        let mut any = false;
        for ((_, rect, anchor), top) in side.iter_mut().zip(moved) {
            if (rect.y - top).abs() < 0.01 {
                continue;
            }
            any = true;
            rect.y = top;
            let (x, y, outer, right) = around(anchor);
            // The nearest the box comes to the middle's height.
            let near = y.clamp(rect.y, rect.bottom()) - y;
            let lying = lies(anchor);
            let near = if near > 0.0 {
                (near - lying.thick).max(0.0)
            } else {
                near
            } / lying.squash.max(0.1);
            let reach = outer + AWAY * 1.5;
            let beside = (reach * reach - near * near).max(0.0).sqrt();
            rect.x = if right {
                (x + beside).max(rect.x)
            } else {
                (x - beside - rect.width).min(rect.x)
            };
        }
        if !any {
            continue;
        }
        // The line up to a label must not run through those below it, so
        // those stay outside of where it starts; under the middle the same
        // the other way up.
        let (_, y, _, right) = around(&side[0].2);
        let clear = |order: &mut dyn Iterator<Item = &mut &mut (Label, Rect, Anchor)>| {
            let mut limit: Option<f32> = None;
            for (_, rect, anchor) in order {
                let from = edge(anchor).0;
                if let Some(limit) = limit {
                    rect.x = if right {
                        rect.x.max(limit + AWAY)
                    } else {
                        rect.x.min(limit - AWAY - rect.width)
                    };
                }
                limit = Some(match limit {
                    Some(limit) if right => limit.max(from),
                    Some(limit) => limit.min(from),
                    None => from,
                });
            }
        };
        let upper = side.partition_point(|(_, rect, _)| rect.center().1 < y);
        let (above, below) = side.split_at_mut(upper);
        clear(&mut above.iter_mut());
        clear(&mut below.iter_mut().rev());
    }
}

/// Boxes moved as little as it takes for none to be over the next, within
/// `ends`: `tops` are where they would be, in order.
fn apart(tops: &[f32], heights: &[f32], gap: f32, ends: (f32, f32)) -> Vec<f32> {
    // Boxes that push each other move together, about the middle of where
    // they would be.
    struct Together {
        wanted: f32,
        count: usize,
    }
    let mut before = 0.0;
    let offsets: Vec<f32> = heights
        .iter()
        .map(|height| {
            let at = before;
            before += height + gap;
            at
        })
        .collect();
    let mut groups: Vec<Together> = Vec::new();
    for (top, offset) in tops.iter().zip(&offsets) {
        groups.push(Together {
            wanted: top - offset,
            count: 1,
        });
        while let [.., a, b] = &mut groups[..] {
            if a.wanted <= b.wanted {
                break;
            }
            let count = a.count + b.count;
            a.wanted = (a.wanted * a.count as f32 + b.wanted * b.count as f32) / count as f32;
            a.count = count;
            groups.pop();
        }
    }
    let all = before - gap;
    let highest = (ends.1 - all).max(ends.0);
    groups
        .iter()
        .flat_map(|group| std::iter::repeat_n(group.wanted, group.count))
        .zip(&offsets)
        .map(|(start, offset)| start.clamp(ends.0, highest) + offset)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_that_touch_move_apart_together() {
        let made = apart(&[10.0, 12.0, 50.0], &[10.0, 10.0, 10.0], 0.0, (0.0, 100.0));
        assert_eq!(made, [6.0, 16.0, 50.0]);
        // Never past the ends.
        let made = apart(&[1.0, 2.0], &[10.0, 10.0], 0.0, (0.0, 100.0));
        assert_eq!(made, [0.0, 10.0]);
        let made = apart(&[95.0], &[10.0], 0.0, (0.0, 100.0));
        assert_eq!(made, [90.0]);
    }
}
