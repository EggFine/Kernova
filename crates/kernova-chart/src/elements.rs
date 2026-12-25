//! What can be put on a chart and taken off again, 图表元素: titles,
//! labels, gridlines and the like, each with the ways it comes in. Only
//! what Office draws for the kinds of a chart is offered for it.

use crate::kinds::{hairline, new_title};
use crate::labels::{labels_of, own_side};
use crate::model::*;
use crate::picture::SeriesAt;
use crate::restyle::{takes_errors, takes_trends};

/// What can be put on a chart, in the order Office lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Axes,
    AxisTitles,
    Title,
    Labels,
    Table,
    Errors,
    Gridlines,
    Legend,
    Lines,
    Trendline,
    UpDownBars,
}

/// How much an error bar says by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spread {
    StandardError,
    /// Five percent.
    Percent,
    /// One standard deviation.
    Deviation,
}

/// The trendlines offered without asking for more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trending {
    Linear,
    Exponential,
    /// A straight one that goes on for two periods.
    Forecast,
    /// Over two periods.
    MovingAverage,
}

/// One way an element comes in. Axes are by their index in the chart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Axis(usize),
    AxisTitle(usize),
    Title {
        over: bool,
    },
    /// Where labels stand; where they stand by themselves for a kind that
    /// leaves no choice.
    Labels(Option<LabelSide>),
    Table {
        keys: bool,
    },
    Errors(Spread),
    MajorGridlines(usize),
    MinorGridlines(usize),
    Legend(LegendSide),
    DropLines,
    HighLowLines,
    SeriesLines,
    Trendline(Trending),
    UpDownBars,
}

impl Element {
    pub const ALL: [Element; 11] = [
        Element::Axes,
        Element::AxisTitles,
        Element::Title,
        Element::Labels,
        Element::Table,
        Element::Errors,
        Element::Gridlines,
        Element::Legend,
        Element::Lines,
        Element::Trendline,
        Element::UpDownBars,
    ];

    /// Whether only one of its choices can be on.
    pub fn is_one(self) -> bool {
        matches!(
            self,
            Element::Title | Element::Labels | Element::Table | Element::Errors | Element::Legend
        )
    }

    /// Whether it is put on series, so that it can be put on one alone.
    pub fn is_of_series(self) -> bool {
        matches!(self, Element::Labels | Element::Errors | Element::Trendline)
    }
}

impl Choice {
    pub fn element(self) -> Element {
        match self {
            Choice::Axis(_) => Element::Axes,
            Choice::AxisTitle(_) => Element::AxisTitles,
            Choice::Title { .. } => Element::Title,
            Choice::Labels(_) => Element::Labels,
            Choice::Table { .. } => Element::Table,
            Choice::Errors(_) => Element::Errors,
            Choice::MajorGridlines(_) | Choice::MinorGridlines(_) => Element::Gridlines,
            Choice::Legend(_) => Element::Legend,
            Choice::DropLines | Choice::HighLowLines | Choice::SeriesLines => Element::Lines,
            Choice::Trendline(_) => Element::Trendline,
            Choice::UpDownBars => Element::UpDownBars,
        }
    }
}

impl Trending {
    fn line(self) -> Trendline {
        let trend = match self {
            Trending::Linear | Trending::Forecast => Trend::Linear,
            Trending::Exponential => Trend::Exponential,
            Trending::MovingAverage => Trend::MovingAverage(2),
        };
        Trendline {
            trend,
            forward: if self == Trending::Forecast { 2.0 } else { 0.0 },
            ..Trendline::default()
        }
    }

    fn is(self, line: &Trendline) -> bool {
        let ahead = line.forward > 0.0;
        match (self, line.trend) {
            (Trending::Linear, Trend::Linear) => !ahead,
            (Trending::Forecast, Trend::Linear) => ahead,
            (Trending::Exponential, Trend::Exponential)
            | (Trending::MovingAverage, Trend::MovingAverage(_)) => true,
            _ => false,
        }
    }
}

impl Spread {
    fn amount(self) -> ErrorAmount {
        match self {
            Spread::StandardError => ErrorAmount::StandardError,
            Spread::Percent => ErrorAmount::Percent(5.0),
            Spread::Deviation => ErrorAmount::Deviations(1.0),
        }
    }

    fn is(self, amount: &ErrorAmount) -> bool {
        matches!(
            (self, amount),
            (Spread::StandardError, ErrorAmount::StandardError)
                | (Spread::Percent, ErrorAmount::Percent(_))
                | (Spread::Deviation, ErrorAmount::Deviations(_))
        )
    }
}

/// Where labels of a kind can stand; nowhere else than by themselves when
/// empty.
fn sides(kind: &Kind) -> &'static [LabelSide] {
    use LabelSide::*;
    match kind {
        Kind::Bar(bars) if bars.body.is_some() => &[],
        Kind::Bar(bars) if bars.grouping != Grouping::Standard => &[Center, InsideEnd, InsideBase],
        Kind::Bar(_) | Kind::Waterfall { .. } | Kind::Histogram(_) | Kind::Pareto(_) => {
            &[Center, InsideEnd, InsideBase, OutsideEnd]
        }
        Kind::Line(lines) if lines.deep => &[],
        Kind::Line(_) | Kind::Scatter | Kind::Bubble(_) => &[Center, Left, Right, Above, Below],
        Kind::Pie(pie) if pie.hole > 0.0 => &[],
        Kind::Pie(_) | Kind::PieOfPie(_) => &[Center, InsideEnd, OutsideEnd, BestFit],
        _ => &[],
    }
}

/// Whether error bars are drawn for a kind. Office has them on stacks too,
/// where nothing is drawn yet, so they are not offered there.
fn draws_errors(kind: &Kind) -> bool {
    takes_errors(kind) && crate::data::grouping(kind) == Grouping::Standard
}

fn takes_labels(kind: &Kind) -> bool {
    !matches!(kind, Kind::Surface(_))
}

fn drop_lines(kind: &mut Kind) -> Option<&mut Option<Look>> {
    match kind {
        Kind::Line(lines) => Some(&mut lines.drop_lines),
        Kind::Area(areas) => Some(&mut areas.drop_lines),
        _ => None,
    }
}

fn high_low_lines(group: &mut Group) -> Option<&mut Option<Look>> {
    match &mut group.kind {
        Kind::Line(lines) if !lines.deep && group.series.len() > 1 => {
            Some(&mut lines.high_low_lines)
        }
        _ => None,
    }
}

fn series_lines(kind: &mut Kind) -> Option<&mut Option<Look>> {
    match kind {
        Kind::Bar(bars) if bars.grouping != Grouping::Standard && bars.body.is_none() => {
            Some(&mut bars.series_lines)
        }
        Kind::PieOfPie(pie) => Some(&mut pie.series_lines),
        _ => None,
    }
}

fn up_down_bars(group: &mut Group) -> Option<&mut Option<UpDownBars>> {
    match &mut group.kind {
        Kind::Line(lines) if !lines.deep && group.series.len() > 1 => Some(&mut lines.up_down_bars),
        _ => None,
    }
}

impl Chart {
    /// Whether the chart's kinds can have an element.
    pub fn takes(&self, element: Element) -> bool {
        !self.choices(element, None).is_empty()
    }

    /// The ways an element comes in for this chart, or for the series
    /// `of`; none when the chart's kinds do not have it.
    pub fn choices(&self, element: Element, of: Option<SeriesAt>) -> Vec<Choice> {
        let any = |test: fn(&Kind) -> bool| {
            let mut groups = self.groups_of(of);
            groups.any(|group| test(&group.kind))
        };
        // Lines that belong to a group, whether they are there or not.
        let lines = |of: fn(&mut Group) -> bool| self.groups.clone().iter_mut().any(of);
        let axes = 0..self.axes.len();
        match element {
            Element::Axes => axes.map(Choice::Axis).collect(),
            // Around a web there is no room for them.
            Element::AxisTitles if any(|kind| matches!(kind, Kind::Radar { .. })) => Vec::new(),
            Element::AxisTitles => axes
                .filter(|i| !self.axes[*i].deleted)
                .map(Choice::AxisTitle)
                .collect(),
            Element::Title => vec![Choice::Title { over: false }, Choice::Title { over: true }],
            Element::Labels if any(takes_labels) => {
                let mut groups = self.groups_of(of).filter(|group| takes_labels(&group.kind));
                let first = groups.next().map_or(&[][..], |group| sides(&group.kind));
                let others: Vec<_> = groups.map(|group| sides(&group.kind)).collect();
                let shared = first
                    .iter()
                    .filter(|side| others.iter().all(|sides| sides.contains(side)));
                let shared: Vec<_> = shared.map(|side| Choice::Labels(Some(*side))).collect();
                match shared.is_empty() {
                    true => vec![Choice::Labels(None)],
                    false => shared,
                }
            }
            Element::Table => {
                let along =
                    |kind: &Kind| matches!(kind, Kind::Bar(_) | Kind::Line(_) | Kind::Area(_));
                let all = self.groups.iter().all(|group| along(&group.kind));
                match all && !self.axes.is_empty() {
                    true => vec![Choice::Table { keys: true }, Choice::Table { keys: false }],
                    false => Vec::new(),
                }
            }
            Element::Errors if any(draws_errors) => vec![
                Choice::Errors(Spread::StandardError),
                Choice::Errors(Spread::Percent),
                Choice::Errors(Spread::Deviation),
            ],
            // Seen from above, the surface hides them.
            Element::Gridlines if any(|kind| matches!(kind, Kind::Surface(at) if at.contour)) => {
                Vec::new()
            }
            Element::Gridlines => {
                let ruled = axes.filter(|i| {
                    let axis = &self.axes[*i];
                    axis.kind != AxisKind::Series
                        && (!axis.deleted || axis.major_gridlines.is_some())
                });
                let ruled: Vec<usize> = ruled.collect();
                let major = ruled.iter().map(|i| Choice::MajorGridlines(*i));
                let minor = ruled.iter().map(|i| Choice::MinorGridlines(*i));
                major.chain(minor).collect()
            }
            Element::Legend => [
                LegendSide::Right,
                LegendSide::Top,
                LegendSide::Left,
                LegendSide::Bottom,
            ]
            .map(Choice::Legend)
            .to_vec(),
            Element::Lines => [
                (
                    Choice::DropLines,
                    lines(|group| drop_lines(&mut group.kind).is_some()),
                ),
                (
                    Choice::HighLowLines,
                    lines(|group| high_low_lines(group).is_some()),
                ),
                (
                    Choice::SeriesLines,
                    lines(|group| series_lines(&mut group.kind).is_some()),
                ),
            ]
            .into_iter()
            .filter_map(|(choice, there)| there.then_some(choice))
            .collect(),
            Element::Trendline if any(takes_trends) => vec![
                Choice::Trendline(Trending::Linear),
                Choice::Trendline(Trending::Exponential),
                Choice::Trendline(Trending::Forecast),
                Choice::Trendline(Trending::MovingAverage),
            ],
            Element::UpDownBars if lines(|group| up_down_bars(group).is_some()) => {
                vec![Choice::UpDownBars]
            }
            _ => Vec::new(),
        }
    }

    /// Whether the chart, or the series `of`, has any of an element.
    pub fn has(&self, element: Element, of: Option<SeriesAt>) -> bool {
        match element {
            // Labels and lines can be there in a way that is not offered.
            Element::Title => self.title.is_some(),
            Element::Legend => self.legend.is_some(),
            Element::Labels => self
                .series_of(of)
                .any(|(group, series)| labels_of(group, series).is_some()),
            Element::Errors => self.series_of(of).any(|(_, one)| !one.errors.is_empty()),
            Element::Trendline => {
                let mut series = self.series_of(of);
                series.any(|(_, one)| !one.trendlines.is_empty())
            }
            _ => {
                let mut choices = self.choices(element, of).into_iter();
                choices.any(|choice| self.is_on(choice, of))
            }
        }
    }

    /// Whether a choice is what the chart, or the series `of`, has.
    pub fn is_on(&self, choice: Choice, of: Option<SeriesAt>) -> bool {
        let axis = |i: usize, test: fn(&Axis) -> bool| self.axes.get(i).is_some_and(test);
        let lines = |test: fn(&mut Group) -> bool| self.groups.clone().iter_mut().any(test);
        match choice {
            Choice::Axis(i) => axis(i, |axis| !axis.deleted),
            Choice::AxisTitle(i) => axis(i, |axis| axis.title.is_some()),
            Choice::Title { over } => {
                let title = self.title.as_ref();
                title.is_some_and(|title| title.overlay == over && title.place.is_none())
            }
            Choice::Labels(side) => {
                let labelled = self.series_of(of).filter_map(|(group, series)| {
                    let labels = labels_of(group, series)?;
                    Some(labels.look.side.unwrap_or_else(|| own_side(&group.kind)))
                });
                let labelled: Vec<LabelSide> = labelled.collect();
                let stands = |at: &LabelSide| side.is_none_or(|side| side == *at);
                !labelled.is_empty() && labelled.iter().all(stands)
            }
            Choice::Table { keys } => {
                let table = self.data_table.as_ref();
                table.is_some_and(|table| table.keys == keys)
            }
            Choice::Errors(spread) => self
                .series_of(of)
                .any(|(_, one)| one.errors.iter().any(|bars| spread.is(&bars.amount))),
            Choice::MajorGridlines(i) => axis(i, |axis| axis.major_gridlines.is_some()),
            Choice::MinorGridlines(i) => axis(i, |axis| axis.minor_gridlines.is_some()),
            Choice::Legend(side) => {
                let legend = self.legend.as_ref();
                legend.is_some_and(|legend| legend.side == side && legend.place.is_none())
            }
            Choice::DropLines => {
                lines(|group| drop_lines(&mut group.kind).is_some_and(|look| look.is_some()))
            }
            Choice::HighLowLines => {
                lines(|group| high_low_lines(group).is_some_and(|look| look.is_some()))
            }
            Choice::SeriesLines => {
                lines(|group| series_lines(&mut group.kind).is_some_and(|look| look.is_some()))
            }
            Choice::Trendline(trending) => self
                .series_of(of)
                .any(|(_, one)| one.trendlines.iter().any(|line| trending.is(line))),
            Choice::UpDownBars => {
                lines(|group| up_down_bars(group).is_some_and(|bars| bars.is_some()))
            }
        }
    }

    /// Puts an element on as it is by itself, or takes all of it off: for
    /// the series `of` alone, where it goes with series.
    pub fn show(&mut self, element: Element, on: bool, of: Option<SeriesAt>) {
        if !on {
            match element {
                Element::Title => self.title = None,
                Element::Legend => self.legend = None,
                Element::Table => self.data_table = None,
                Element::Labels => self.turn(Choice::Labels(None), false, of),
                Element::Errors => self.each_of(of, &mut |_, one| one.errors.clear()),
                Element::Trendline => self.each_of(of, &mut |_, one| one.trendlines.clear()),
                _ => {
                    // From the last: axis titles are listed while their axes
                    // are there.
                    for choice in self.choices(element, of) {
                        self.turn(choice, false, of);
                    }
                }
            }
            return;
        }
        if self.has(element, of) {
            return;
        }
        // The axes of the second plane that Office hides stay hidden.
        let hidden = |chart: &Chart, i: usize| {
            let axis = &chart.axes[i];
            let mut groups = chart.groups.iter();
            let own = groups.find(|group| group.axes.contains(&axis.id));
            axis.kind != AxisKind::Value && own.is_some_and(|group| chart.is_second(group))
        };
        let choices = self.choices(element, of);
        let wanted: Vec<Choice> = match element {
            Element::Axes => choices
                .into_iter()
                .filter(|choice| !matches!(choice, Choice::Axis(i) if hidden(self, *i)))
                .collect(),
            Element::AxisTitles => choices,
            Element::Labels => vec![Choice::Labels(None)],
            Element::Gridlines => {
                let of_values = |choice: &Choice| match choice {
                    Choice::MajorGridlines(i) => self.axes[*i].kind == AxisKind::Value,
                    _ => false,
                };
                let first = choices.iter().copied().find(of_values);
                first.or(choices.first().copied()).into_iter().collect()
            }
            _ => choices.into_iter().take(1).collect(),
        };
        for choice in wanted {
            self.turn(choice, true, of);
        }
    }

    /// Turns one choice on or off. Where an element is there in one way at
    /// a time, turning one on takes the place of the other, and turning one
    /// off takes the element away.
    pub fn turn(&mut self, choice: Choice, on: bool, of: Option<SeriesAt>) {
        let size = self.text.size.unwrap_or(9.0);
        fn put<T: Default>(thing: Option<&mut Option<T>>, on: bool, new: impl FnOnce() -> T) {
            if let Some(thing) = thing {
                *thing = match (on, thing.take()) {
                    (true, was) => Some(was.unwrap_or_else(new)),
                    (false, _) => None,
                };
            }
        }
        let ruled = |share: f64| {
            let mut line = hairline();
            line.ink = soft_text(share).into();
            Look::lined(line)
        };
        let axis = match choice {
            Choice::Axis(i)
            | Choice::AxisTitle(i)
            | Choice::MajorGridlines(i)
            | Choice::MinorGridlines(i) => self.axes.get_mut(i),
            _ => None,
        };
        match choice {
            Choice::Axis(_) => {
                if let Some(axis) = axis {
                    axis.deleted = !on;
                }
            }
            Choice::AxisTitle(_) => put(axis.map(|axis| &mut axis.title), on, || {
                new_title(size * 10.0 / 9.0)
            }),
            Choice::MajorGridlines(_) => {
                put(axis.map(|axis| &mut axis.major_gridlines), on, || {
                    ruled(0.15)
                })
            }
            Choice::MinorGridlines(_) => {
                put(axis.map(|axis| &mut axis.minor_gridlines), on, || {
                    ruled(0.05)
                })
            }
            Choice::Title { over } => {
                put(Some(&mut self.title), on, || new_title(size * 14.0 / 9.0));
                if let Some(title) = &mut self.title {
                    (title.overlay, title.place) = (over, None);
                }
            }
            Choice::Table { keys } => {
                put(Some(&mut self.data_table), on, DataTable::default);
                if let Some(table) = &mut self.data_table {
                    table.keys = keys;
                }
            }
            Choice::Legend(side) => {
                put(Some(&mut self.legend), on, Legend::default);
                if let Some(legend) = &mut self.legend {
                    (legend.side, legend.place) = (side, None);
                }
            }
            Choice::Labels(side) => self.each_of(of, &mut |kind, one| {
                if !on || !takes_labels(kind) {
                    one.labels = None;
                    return;
                }
                let named = matches!(kind, Kind::Treemap { .. } | Kind::Sunburst);
                let labels = one.labels.get_or_insert_with(|| DataLabels {
                    look: LabelLook {
                        value: !named,
                        category: named,
                        ..LabelLook::default()
                    },
                    ..DataLabels::default()
                });
                if side.is_some_and(|side| sides(kind).contains(&side)) {
                    labels.look.side = side;
                    for label in labels.points.values_mut() {
                        label.place = None;
                        if let Some(look) = &mut label.look {
                            look.side = None;
                        }
                    }
                }
            }),
            Choice::Errors(spread) => self.each_of(of, &mut |kind, one| {
                one.errors.clear();
                if on && draws_errors(kind) {
                    let both = matches!(kind, Kind::Scatter | Kind::Bubble(_));
                    for along_x in [false, true].into_iter().filter(|x| both || !x) {
                        one.errors.push(ErrorBars {
                            along_x,
                            side: ErrorSide::Both,
                            amount: spread.amount(),
                            no_caps: false,
                            look: Look::default(),
                        });
                    }
                }
            }),
            Choice::Trendline(trending) => self.each_of(of, &mut |kind, one| {
                let there = one.trendlines.iter().any(|line| trending.is(line));
                match on {
                    true if !there && takes_trends(kind) => one.trendlines.push(trending.line()),
                    true => {}
                    false => one.trendlines.retain(|line| !trending.is(line)),
                }
            }),
            Choice::DropLines => {
                for group in &mut self.groups {
                    put(drop_lines(&mut group.kind), on, || ruled(0.35));
                }
            }
            Choice::HighLowLines => {
                for group in &mut self.groups {
                    put(high_low_lines(group), on, || ruled(0.75));
                }
            }
            Choice::SeriesLines => {
                for group in &mut self.groups {
                    put(series_lines(&mut group.kind), on, || ruled(0.35));
                }
            }
            Choice::UpDownBars => {
                for group in &mut self.groups {
                    put(up_down_bars(group), on, crate::kinds::up_down_bars);
                }
            }
        }
    }

    fn groups_of(&self, of: Option<SeriesAt>) -> impl Iterator<Item = &Group> {
        let groups = self.groups.iter().enumerate();
        groups.filter_map(move |(g, group)| of.is_none_or(|of| of.group == g).then_some(group))
    }

    /// The series an element of series is asked about: one, or all.
    fn series_of(&self, of: Option<SeriesAt>) -> impl Iterator<Item = (&Group, &Series)> {
        let groups = self.groups.iter().enumerate();
        groups.flat_map(move |(g, group)| {
            let series = group.series.iter().enumerate();
            let wanted =
                series.filter(move |(s, _)| of.is_none_or(|of| (of.group, of.series) == (g, *s)));
            wanted.map(move |(_, series)| (group, series))
        })
    }

    fn each_of(&mut self, of: Option<SeriesAt>, change: &mut dyn FnMut(&Kind, &mut Series)) {
        for (g, group) in self.groups.iter_mut().enumerate() {
            if of.is_some_and(|of| of.group != g) {
                continue;
            }
            // What all series share goes to each, so that one can differ.
            if let Some(shared) = group.labels.take() {
                for series in &mut group.series {
                    series.labels.get_or_insert_with(|| shared.clone());
                }
            }
            for (s, series) in group.series.iter_mut().enumerate() {
                if of.is_none_or(|of| of.series == s) {
                    change(&group.kind, series);
                }
            }
        }
    }
}
