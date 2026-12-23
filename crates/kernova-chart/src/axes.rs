//! The axes: measuring by them, and drawing them around the plot.

use crate::data;
use crate::dates;
use crate::layout::{GAP, Layout, push_look, push_shape};
use crate::look;
use crate::model::{
    Axis, AxisKind, AxisLabels, Categories, Crosses, Group, Kind, Numbers, Side, Ticks, TimeUnit,
    Title,
};
use crate::picture::{Mark, Part};
use crate::plot::{self, Layer};
use crate::scale::{Bands, Scale, Wanted};
use crate::solid;
use crate::table;
use crate::text::{Block, Flush, Hand, shortened};
use kernova_drawing::style::{Effects, Fill};
use kernova_drawing::{Path, Rect};
use std::borrow::Cow;

/// How long an axis's ticks are on each side of it, in points.
const TICK: f32 = 3.5;
/// The most labels there are of a level that groups others, or in a table.
const MOST_LABELS: usize = 4000;
/// How many labels are measured to see how far apart they have to be.
const LOOKED_AT: usize = 400;

/// What is measured along an axis.
#[derive(Clone, Debug)]
pub(crate) enum Measure {
    Values(Scale),
    Bands(Bands),
}

/// An axis over a plot of a certain size.
pub(crate) struct Ruler {
    /// Its place among the chart's axes.
    pub axis: usize,
    pub across: bool,
    pub measure: Measure,
}

impl Ruler {
    /// Where a share of the way along the axis is.
    pub fn place(&self, share: f64, plot: Rect) -> f32 {
        if self.across {
            plot.x + share as f32 * plot.width
        } else {
            plot.bottom() - share as f32 * plot.height
        }
    }

    pub fn scale(&self) -> Option<&Scale> {
        match &self.measure {
            Measure::Values(scale) => Some(scale),
            Measure::Bands(_) => None,
        }
    }

    pub fn bands(&self) -> Option<&Bands> {
        match &self.measure {
            Measure::Values(_) => None,
            Measure::Bands(bands) => Some(bands),
        }
    }

    /// Where another axis crosses this one.
    pub fn crossing(&self, crosses: Crosses) -> f64 {
        match (&self.measure, crosses) {
            (Measure::Values(scale), Crosses::Auto) => scale.share_within(scale.base()),
            (Measure::Values(scale), Crosses::Min) => scale.share_within(scale.min),
            (Measure::Values(scale), Crosses::Max) => scale.share_within(scale.max),
            (Measure::Values(scale), Crosses::At(value)) => scale.share_within(value),
            (Measure::Bands(bands), Crosses::Auto | Crosses::Min) => bands.edge(0),
            (Measure::Bands(bands), Crosses::Max) => bands.edge(if bands.between {
                bands.count
            } else {
                bands.count - 1
            }),
            (Measure::Bands(bands), Crosses::At(number)) => {
                bands.edge((number - 1.0).clamp(0.0, bands.count as f64) as usize)
            }
        }
    }

    /// The end where the axis's lowest value, or first category, is.
    fn low_end(&self) -> f64 {
        self.crossing(Crosses::Min)
    }
}

/// Two axes that points are placed by.
pub(crate) struct Plane<'a> {
    /// The category axis, or a scatter chart's x axis.
    pub along: &'a Ruler,
    pub up: &'a Ruler,
    pub plot: Rect,
}

impl Plane<'_> {
    /// The place that is this far along both axes.
    pub fn at(&self, along: f64, up: f64) -> (f32, f32) {
        let a = self.along.place(along, self.plot);
        let b = self.up.place(up, self.plot);
        if self.along.across { (a, b) } else { (b, a) }
    }

    /// How far up the value axis a value is, though off its ends.
    pub fn up_of(&self, value: f64) -> Option<f64> {
        self.up.scale()?.share(value)
    }

    /// The value axis's own zero, on the axis.
    pub fn floor(&self) -> f64 {
        self.up
            .scale()
            .map_or(0.0, |scale| scale.share_within(scale.base()))
    }

    /// How far along a point of a series is.
    pub fn along_of(&self, group: &Group, series: usize, point: usize) -> Option<f64> {
        match &self.along.measure {
            Measure::Bands(bands) => bands.of_point(point),
            Measure::Values(scale) => scale.share(data::x_of(group.series.get(series)?, point)?),
        }
    }

    /// How far along a trend's x is: a scatter chart's own, or a category's
    /// number.
    pub fn along_of_x(&self, x: f64) -> Option<f64> {
        match &self.along.measure {
            Measure::Bands(bands) => match &bands.dates {
                // Between two dates as far as between their numbers.
                Some(dates) => {
                    let at = |i: usize| dates.of_points.get(i).copied().flatten();
                    let before = (x.floor() as usize).saturating_sub(1);
                    let from = at(before)? as f64;
                    let to = at(before + 1).map_or(from + 1.0, |to| to as f64);
                    Some(bands.center(from + (to - from) * (x - 1.0 - before as f64)))
                }
                None => Some(bands.center(x - 1.0)),
            },
            Measure::Values(scale) => scale.share(x),
        }
    }
}

/// How the axes of a plot lie on the page: flat, or around a box that is
/// seen at a slant.
pub(crate) trait Frame {
    /// The plot's front, by which things along the axes are measured.
    fn front(&self) -> Rect;

    /// Everything of the plot, which what is around it keeps clear of.
    fn reach(&self) -> Rect;

    /// The place of a share along an axis that crosses its other one at
    /// `cross`.
    fn at(&self, ruler: &Ruler, cross: f64, share: f64) -> (f32, f32);

    /// Where an axis crosses its other one that would cross it at `cross` on
    /// a flat plot.
    fn cross(&self, _: &Ruler, cross: f64) -> f64 {
        cross
    }

    /// How far below their places the labels beside an axis are, as a share
    /// of their height.
    fn drop(&self, _: &Ruler) -> f32 {
        0.0
    }

    /// How much further from an axis its labels are than on a flat plot.
    fn gap(&self, _: &Ruler) -> f32 {
        0.0
    }

    /// How far to a side the labels under an axis are that runs down the
    /// page as well as across it: from all to the left at -1 to all to the
    /// right at 1.
    fn lean(&self, _: &Ruler) -> f32 {
        0.0
    }

    /// Whether an axis's labels are above it or to its right. `far` says it
    /// of a flat plot.
    fn is_far(&self, ruler: &Ruler, far: bool) -> bool;

    /// Whether one sees along an axis, so that there is nothing of it to
    /// see.
    fn is_hidden(&self, ruler: &Ruler) -> bool;
}

/// Axes along the sides of a rectangle.
struct Flat(Rect);

impl Frame for Flat {
    fn front(&self) -> Rect {
        self.0
    }

    fn reach(&self) -> Rect {
        self.0
    }

    fn at(&self, ruler: &Ruler, cross: f64, share: f64) -> (f32, f32) {
        let plot = self.0;
        let along = ruler.place(share, plot);
        if ruler.across {
            (along, plot.bottom() - cross as f32 * plot.height)
        } else {
            (plot.x + cross as f32 * plot.width, along)
        }
    }

    fn is_far(&self, _: &Ruler, far: bool) -> bool {
        far
    }

    fn is_hidden(&self, _: &Ruler) -> bool {
        false
    }
}

/// What an axis measures, before how large the plot is is known.
enum Source<'a> {
    Values {
        data: Option<(f64, f64)>,
        whole: bool,
        format: String,
    },
    Bands {
        bands: Bands,
        names: Names<'a>,
    },
}

/// What is written along a category axis.
struct Names<'a> {
    /// The names next to the axis.
    first: Naming<'a>,
    /// How many places have one.
    count: usize,
    /// Those that group them, each with the places it is from and to.
    groups: Vec<Vec<(usize, usize, String)>>,
    /// Numbers or dates, which can be left out between others.
    ordered: bool,
}

/// How the places along an axis are named. There can be a great many of them,
/// of which few are written, so each is only worked out when it is.
enum Naming<'a> {
    Listed(Vec<String>),
    Names(&'a [Option<String>]),
    Numbers(&'a Numbers, String),
    Dates {
        first: i64,
        unit: TimeUnit,
        format: String,
    },
    /// 1, 2, 3.
    Counted,
}

impl Names<'_> {
    fn listed(first: Vec<String>, ordered: bool) -> Self {
        Names {
            count: first.len(),
            first: Naming::Listed(first),
            groups: Vec::new(),
            ordered,
        }
    }

    fn at(&self, layout: &Layout, place: usize) -> Option<Cow<'_, str>> {
        if place >= self.count {
            return None;
        }
        let numerals = layout.env.numerals;
        Some(match &self.first {
            Naming::Listed(names) => Cow::Borrowed(names.get(place)?.as_str()),
            Naming::Names(names) => match names.get(place) {
                Some(Some(name)) => Cow::Borrowed(name.as_str()),
                _ => Cow::Borrowed(""),
            },
            Naming::Numbers(numbers, format) => match numbers.get(place) {
                Some(value) => Cow::Owned(numerals.format(value, format)),
                None => Cow::Borrowed(""),
            },
            Naming::Dates {
                first,
                unit,
                format,
            } => {
                let serial = dates::of_step(first + place as i64, *unit, layout.chart.date1904);
                Cow::Owned(numerals.format(serial, format))
            }
            Naming::Counted => Cow::Owned((place + 1).to_string()),
        })
    }

    /// How wide the widest is of those at the places.
    fn widest(&self, layout: &Layout, hand: &Hand, places: impl IntoIterator<Item = usize>) -> f32 {
        places
            .into_iter()
            .filter_map(|place| self.at(layout, place))
            .map(|name| layout.env.fonts.measure(&name, &hand.font).width)
            .fold(0.0, f32::max)
    }
}

pub(crate) struct Rulers<'a> {
    pub axes: Vec<Axis>,
    sources: Vec<Option<Source<'a>>>,
}

/// Whether a kind of chart is drawn between axes.
fn has_axes(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Bar(_)
            | Kind::Line(_)
            | Kind::Area(_)
            | Kind::Scatter
            | Kind::Bubble(_)
            | Kind::Waterfall { .. }
            | Kind::Boxes(_)
            | Kind::Histogram(_)
            | Kind::Pareto(_)
            | Kind::Funnel { .. }
            | Kind::Surface(_)
    )
}

impl<'a> Rulers<'a> {
    pub fn of(layout: &Layout<'a>) -> Rulers<'a> {
        let chart = layout.chart;
        let mut axes = chart.axes.clone();
        let used: Vec<&'a Group> = chart
            .groups
            .iter()
            .filter(|group| has_axes(&group.kind))
            .collect();
        // A file can leave an axis out; it is measured by all the same.
        for group in &used {
            let sideways = matches!(&group.kind, Kind::Bar(bars) if bars.sideways);
            for (i, id) in group.axes.iter().take(2).enumerate() {
                if axes.iter().all(|axis| axis.id != *id) {
                    axes.push(Axis {
                        id: *id,
                        kind: if i == 0 && !matches!(group.kind, Kind::Scatter | Kind::Bubble(_)) {
                            AxisKind::Category { auto: true }
                        } else {
                            AxisKind::Value
                        },
                        side: if (i == 0) != sideways {
                            Side::Bottom
                        } else {
                            Side::Left
                        },
                        across: group.axes.get(1 - i).copied().unwrap_or(0),
                        deleted: true,
                        ..Axis::default()
                    });
                }
            }
        }
        let sources = axes
            .iter()
            .map(|axis| source(layout, axis, &used))
            .collect();
        Rulers { axes, sources }
    }

    pub fn is_empty(&self) -> bool {
        self.sources.iter().all(Option::is_none)
    }

    pub fn index_of(&self, id: u32) -> Option<usize> {
        self.axes.iter().position(|axis| axis.id == id)
    }

    /// The axes over a plot: how fine their steps are depends on its size.
    pub fn measure(&self, layout: &Layout, plot: Rect) -> Vec<Option<Ruler>> {
        self.axes
            .iter()
            .zip(&self.sources)
            .enumerate()
            .map(|(i, (axis, source))| {
                let across = axis.side.is_across() && axis.kind != AxisKind::Series;
                let measure = match source.as_ref()? {
                    Source::Bands { bands, .. } => Measure::Bands(bands.clone()),
                    Source::Values {
                        data,
                        whole,
                        format,
                    } => {
                        let wanted = Wanted {
                            min: axis.min,
                            max: axis.max,
                            major: axis.major,
                            minor: axis.minor,
                            log: axis.log,
                            reversed: axis.reversed,
                        };
                        let hand = layout.hand(&axis.text);
                        let line = layout.env.fonts.measure("0", &hand.font);
                        let scale = |most: f32| Scale::of(*data, &wanted, f64::from(most), *whole);
                        let most = if across {
                            // As wide as the longest label the axis would
                            // have with a middling number of steps.
                            let rough = scale(plot.width / (line.height() * 4.0));
                            let widest = [rough.min, rough.max - rough.major, rough.max]
                                .into_iter()
                                .map(|value| {
                                    let text = label_of(layout, axis, format, value);
                                    layout.env.fonts.measure(&text, &hand.font).width
                                })
                                .fold(0.0, f32::max);
                            plot.width / (widest + line.height() * 1.2).max(line.height() * 3.4)
                        } else {
                            (plot.height / (line.height() * 1.55)).max(3.0)
                        };
                        Measure::Values(scale(most))
                    }
                };
                Some(Ruler {
                    axis: i,
                    across,
                    measure,
                })
            })
            .collect()
    }
}

pub(crate) fn is_date_format(code: &str) -> bool {
    let mut quoted = false;
    let mut bare = String::new();
    for letter in code.chars() {
        match letter {
            '"' => quoted = !quoted,
            _ if !quoted => bare.push(letter.to_ascii_lowercase()),
            _ => {}
        }
    }
    !bare.contains("general") && bare.contains(['y', 'd', 'm'])
}

fn source<'a>(layout: &Layout<'a>, axis: &Axis, groups: &[&'a Group]) -> Option<Source<'a>> {
    let chart = layout.chart;
    let is_value = groups.iter().any(|group| {
        group.axes.get(1) == Some(&axis.id)
            || (matches!(group.kind, Kind::Pareto(_)) && group.axes.get(3) == Some(&axis.id))
            || (matches!(group.kind, Kind::Scatter | Kind::Bubble(_))
                && group.axes.first() == Some(&axis.id))
    });
    if is_value {
        let (range, whole) = data::value_range(chart, axis.id);
        let own = groups.iter().find_map(|group| {
            let series = group.series.first()?;
            // These count; what they count may be written otherwise.
            if matches!(&group.kind, Kind::Histogram(_) | Kind::Pareto(Some(_))) {
                return Some(String::new());
            }
            if group.axes.get(1) == Some(&axis.id) {
                return Some(series.values.format.clone());
            }
            match &series.categories {
                Categories::Numbers(numbers) if group.axes.first() == Some(&axis.id) => {
                    Some(numbers.format.clone())
                }
                _ => None,
            }
        });
        let is_pareto_line = groups.iter().any(|group| {
            matches!(group.kind, Kind::Pareto(_)) && group.axes.get(3) == Some(&axis.id)
        });
        // Its line ends at the whole, not a twentieth past it.
        let whole = whole || is_pareto_line;
        let format = match &axis.format {
            Some(format) => format.clone(),
            None if whole || is_pareto_line => "0%".into(),
            None => own.unwrap_or_default(),
        };
        return Some(Source::Values {
            data: range.0,
            whole,
            format,
        });
    }
    // The axis of depth has the series' names on it.
    let deep = groups
        .iter()
        .find(|group| solid::is_deep(&group.kind) && group.axes.get(2) == Some(&axis.id));
    if let Some(group) = deep {
        let between = !matches!(group.kind, Kind::Surface(_));
        let names = group
            .series
            .iter()
            .map(|series| layout.series_name(&series.name.text, series.id as usize));
        return Some(Source::Bands {
            bands: Bands::new(group.series.len(), between, axis.reversed),
            names: Names::listed(names.collect(), false),
        });
    }
    let on_it: Vec<&'a Group> = groups
        .iter()
        .copied()
        .filter(|group| {
            group.axes.first() == Some(&axis.id)
                || (matches!(group.kind, Kind::Pareto(_)) && group.axes.get(2) == Some(&axis.id))
        })
        .collect();
    if on_it.is_empty() {
        return None;
    }
    // Categories that are worked out of the data.
    let made = on_it.iter().find_map(|group| match group.kind {
        Kind::Histogram(_) | Kind::Pareto(_) => {
            let made = data::columns(layout.env.numerals, group);
            Some((made.names, made.binned))
        }
        Kind::Boxes(_) => {
            let names = data::shared(group).names.into_iter();
            Some((names.map(Option::unwrap_or_default).collect(), false))
        }
        _ => None,
    });
    if let Some((first, ordered)) = made {
        return Some(Source::Bands {
            bands: Bands::new(first.len(), true, axis.reversed),
            names: Names::listed(first, ordered),
        });
    }
    let count = on_it
        .iter()
        .map(|group| data::count(group) + data::trend_room(group))
        .max()
        .unwrap_or(0);
    let mut series = on_it.iter().flat_map(|group| &group.series);
    let categories = series
        .find(|series| !series.categories.is_empty())
        .map(|series| &series.categories);
    // A surface goes from the first category to the last, whatever is said.
    let sheet = |group: &&Group| matches!(group.kind, Kind::Surface(_));
    let between = axis.between && !on_it.iter().any(sheet);
    let format = |own: &str| axis.format.clone().unwrap_or_else(|| own.to_owned());
    if let Some(Categories::Numbers(numbers)) = categories {
        let dated = match axis.kind {
            AxisKind::Date => true,
            AxisKind::Category { auto } => auto && is_date_format(&numbers.format),
            _ => false,
        };
        if dated
            && let Some(bands) = Bands::of_dates(
                &numbers.values,
                axis.base_unit,
                (axis.min, axis.max),
                between,
                axis.reversed,
                chart.date1904,
            )
        {
            let dates = bands.dates.as_ref()?;
            let first = Naming::Dates {
                first: dates.first,
                unit: dates.unit,
                format: format(&numbers.format),
            };
            return Some(Source::Bands {
                names: Names {
                    first,
                    count: bands.count,
                    groups: Vec::new(),
                    ordered: true,
                },
                bands,
            });
        }
    }
    let bands = Bands::new(count, between, axis.reversed);
    let mut names = Names {
        first: Naming::Counted,
        count: bands.count,
        groups: Vec::new(),
        ordered: true,
    };
    match categories {
        Some(Categories::Numbers(numbers)) => {
            names.first = Naming::Numbers(numbers, format(&numbers.format));
        }
        Some(Categories::Names { levels, .. }) => {
            names.ordered = false;
            let own = levels.first().map_or(&[][..], Vec::as_slice);
            names.first = Naming::Names(own);
            if levels.len() > 1 {
                let mut flat: Vec<String> = Vec::new();
                if axis.flat_levels {
                    let name = |i: usize| own.get(i).cloned().flatten().unwrap_or_default();
                    flat = (0..bands.count).map(name).collect();
                }
                for level in &levels[1..] {
                    let starts: Vec<usize> = (0..bands.count)
                        .filter(|i| *i == 0 || level.get(*i).is_some_and(Option::is_some))
                        .take(if axis.flat_levels {
                            usize::MAX
                        } else {
                            MOST_LABELS
                        })
                        .collect();
                    let ends = starts.iter().skip(1).copied().chain([bands.count]);
                    let spans = starts.iter().zip(ends).map(|(from, to)| {
                        let name = level.get(*from).cloned().flatten();
                        (*from, to, name.unwrap_or_default())
                    });
                    if axis.flat_levels {
                        for (from, to, outer) in spans {
                            for own in &mut flat[from..to] {
                                *own = format!("{outer} {own}").trim().to_owned();
                            }
                        }
                    } else {
                        names.groups.push(spans.collect());
                    }
                }
                if axis.flat_levels {
                    names.first = Naming::Listed(flat);
                }
            }
        }
        None => {}
    }
    Some(Source::Bands { bands, names })
}

pub(crate) fn label_of(layout: &Layout, axis: &Axis, format: &str, value: f64) -> String {
    let by = axis.units.as_ref().map_or(1.0, |units| units.by);
    let value = if by > 0.0 { value / by } else { value };
    layout.env.numerals.format(value, format)
}

/// Lays the plot area out in `room`, axes and all, and draws it. Returns
/// the plot inside the axes.
pub(crate) fn draw(layout: &mut Layout, rulers: Rulers, room: Rect) -> Rect {
    let fitted = fit(layout, &rulers, room, Flat);
    let (Flat(plot), made, mut marks) = (fitted.frame, fitted.made, fitted.marks);
    layout.taken.add(&marks);
    layout.plot_background(plot);
    gridlines(layout, &rulers, &made, plot);
    plot::draw_on_axes(layout, &rulers, &made, plot, Layer::Under);
    let titles = split_titles(&mut marks);
    layout.marks.append(&mut marks);
    plot::draw_on_axes(layout, &rulers, &made, plot, Layer::Over);
    layout.marks.extend(titles);
    plot
}

/// Takes the axes' titles, which come last, off the other marks.
pub(crate) fn split_titles(marks: &mut Vec<Mark>) -> Vec<Mark> {
    let titles = marks
        .iter()
        .position(|mark| matches!(mark.part, Part::AxisTitle(_)))
        .unwrap_or(marks.len());
    marks.split_off(titles)
}

/// A plot that leaves room for all that is written around it.
pub(crate) struct Fitted<F> {
    pub frame: F,
    pub made: Vec<Option<Ruler>>,
    /// The axes, their titles last.
    pub marks: Vec<Mark>,
}

/// Finds the largest plot in `room` that its axes fit around. `frame` makes
/// one of a rectangle.
pub(crate) fn fit<F: Frame>(
    layout: &Layout,
    rulers: &Rulers,
    room: Rect,
    frame: impl Fn(Rect) -> F,
) -> Fitted<F> {
    let place = layout.chart.plot_place;
    let inner = place.is_some_and(|place| place.inner);
    let outer = layout.set_place(place, room);
    let mut plot = outer;
    // What the axes need depends on the plot's size, and the other way
    // round; a few turns settle it.
    let mut turn = 0;
    loop {
        let frame = frame(plot);
        let made = rulers.measure(layout, frame.front());
        let (marks, bounds) = dress(layout, rulers, &made, &frame);
        let fitted = Fitted { frame, made, marks };
        let left = outer.x - bounds.x;
        let top = outer.y - bounds.y;
        let right = bounds.right() - outer.right();
        let bottom = bounds.bottom() - outer.bottom();
        let settled = [left, top, right, bottom].iter().all(|off| off.abs() < 0.3);
        turn += 1;
        if inner || turn >= 7 || (turn > 1 && settled) {
            return fitted;
        }
        let x = plot.x + left;
        let y = plot.y + top;
        plot = Rect::new(
            x,
            y,
            (plot.right() - right - x).max(outer.width * 0.1).max(1.0),
            (plot.bottom() - bottom - y)
                .max(outer.height * 0.1)
                .max(1.0),
        );
    }
}

impl Rulers<'_> {
    /// The axes a group is drawn by.
    pub fn plane<'a>(
        &self,
        made: &'a [Option<Ruler>],
        group: &Group,
        plot: Rect,
    ) -> Option<Plane<'a>> {
        let ruler = |i: usize| {
            let index = self.index_of(*group.axes.get(i)?)?;
            made.get(index)?.as_ref()
        };
        Some(Plane {
            along: ruler(0)?,
            up: ruler(1)?,
            plot,
        })
    }

    /// The second pair of axes a group has of its own: a Pareto chart's.
    pub fn second_plane<'a>(
        &self,
        made: &'a [Option<Ruler>],
        group: &Group,
        plot: Rect,
    ) -> Option<Plane<'a>> {
        let ruler = |i: usize| {
            let index = self.index_of(*group.axes.get(i)?)?;
            made.get(index)?.as_ref()
        };
        Some(Plane {
            along: ruler(0)?,
            up: ruler(3)?,
            plot,
        })
    }

    /// Whether a group is on the second pair of axes: drawn over the rest.
    pub fn is_secondary(&self, group: &Group) -> bool {
        let up = group.axes.get(1).and_then(|id| self.index_of(*id));
        let first = self
            .sources
            .iter()
            .position(|source| matches!(source, Some(Source::Values { .. })));
        up != first
    }
}

fn gridlines(layout: &mut Layout, rulers: &Rulers, made: &[Option<Ruler>], plot: Rect) {
    let mut marks = Vec::new();
    for minor in [true, false] {
        for ruler in made.iter().flatten() {
            let axis = &rulers.axes[ruler.axis];
            let look = if minor {
                &axis.minor_gridlines
            } else {
                &axis.major_gridlines
            };
            let Some(look) = look else { continue };
            let mut path = Path::new();
            for share in tick_shares(axis, ruler, minor) {
                let at = ruler.place(share, plot);
                if ruler.across {
                    path.move_to(at, plot.y).line_to(at, plot.bottom());
                } else {
                    path.move_to(plot.x, at).line_to(plot.right(), at);
                }
            }
            let (part, line) = if minor {
                (Part::MinorGridlines(ruler.axis), look::rule(look, 0.05))
            } else {
                (Part::MajorGridlines(ruler.axis), look::rule(look, 0.15))
            };
            push_shape(
                &mut marks,
                part,
                path,
                Fill::None,
                line,
                look.effects.clone(),
            );
        }
    }
    layout.marks.append(&mut marks);
}

/// Where along an axis its ticks and gridlines are.
pub(crate) fn tick_shares(axis: &Axis, ruler: &Ruler, minor: bool) -> Vec<f64> {
    match &ruler.measure {
        Measure::Values(scale) => {
            let ticks = if minor {
                scale.minor_ticks()
            } else {
                scale.ticks()
            };
            ticks
                .into_iter()
                .filter_map(|value| scale.share(value))
                .filter(|share| (-1e-6..=1.0 + 1e-6).contains(share))
                .collect()
        }
        Measure::Bands(bands) => {
            if minor && bands.dates.is_none() {
                return Vec::new();
            }
            let every = if minor {
                1
            } else {
                axis.tick_every.unwrap_or(1).max(1) as usize
            };
            let last = if bands.between {
                bands.count
            } else {
                bands.count - 1
            };
            // More ticks than can be told apart are only a smear.
            let every = every.max(last.div_ceil(600));
            (0..=last)
                .step_by(every)
                .map(|place| bands.edge(place))
                .collect()
        }
    }
}

/// Draws the axes' lines, ticks, labels and titles, and how far they reach.
/// Titles come last.
fn dress(
    layout: &Layout,
    rulers: &Rulers,
    made: &[Option<Ruler>],
    frame: &dyn Frame,
) -> (Vec<Mark>, Rect) {
    let plot = frame.front();
    let mut marks = Vec::new();
    let mut bounds = frame.reach();
    let mut lines = Vec::new();
    let table = layout.chart.data_table.as_ref();
    let mut tabled = None;
    for ruler in made.iter().flatten() {
        let axis = &rulers.axes[ruler.axis];
        if axis.deleted || frame.is_hidden(ruler) {
            continue;
        }
        let other = rulers
            .index_of(axis.across)
            .and_then(|index| made[index].as_ref());
        let share = other.map_or(0.0, |other| other.crossing(axis.crosses));
        let share = frame.cross(ruler, share);
        // Labels are outside where the axis is at an end of the other.
        let far = share > 1.0 - 1e-6;
        let (label_share, label_far) = match axis.labels {
            AxisLabels::Low | AxisLabels::High => {
                let low = other.map_or(0.0, Ruler::low_end);
                let low = if axis.labels == AxisLabels::Low {
                    low
                } else {
                    1.0 - low
                };
                (low, low > 0.5)
            }
            _ => (share, far),
        };
        let far = frame.is_far(ruler, far);
        let label_far = frame.is_far(ruler, label_far);
        let line_at = |along: f64| frame.at(ruler, share, along);
        let label_at = |along: f64| frame.at(ruler, label_share, along);
        let is_date_or_name = ruler.bands().is_some();
        axis_line(axis, ruler, &line_at, far, &mut lines, is_date_or_name);
        let ticks = match axis.major_ticks {
            Ticks::Outside | Ticks::Cross if axis.labels == AxisLabels::NextToAxis => TICK,
            _ => 0.0,
        };
        let labels = marks.len();
        if axis.labels != AxisLabels::None {
            let gap = ticks + 4.0 * axis.label_offset.clamp(0.0, 10.0) + frame.gap(ruler);
            let at = Labels {
                at: &label_at,
                far: label_far,
                gap,
                lean: frame.lean(ruler),
                drop: frame.drop(ruler),
            };
            match &rulers.sources[ruler.axis] {
                Some(Source::Values { format, .. }) => {
                    value_labels(layout, axis, ruler, format, &at, &mut marks);
                }
                // The table says the names itself.
                Some(Source::Bands { names, .. }) if ruler.across && table.is_some() => {
                    tabled = Some((ruler, names));
                }
                Some(Source::Bands { names, .. }) => {
                    // Not the axis of depth: the table has the series' names.
                    if axis.kind != AxisKind::Series {
                        tabled = tabled.or(Some((ruler, names)));
                    }
                    band_labels(layout, axis, ruler, names, &at, &mut marks, &mut lines);
                }
                None => {}
            }
        }
        for mark in &marks[labels..] {
            if let Some(at) = mark.bounds() {
                bounds = bounds.union(at);
            }
        }
        if let Some(units) = &axis.units
            && let Some(title) = &units.label
        {
            let side = Part::DisplayUnits(ruler.axis);
            axis_title(
                layout,
                axis,
                title,
                side,
                label_far,
                plot,
                &mut bounds,
                &mut marks,
            );
        }
    }
    if let (Some(table), Some((ruler, names))) = (table, tabled) {
        let count = names.count.min(MOST_LABELS);
        // Under its own categories, or, where those go upwards, in columns
        // of its own.
        let (top, centers): (f32, Vec<f32>) =
            if let (true, Some(bands)) = (ruler.across, ruler.bands()) {
                let center = |place| frame.at(ruler, 0.0, bands.center(place as f64)).0;
                (plot.bottom(), (0..count).map(center).collect())
            } else {
                let column = plot.width / count.max(1) as f32;
                let center = |place| plot.x + column * (place as f32 + 0.5);
                (bounds.bottom() + GAP, (0..count).map(center).collect())
            };
        let heads: Vec<_> = (0..count)
            .filter_map(|place| names.at(layout, place))
            .collect();
        let at = table::draw(layout, table, plot, top, &heads, &centers, &mut marks);
        bounds = bounds.union(at);
    }
    let mut titles = Vec::new();
    for ruler in made.iter().flatten() {
        let axis = &rulers.axes[ruler.axis];
        let shown = !axis.deleted && !frame.is_hidden(ruler);
        let Some(title) = axis.title.as_ref().filter(|_| shown) else {
            continue;
        };
        let part = Part::AxisTitle(ruler.axis);
        let far = frame.is_far(ruler, matches!(axis.side, Side::Top | Side::Right));
        axis_title(
            layout,
            axis,
            title,
            part,
            far,
            plot,
            &mut bounds,
            &mut titles,
        );
    }
    lines.append(&mut marks);
    lines.append(&mut titles);
    (lines, bounds)
}

fn axis_line(
    axis: &Axis,
    ruler: &Ruler,
    at: &dyn Fn(f64) -> (f32, f32),
    far: bool,
    marks: &mut Vec<Mark>,
    names: bool,
) {
    let mut path = Path::new();
    let (from, to) = (at(0.0), at(1.0));
    path.move_to(from.0, from.1).line_to(to.0, to.1);
    // Outwards is down and left, or up and right at the far end.
    let out = if ruler.across == far { -1.0 } else { 1.0 };
    let out = if ruler.across { out } else { -out };
    for (ticks, minor, length) in [
        (axis.major_ticks, false, TICK),
        (axis.minor_ticks, true, TICK * 0.6),
    ] {
        let (inside, outside) = match ticks {
            Ticks::None => continue,
            Ticks::Inside => (length, 0.0),
            Ticks::Outside => (0.0, length),
            Ticks::Cross => (length, length),
        };
        for share in tick_shares(axis, ruler, minor) {
            let (x, y) = at(share);
            if ruler.across {
                path.move_to(x, y - out * inside)
                    .line_to(x, y + out * outside);
            } else {
                path.move_to(x - out * inside, y)
                    .line_to(x + out * outside, y);
            }
        }
    }
    let line = look::rule(&axis.look, 0.25);
    // By itself only the axis of names has a line: the values' is said by
    // its gridlines.
    let line = if axis.look.line.is_none() && !names && axis.major_gridlines.is_some() {
        None
    } else {
        line
    };
    push_shape(
        marks,
        Part::Axis(ruler.axis),
        path,
        Fill::None,
        line,
        axis.look.effects.clone(),
    );
}

/// Where the labels of an axis go.
struct Labels<'a> {
    /// The line they are along.
    at: &'a dyn Fn(f64) -> (f32, f32),
    /// Above or to the right of it, rather than below or to the left.
    far: bool,
    gap: f32,
    /// As [`Frame::lean`] and [`Frame::drop`] say.
    lean: f32,
    drop: f32,
}

impl Labels<'_> {
    /// How far the line goes across the page, or up it.
    fn length(&self, across: bool) -> f32 {
        let (from, to) = ((self.at)(0.0), (self.at)(1.0));
        if across {
            (to.0 - from.0).abs()
        } else {
            (to.1 - from.1).abs()
        }
    }
}

fn value_labels(
    layout: &Layout,
    axis: &Axis,
    ruler: &Ruler,
    format: &str,
    labels: &Labels,
    marks: &mut Vec<Mark>,
) {
    let Some(scale) = ruler.scale() else { return };
    let hand = layout.hand(&axis.text);
    let angle = axis.text.rotation.unwrap_or(0.0);
    for value in scale.ticks() {
        let Some(share) = scale.share(value) else {
            continue;
        };
        if !(-1e-6..=1.0 + 1e-6).contains(&share) {
            continue;
        }
        let text = label_of(layout, axis, format, value);
        let block = Block::of(&text, &hand, f32::INFINITY, layout.env.fonts);
        let part = Part::Axis(ruler.axis);
        put(block, angle, ruler.across, share, labels, part, marks);
    }
}

/// Puts a label beside an axis at a share of it, turned by `angle`. A slanted one
/// has its end where it belongs, not its middle.
fn put(
    block: Block,
    angle: f32,
    across: bool,
    share: f64,
    labels: &Labels,
    part: Part,
    marks: &mut Vec<Mark>,
) {
    let (width, height) = block.turned_size(angle);
    let out = labels.gap;
    let down = if labels.far { -1.0 } else { 1.0 };
    let slanted = (1.0..=89.0).contains(&angle.abs());
    let (x, y) = (labels.at)(share);
    let middle = if across && slanted {
        let (sin, cos) = angle.to_radians().sin_cos();
        // The end of its middle line that is nearest the axis.
        let half = block.width / 2.0;
        let toward = if sin * down > 0.0 { 1.0 } else { -1.0 };
        let near = y + down * (out + block.height / 2.0 * cos);
        (x + toward * half * cos, near + toward * half * sin)
    } else if across {
        let x = x + labels.lean * width / 2.0;
        (x, y + down * (out + height / 2.0))
    } else {
        let y = y + labels.drop * height;
        (x - down * (out + width / 2.0), y)
    };
    let flush = match (across, labels.far) {
        (true, _) => Flush::Center,
        (false, true) => Flush::Left,
        (false, false) => Flush::Right,
    };
    block.place(part, middle, angle, flush, marks);
}

/// How category labels are written so that they do not run into each other.
struct Writing {
    /// How many places apart; or, for dates further apart than two weeks,
    /// how many months.
    every: Every,
    angle: f32,
    /// How wide each may be, and whether it may be broken into lines.
    room: f32,
    broken: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Every {
    Places(usize),
    Months(usize),
}

impl Every {
    /// How many places apart, about.
    fn places(self) -> usize {
        match self {
            Every::Places(places) => places.max(1),
            Every::Months(months) => (months * 30).max(1),
        }
    }

    /// The places on an axis, from its first.
    fn on(self, bands: &Bands, date1904: bool) -> Vec<usize> {
        match (self, &bands.dates) {
            (Every::Months(months), Some(dates)) if dates.unit == TimeUnit::Days => {
                let (year, month, day) = dates::civil(dates.first as f64, date1904);
                let first = year * 12 + i64::from(month) - 1;
                (0..)
                    .step_by(months.max(1))
                    .map(|later| {
                        let month = first + later;
                        let start = dates::of_step(month, TimeUnit::Months, date1904);
                        let next = dates::of_step(month + 1, TimeUnit::Months, date1904);
                        // The 31st of a shorter month is its last day.
                        let serial = (start + f64::from(day) - 1.0).min(next - 1.0);
                        (serial as i64 - dates.first).max(0) as usize
                    })
                    .take_while(|place| *place < bands.count)
                    .collect()
            }
            _ => (0..bands.count).step_by(self.places()).collect(),
        }
    }
}

/// The least distance between dates that reads well and is at least so many
/// places.
fn date_step(unit: TimeUnit, least: usize) -> Every {
    let first = |steps: &[usize]| {
        let known = steps.iter().copied().find(|step| *step >= least);
        known.unwrap_or(least.next_multiple_of(120))
    };
    match unit {
        TimeUnit::Days if least <= 14 => Every::Places(first(&[1, 2, 7, 14])),
        TimeUnit::Days => {
            let months = least.div_ceil(28);
            let known = [1, 2, 3, 6, 12, 24, 60, 120, 240, 600];
            let step = known.into_iter().find(|step| *step >= months);
            Every::Months(step.unwrap_or(months.next_multiple_of(1200)))
        }
        TimeUnit::Months => Every::Places(first(&[1, 2, 3, 6, 12, 24, 36, 60, 120])),
        TimeUnit::Years => Every::Places(first(&[1, 2, 5, 10, 20, 50, 100])),
    }
}

/// How far apart labels are that need this many places each.
fn step_of(need: f32, bands: &Bands, ordered: bool) -> Every {
    let least = need.ceil().max(1.0) as usize;
    match &bands.dates {
        Some(dates) => date_step(dates.unit, least),
        None if ordered && least > 2 => {
            // Every 5th or 10th reads better than every 7th.
            let power = 10usize.pow(least.ilog10());
            let step = [1, 2, 5, 10]
                .into_iter()
                .map(|step| step * power)
                .find(|step| *step >= least);
            Every::Places(step.unwrap_or(least))
        }
        None => Every::Places(least),
    }
}

/// How far apart a date axis's settings say its labels are.
fn set_step(axis: &Axis, bands: &Bands) -> Option<Every> {
    let dates = bands.dates.as_ref()?;
    let count = axis.major.filter(|major| *major >= 1.0)? as usize;
    Some(match (axis.major_unit.unwrap_or(dates.unit), dates.unit) {
        (TimeUnit::Years, TimeUnit::Days) => Every::Months(count * 12),
        (TimeUnit::Months, TimeUnit::Days) => Every::Months(count),
        (TimeUnit::Years, TimeUnit::Months) => Every::Places(count * 12),
        _ => Every::Places(count),
    })
}

fn fit_across(
    layout: &Layout,
    axis: &Axis,
    bands: &Bands,
    names: &Names,
    hand: &Hand,
    (length, rise): (f32, f32),
) -> Writing {
    let fonts = layout.env.fonts;
    let width = length * bands.width() as f32;
    let line = fonts.measure("0", &hand.font).height();
    let space = hand.font.size * 0.5;
    let some = names.count.div_ceil(LOOKED_AT).max(1);
    let longest = names.widest(layout, hand, (0..names.count).step_by(some));
    // The least step that leaves each label `need` of room.
    let steps = |need: f32| -> Every { step_of(need / width.max(1e-3), bands, names.ordered) };
    // The same for as much room as the labels written need, which can be
    // wider than those looked at.
    let apart = || {
        let mut widest = longest;
        loop {
            let every = steps(widest + space);
            let places = every.on(bands, layout.chart.date1904);
            let wider = if some > 1 {
                names.widest(layout, hand, places)
            } else {
                widest
            };
            if wider <= widest {
                return every;
            }
            widest = wider;
        }
    };
    let fixed = axis
        .label_every
        .map(|every| Every::Places(every.max(1) as usize))
        .or_else(|| set_step(axis, bands));
    let one = Every::Places(1);
    let upright = |every: Every, broken: bool| Writing {
        every,
        angle: 0.0,
        room: (width * every.places() as f32 - space).max(1.0),
        broken,
    };
    let slanted = |angle: f32, every: Every| {
        let (sin, _) = angle.to_radians().sin_cos();
        Writing {
            every,
            angle,
            room: layout.height * 0.28 / sin.abs().max(0.2),
            broken: false,
        }
    };
    if let Some(angle) = axis.text.rotation {
        if angle.abs() < 1.0 {
            let every = fixed.unwrap_or_else(|| {
                if names.ordered {
                    apart()
                } else {
                    steps(hand.font.size * 2.0)
                }
            });
            return upright(every, !names.ordered);
        }
        let need = line / angle.to_radians().sin().abs().max(0.2);
        return slanted(angle, fixed.unwrap_or_else(|| steps(need)));
    }
    // On an axis that runs down the page each is under the one before it.
    let under = rise * bands.width() as f32 >= line;
    if under {
        return Writing {
            room: f32::INFINITY,
            ..upright(fixed.unwrap_or(one), false)
        };
    }
    if longest + space <= width {
        return upright(fixed.unwrap_or(one), false);
    }
    if names.ordered {
        return upright(fixed.unwrap_or_else(apart), false);
    }
    // Broken into lines, where whole words fit and it stays short.
    let every = fixed.unwrap_or(one);
    let room = width * every.places() as f32 - space / 2.0;
    if room >= hand.font.size * 3.0 {
        let mut most = 0.0f32;
        let fits = (0..names.count).step_by(every.places()).all(|place| {
            let Some(name) = names.at(layout, place) else {
                return true;
            };
            let block = Block::of(&name, hand, room, fonts);
            most = most.max(block.height);
            block.fits(room) && block.line_count() <= 4
        });
        if fits && most < layout.height * 0.25 {
            return Writing {
                room,
                ..upright(every, true)
            };
        }
    }
    if width * every.places() as f32 >= line * 1.25 {
        return slanted(-45.0, every);
    }
    slanted(-90.0, fixed.unwrap_or_else(|| steps(line * 1.05)))
}

#[allow(clippy::too_many_arguments)]
fn band_labels(
    layout: &Layout,
    axis: &Axis,
    ruler: &Ruler,
    names: &Names,
    labels: &Labels,
    marks: &mut Vec<Mark>,
    lines: &mut Vec<Mark>,
) {
    let Some(bands) = ruler.bands() else { return };
    let fonts = layout.env.fonts;
    let hand = layout.hand(&axis.text);
    let part = Part::Axis(ruler.axis);
    let start = marks.len();
    let length = labels.length(ruler.across);
    if ruler.across {
        let rise = labels.length(false);
        let fitted = fit_across(layout, axis, bands, names, &hand, (length, rise));
        for place in fitted.every.on(bands, layout.chart.date1904) {
            let Some(name) = names.at(layout, place) else {
                break;
            };
            let block = if fitted.broken {
                Block::of(&name, &hand, fitted.room, fonts)
            } else {
                let name = shortened(&name, &hand.font, fitted.room, fonts);
                Block::of(&name, &hand, f32::INFINITY, fonts)
            };
            let share = bands.center(place as f64);
            put(block, fitted.angle, true, share, labels, part, marks);
        }
    } else {
        let line = fonts.measure("0", &hand.font).height();
        let high = length * bands.width() as f32;
        let every = match axis.label_every {
            Some(every) => Every::Places(every.max(1) as usize),
            None => set_step(axis, bands)
                .unwrap_or_else(|| step_of(line / high.max(1e-3), bands, names.ordered)),
        };
        let angle = axis.text.rotation.unwrap_or(0.0);
        let room = layout.width * 0.3;
        for place in every.on(bands, layout.chart.date1904) {
            let Some(name) = names.at(layout, place) else {
                break;
            };
            let mut block = Block::of(&name, &hand, room, fonts);
            let free = high * every.places() as f32;
            if block.height > free.max(line * 1.01) || !block.fits(room) {
                let name = shortened(&name, &hand.font, room, fonts);
                block = Block::of(&name, &hand, f32::INFINITY, fonts);
            }
            let share = bands.center(place as f64);
            put(block, angle, false, share, labels, part, marks);
        }
    }

    // The levels that group the names, each beyond the one before it.
    let mut reach = marks[start..]
        .iter()
        .filter_map(Mark::bounds)
        .reduce(Rect::union);
    for level in &names.groups {
        let Some(so_far) = reach else { break };
        let from = marks.len();
        let mut path = Path::new();
        let line = match (ruler.across, labels.far) {
            (true, false) => so_far.bottom(),
            (true, true) => so_far.y,
            (false, false) => so_far.x,
            (false, true) => so_far.right(),
        };
        let at = |share: f64| {
            let (x, y) = (labels.at)(share);
            if ruler.across { (x, line) } else { (line, y) }
        };
        let beyond = Labels {
            at: &at,
            gap: 3.0,
            far: labels.far,
            lean: 0.0,
            drop: 0.0,
        };
        let mut furthest = line;
        for (first, last, name) in level {
            let (a, b) = (bands.edge(*first), bands.edge(*last));
            let span = (a - b).abs() as f32 * length;
            let angle = if ruler.across { 0.0 } else { -90.0 };
            let name = shortened(name, &hand.font, (span - 4.0).max(1.0), fonts);
            let block = Block::of(&name, &hand, f32::INFINITY, fonts);
            let deep = block.height + beyond.gap * 2.0;
            furthest = match (ruler.across, labels.far) {
                (true, false) | (false, true) => furthest.max(line + deep),
                _ => furthest.min(line - deep),
            };
            put(
                block,
                angle,
                ruler.across,
                (a + b) / 2.0,
                &beyond,
                part,
                marks,
            );
        }
        for place in level.iter().map(|(first, ..)| *first).chain([bands.count]) {
            let (x, y) = (labels.at)(bands.edge(place));
            path.move_to(x, y);
            if ruler.across {
                path.line_to(x, furthest);
            } else {
                path.line_to(furthest, y);
            }
        }
        push_shape(
            lines,
            part,
            path,
            Fill::None,
            look::rule(&axis.look, 0.25),
            Effects::default(),
        );
        reach = marks[from..]
            .iter()
            .filter_map(Mark::bounds)
            .fold(reach, |reach, at| {
                Some(reach.map_or(at, |reach| reach.union(at)))
            });
    }
}

/// Puts a title beyond everything on its axis's side.
#[allow(clippy::too_many_arguments)]
fn axis_title(
    layout: &Layout,
    axis: &Axis,
    title: &Title,
    part: Part,
    far: bool,
    plot: Rect,
    bounds: &mut Rect,
    marks: &mut Vec<Mark>,
) {
    let deep = axis.kind == AxisKind::Series;
    let across = axis.side.is_across() && !deep;
    let mut text = title.text.over(&layout.chart.text);
    if text.bold.is_none() {
        text.bold = Some(true);
    }
    let angle = title
        .text
        .rotation
        .unwrap_or(if across || deep { 0.0 } else { -90.0 });
    let room = if across || angle.abs() < 1.0 {
        plot.width
    } else {
        plot.height.max(layout.height * 0.5)
    };
    let block = layout.title_block(title, &text, 10.0, room, || {
        layout.env.phrases.axis_title.clone()
    });
    let (width, height) = block.turned_size(angle);
    let (cx, cy) = plot.center();
    let middle = match (across, far) {
        (true, false) => (cx, bounds.bottom() + GAP + height / 2.0),
        (true, true) => (cx, bounds.y - GAP - height / 2.0),
        (false, false) => (bounds.x - GAP - width / 2.0, cy),
        // An axis into the page is at the foot of its side.
        (false, true) if deep => (
            bounds.right() + GAP + width / 2.0,
            (cy + plot.bottom()) / 2.0,
        ),
        (false, true) => (bounds.right() + GAP + width / 2.0, cy),
    };
    let own = block.rect_at(middle, angle);
    if !title.overlay {
        *bounds = bounds.union(own);
    }
    let at = layout.set_place(title.place, own);
    push_look(marks, part, at.grow(2.0), &title.look);
    let middle = (at.x + own.width / 2.0, at.y + own.height / 2.0);
    block.place(part, middle, angle, Flush::Center, marks);
}
