//! The numbers a chart draws, worked out of its series: stacks, percents,
//! running totals, and the range each axis has to hold.

use crate::model::{
    Blanks, Categories, Chart, ErrorAmount, ErrorBars, ErrorSide, Group, Grouping, Kind, Series,
    Trend,
};
use crate::numerals::{Numerals, PlainNumerals};
use crate::stats;
use std::collections::HashMap;

/// From where to where a point goes along the value axis: a bar's foot and
/// end, an area's lower and upper edge.
pub type Span = Option<(f64, f64)>;

/// How many categories a group has.
pub fn count(group: &Group) -> usize {
    match &group.kind {
        Kind::Histogram(_) | Kind::Pareto(_) => return columns(&PlainNumerals, group).values.len(),
        Kind::Boxes(_) => return shared(group).names.len(),
        _ => {}
    }
    group
        .series
        .iter()
        .map(|series| match group.kind {
            Kind::Scatter | Kind::Bubble(_) => series.values.values.len(),
            _ => series.values.values.len().max(series.categories.len()),
        })
        .max()
        .unwrap_or(0)
}

pub fn grouping(kind: &Kind) -> Grouping {
    match kind {
        Kind::Bar(bars) => bars.grouping,
        Kind::Line(lines) => lines.grouping,
        Kind::Area(areas) => areas.grouping,
        _ => Grouping::Standard,
    }
}

/// Every series' points as they are drawn: stacked and in percent where
/// the group is.
pub fn spans(group: &Group, blanks: Blanks) -> Vec<Vec<Span>> {
    let count = count(group);
    let grouping = grouping(&group.kind);
    let is_bar = matches!(group.kind, Kind::Bar(_));
    let value = |series: &Series, i: usize| {
        let value = series.values.get(i);
        // An area cannot have a hole: it falls to zero.
        let zero = blanks == Blanks::Zero || matches!(group.kind, Kind::Area(_));
        if zero {
            Some(value.unwrap_or(0.0))
        } else {
            value
        }
    };
    if grouping == Grouping::Standard {
        return group
            .series
            .iter()
            .map(|series| {
                (0..count)
                    .map(|i| value(series, i).map(|v| (0.0, v)))
                    .collect()
            })
            .collect();
    }
    let mut spans = vec![Vec::with_capacity(count); group.series.len()];
    for i in 0..count {
        let whole: f64 = group
            .series
            .iter()
            .filter_map(|series| series.values.get(i))
            .map(f64::abs)
            .sum();
        // Bars below zero stack downwards on their own; lines and areas
        // simply add up.
        let (mut up, mut down) = (0.0, 0.0);
        for (series, spans) in group.series.iter().zip(&mut spans) {
            spans.push(value(series, i).map(|v| {
                let v = match grouping {
                    Grouping::Percent if whole > 0.0 => v / whole,
                    Grouping::Percent => 0.0,
                    _ => v,
                };
                let sum = if is_bar && v < 0.0 {
                    &mut down
                } else {
                    &mut up
                };
                let from = *sum;
                *sum += v;
                (from, *sum)
            }));
        }
    }
    spans
}

/// A waterfall's columns: each from where the one before ended, totals from
/// zero.
pub fn waterfall(series: &Series) -> Vec<Span> {
    let mut sum = 0.0;
    (0..series.values.values.len())
        .map(|i| {
            let value = series.values.get(i)?;
            let total = series
                .points
                .get(&(i as u32))
                .is_some_and(|point| point.total);
            let from = if total { 0.0 } else { sum };
            sum = if total { value } else { sum + value };
            Some((from, sum))
        })
        .collect()
}

/// What a histogram's or a Pareto chart's bars are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Columns {
    pub names: Vec<String>,
    pub values: Vec<f64>,
    /// Whether they stand for ranges of numbers, rather than categories.
    pub binned: bool,
}

/// Counts a series into bins, or adds it up by category; a Pareto chart's
/// bars go from the highest down.
pub fn columns(numerals: &dyn Numerals, group: &Group) -> Columns {
    let Some(series) = group.series.first() else {
        return Columns::default();
    };
    let (bins, pareto) = match &group.kind {
        Kind::Histogram(bins) => (Some(bins), false),
        Kind::Pareto(bins) => (bins.as_ref(), true),
        _ => return Columns::default(),
    };
    let mut made: Vec<(String, f64)> = match bins {
        Some(how) => {
            let values: Vec<f64> = series.values.values.iter().copied().flatten().collect();
            let write = |value: f64| {
                // Edges of bins of one's own choosing come out of adding,
                // and need no more digits than tell them apart.
                numerals.format((value * 1e9).round() / 1e9, &series.values.format)
            };
            let bins = stats::bins(&values, how);
            let last = bins.len().saturating_sub(1);
            bins.iter()
                .enumerate()
                .map(|(i, bin)| {
                    let name = match (bin.from, bin.to) {
                        (None, Some(to)) if how.closed_left => format!("< {}", write(to)),
                        (None, Some(to)) => format!("≤ {}", write(to)),
                        (Some(from), None) if how.closed_left => format!("≥ {}", write(from)),
                        (Some(from), None) => format!("> {}", write(from)),
                        (Some(from), Some(to)) => {
                            let (open, close) = if how.closed_left {
                                ('[', if i == last { ']' } else { ')' })
                            } else {
                                (if i == 0 { '[' } else { '(' }, ']')
                            };
                            format!("{open}{}, {}{close}", write(from), write(to))
                        }
                        (None, None) => String::new(),
                    };
                    (name, bin.count)
                })
                .collect()
        }
        None => {
            let shared = shared(group);
            let sums = shared.values.first().into_iter().flatten();
            let sums = sums.map(|values| values.iter().sum());
            let names = shared.names.into_iter().map(Option::unwrap_or_default);
            names.zip(sums).collect()
        }
    };
    if pareto {
        made.sort_by(|a, b| b.1.total_cmp(&a.1));
    }
    let (names, values) = made.into_iter().unzip();
    Columns {
        names,
        values,
        binned: bins.is_some(),
    }
}

/// The points of a group by their categories, for kinds whose points can
/// share them.
#[derive(Default)]
pub struct Shared {
    /// Each category once.
    pub names: Vec<Option<String>>,
    /// The values of each series in each category.
    pub values: Vec<Vec<Vec<f64>>>,
}

/// The categories of a group whose points can share them, each once, with
/// what is in them.
pub fn shared(group: &Group) -> Shared {
    let mut places: HashMap<Option<&str>, usize> = HashMap::new();
    let mut found = Vec::new();
    for (s, series) in group.series.iter().enumerate() {
        // An empty cell goes on with the name above it.
        let level = match &series.categories {
            Categories::Names { levels, .. } => levels.first(),
            Categories::Numbers(_) => None,
        };
        let mut name: Option<&str> = None;
        for (i, value) in series.values.values.iter().enumerate() {
            if let Some(own) = level.and_then(|level| level.get(i)?.as_deref()) {
                name = Some(own);
            }
            let next = places.len();
            let at = *places.entry(name).or_insert(next);
            found.push((s, at, value.filter(|value| value.is_finite())));
        }
    }
    let mut shared = Shared {
        names: vec![None; places.len()],
        values: vec![vec![Vec::new(); places.len()]; group.series.len()],
    };
    for (name, at) in places {
        shared.names[at] = name.map(str::to_owned);
    }
    for (s, at, value) in found {
        shared.values[s][at].extend(value);
    }
    shared
}

/// A scatter chart's x: its own numbers, or 1, 2, 3 where it has none.
pub fn x_of(series: &Series, index: usize) -> Option<f64> {
    match &series.categories {
        Categories::Numbers(numbers) if !numbers.is_empty() => numbers.get(index),
        _ => Some(index as f64 + 1.0),
    }
}

/// The points a trend is fitted to, or an average runs over: against the
/// x axis of a scatter chart, and otherwise against 1, 2, 3.
pub fn trend_points(group: &Group, series: &Series) -> Vec<(f64, f64)> {
    let scatter = matches!(group.kind, Kind::Scatter | Kind::Bubble(_));
    let mut points: Vec<(f64, f64)> = (0..series.values.values.len())
        .filter_map(|i| {
            let x = if scatter {
                x_of(series, i)?
            } else {
                i as f64 + 1.0
            };
            Some((x, series.values.get(i)?))
        })
        .collect();
    if scatter {
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    points
}

/// How far an error bar goes up and down from a point.
pub fn error_reach(errors: &ErrorBars, values: &[Option<f64>], index: usize) -> Option<(f64, f64)> {
    let value = values.get(index).copied().flatten()?;
    let known = || -> Vec<f64> { values.iter().copied().flatten().collect() };
    let (plus, minus) = match &errors.amount {
        ErrorAmount::Fixed(amount) => (*amount, *amount),
        ErrorAmount::Percent(percent) => {
            let amount = value.abs() * percent / 100.0;
            (amount, amount)
        }
        // About the mean, not about each point.
        ErrorAmount::Deviations(count) => {
            let known = known();
            let mean = stats::mean(&known)?;
            let reach = stats::deviation(&known) * count;
            (mean + reach - value, value - (mean - reach))
        }
        ErrorAmount::StandardError => {
            let known = known();
            let amount = stats::deviation(&known) / (known.len() as f64).sqrt();
            (amount, amount)
        }
        ErrorAmount::Custom { plus, minus } => {
            // One number stands for all points.
            let of = |numbers: &crate::model::Numbers| {
                let at = if numbers.values.len() == 1 { 0 } else { index };
                numbers.get(at).unwrap_or(0.0)
            };
            (of(plus), of(minus))
        }
    };
    let plus = if errors.side == ErrorSide::Minus {
        0.0
    } else {
        plus
    };
    let minus = if errors.side == ErrorSide::Plus {
        0.0
    } else {
        minus
    };
    (plus.is_finite() && minus.is_finite()).then_some((plus, minus))
}

/// The least and the most of some numbers.
#[derive(Clone, Copy, Debug, Default)]
pub struct Range(pub Option<(f64, f64)>);

impl Range {
    pub fn add(&mut self, value: f64) {
        if value.is_finite() {
            self.0 = Some(match self.0 {
                Some((low, high)) => (low.min(value), high.max(value)),
                None => (value, value),
            });
        }
    }

    fn add_span(&mut self, span: Span) {
        if let Some((from, to)) = span {
            self.add(from);
            self.add(to);
        }
    }
}

/// What the value axis `id` has to hold, and whether it is a share of a
/// whole.
pub fn value_range(chart: &Chart, id: u32) -> (Range, bool) {
    let mut range = Range::default();
    let mut whole = true;
    let mut any = false;
    // Bubbles reach further than their middles.
    let mut bubbles = false;
    for group in &chart.groups {
        let is_scatter = matches!(group.kind, Kind::Scatter | Kind::Bubble(_));
        if is_scatter && group.axes.first() == Some(&id) {
            x_range(group, &mut range);
            (any, whole) = (true, false);
            bubbles |= matches!(group.kind, Kind::Bubble(_));
        }
        // A Pareto chart's line goes up to the whole.
        if matches!(group.kind, Kind::Pareto(_)) && group.axes.get(3) == Some(&id) {
            range.add(0.0);
            range.add(1.0);
            any = true;
        }
        if group.axes.get(1) != Some(&id) {
            continue;
        }
        any = true;
        bubbles |= matches!(group.kind, Kind::Bubble(_));
        whole &= grouping(&group.kind) == Grouping::Percent;
        match &group.kind {
            Kind::Histogram(_) | Kind::Pareto(_) => {
                range.add(0.0);
                for value in columns(&PlainNumerals, group).values {
                    range.add(value);
                }
            }
            Kind::Waterfall { .. } => {
                for series in &group.series {
                    for span in waterfall(series) {
                        range.add_span(span);
                    }
                }
            }
            kind if grouping(kind) != Grouping::Standard => {
                for span in spans(group, chart.blanks).into_iter().flatten() {
                    range.add_span(span);
                }
            }
            _ => {
                for series in &group.series {
                    let values = &series.values.values;
                    for i in 0..values.len() {
                        if let Some(value) = series.values.get(i) {
                            range.add(value);
                        } else if chart.blanks == Blanks::Zero {
                            range.add(0.0);
                        }
                    }
                    trend_ends(group, series, &mut range);
                    for errors in series.errors.iter().filter(|errors| !errors.along_x) {
                        for (i, value) in values.iter().enumerate() {
                            if let (Some(value), Some((plus, minus))) =
                                (value, error_reach(errors, values, i))
                            {
                                range.add(value + plus);
                                range.add(value - minus);
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some((low, high)) = range.0.filter(|_| bubbles) {
        let room = (high - low) * 0.1;
        range.add(high + room);
        range.add(if low >= 0.0 {
            (low - room).max(0.0)
        } else {
            low - room
        });
    }
    (range, any && whole)
}

/// Where trendlines end, which can be past all points.
fn trend_ends(group: &Group, series: &Series, range: &mut Range) {
    if series.trendlines.is_empty() {
        return;
    }
    let points = trend_points(group, series);
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    for trend in &series.trendlines {
        if let Some((fit, _)) = stats::fit(trend.trend, trend.intercept, &points) {
            for x in [
                first.0 - trend.backward.max(0.0),
                last.0 + trend.forward.max(0.0),
            ] {
                if let Some(y) = fit.at(x) {
                    range.add(y);
                }
            }
        }
    }
}

fn x_range(group: &Group, range: &mut Range) {
    for series in &group.series {
        let count = series.values.values.len();
        let xs: Vec<Option<f64>> = (0..count).map(|i| x_of(series, i)).collect();
        let mut own = Range::default();
        for (i, x) in xs.iter().enumerate() {
            if let Some(x) = x.filter(|_| series.values.get(i).is_some()) {
                own.add(x);
                for errors in series.errors.iter().filter(|errors| errors.along_x) {
                    if let Some((plus, minus)) = error_reach(errors, &xs, i) {
                        range.add(x + plus);
                        range.add(x - minus);
                    }
                }
            }
        }
        if let Some((low, high)) = own.0 {
            range.add(low);
            range.add(high);
            for trend in &series.trendlines {
                if !matches!(trend.trend, Trend::MovingAverage(_)) {
                    range.add(high + trend.forward.max(0.0));
                    range.add(low - trend.backward.max(0.0));
                }
            }
        }
    }
}

/// How many more categories trends that go on past the last one need.
pub fn trend_room(group: &Group) -> usize {
    group
        .series
        .iter()
        .flat_map(|series| &series.trendlines)
        .filter(|trend| !matches!(trend.trend, Trend::MovingAverage(_)))
        // Half a category is there already.
        .map(|trend| (trend.forward - 0.5).ceil().clamp(0.0, 1000.0) as usize)
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Bars, Lines, Numbers, Point};

    fn group(kind: Kind, rows: &[&[f64]]) -> Group {
        Group {
            kind,
            series: rows
                .iter()
                .map(|row| Series {
                    values: Numbers::new(row.iter().copied()),
                    ..Series::default()
                })
                .collect(),
            axes: vec![1, 2],
            ..Group::default()
        }
    }

    fn stacked(grouping: Grouping) -> Kind {
        Kind::Bar(Bars {
            grouping,
            ..Bars::default()
        })
    }

    #[test]
    fn bars_stack_away_from_zero_on_both_sides() {
        let rows: [&[f64]; 3] = [&[3.0], &[-2.0], &[4.0]];
        let made = spans(&group(stacked(Grouping::Stacked), &rows), Blanks::Gap);
        assert_eq!(made[2][0], Some((3.0, 7.0)));
        assert_eq!(made[1][0], Some((0.0, -2.0)));
        let lines = Kind::Line(Lines {
            grouping: Grouping::Stacked,
            ..Lines::default()
        });
        let made = spans(&group(lines, &rows), Blanks::Gap);
        assert_eq!(made[2][0], Some((1.0, 5.0)));
        let made = spans(&group(stacked(Grouping::Percent), &rows), Blanks::Gap);
        let (_, top) = made[2][0].unwrap();
        assert!((top - 7.0 / 9.0).abs() < 1e-12);
    }

    #[test]
    fn a_waterfall_goes_on_from_the_column_before() {
        let mut series = group(Kind::default(), &[&[10.0, 5.0, -3.0, 12.0]])
            .series
            .remove(0);
        series.points.insert(
            3,
            Point {
                total: true,
                ..Point::default()
            },
        );
        assert_eq!(
            waterfall(&series),
            [
                Some((0.0, 10.0)),
                Some((10.0, 15.0)),
                Some((15.0, 12.0)),
                Some((0.0, 12.0))
            ]
        );
    }

    #[test]
    fn error_bars_reach_as_their_amount_says() {
        let values = [Some(2.0), Some(4.0), Some(6.0)];
        let reach = |amount, side| {
            let errors = ErrorBars {
                along_x: false,
                side,
                amount,
                no_caps: false,
                look: Default::default(),
            };
            error_reach(&errors, &values, 1)
        };
        assert_eq!(
            reach(ErrorAmount::Percent(25.0), ErrorSide::Both),
            Some((1.0, 1.0))
        );
        assert_eq!(
            reach(ErrorAmount::Fixed(3.0), ErrorSide::Plus),
            Some((3.0, 0.0))
        );
        assert_eq!(
            reach(ErrorAmount::Deviations(1.0), ErrorSide::Both),
            Some((2.0, 2.0))
        );
    }
}
