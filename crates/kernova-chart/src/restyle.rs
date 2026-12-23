//! A chart made into one of another kind: 更改图表类型. What the chart
//! says stays, only how it is drawn changes: its data, title, legend,
//! colours, labels, and what was set on its axes.

use crate::kinds::Table;
use crate::look::{is_linear, own_color, varies};
use crate::model::*;
use crate::{ChartKind, Family};
use kernova_drawing::Color;
use kernova_drawing::style::Fill;

/// The size of a chart's text where it says none, in points.
const TEXT_SIZE: f32 = 9.0;

impl Chart {
    /// Which of 插入图表's pictures the chart is; `None` for one that mixes
    /// kinds in a way of its own.
    pub fn kind(&self) -> Option<ChartKind> {
        use ChartKind as K;
        use Grouping::{Percent, Stacked, Standard};
        let group = self.groups.first()?;
        let marked = |group: &Group| {
            let is_none = |series: &Series| series.marker.symbol == Some(Symbol::None);
            !group.series.iter().all(is_none)
        };
        let lined = |group: &Group| {
            let is_none = |series: &Series| {
                let line = series.look.line.as_ref();
                line.is_some_and(|line| *line == no_line())
            };
            !group.series.iter().all(is_none)
        };
        if let [one, two] = &self.groups[..] {
            return match (&one.kind, &two.kind) {
                (Kind::Bar(_), Kind::Line(lines)) if lines.stock => {
                    Some(match lines.up_down_bars {
                        Some(_) => K::StockVolumeOpenHighLowClose,
                        None => K::StockVolumeHighLowClose,
                    })
                }
                (Kind::Bar(bars), Kind::Line(_)) if !bars.sideways && bars.body.is_none() => {
                    Some(match one.axes == two.axes {
                        true => K::ColumnLine,
                        false => K::ColumnLineSecondary,
                    })
                }
                (Kind::Area(_), Kind::Bar(bars)) if !bars.sideways => Some(K::AreaColumn),
                _ => None,
            };
        }
        if self.groups.len() != 1 {
            return None;
        }
        Some(match &group.kind {
            Kind::Bar(bars) => match (bars.sideways, bars.body, bars.grouping) {
                (false, None, Standard) => K::ColumnClustered,
                (false, None, Stacked) => K::ColumnStacked,
                (false, None, Percent) => K::ColumnPercent,
                (false, Some(_), Standard) if bars.deep => K::Column3d,
                (false, Some(_), Standard) => K::Column3dClustered,
                (false, Some(_), Stacked) => K::Column3dStacked,
                (false, Some(_), Percent) => K::Column3dPercent,
                (true, None, Standard) => K::BarClustered,
                (true, None, Stacked) => K::BarStacked,
                (true, None, Percent) => K::BarPercent,
                (true, Some(_), Standard) => K::Bar3dClustered,
                (true, Some(_), Stacked) => K::Bar3dStacked,
                (true, Some(_), Percent) => K::Bar3dPercent,
            },
            Kind::Line(lines) if lines.stock => match lines.up_down_bars {
                Some(_) => K::StockOpenHighLowClose,
                None => K::StockHighLowClose,
            },
            Kind::Line(lines) if lines.deep => K::Line3d,
            Kind::Line(lines) => match (lines.grouping, marked(group)) {
                (Standard, false) => K::Line,
                (Stacked, false) => K::LineStacked,
                (Percent, false) => K::LinePercent,
                (Standard, true) => K::LineMarkers,
                (Stacked, true) => K::LineMarkersStacked,
                (Percent, true) => K::LineMarkersPercent,
            },
            Kind::Area(areas) => match (areas.deep, areas.grouping) {
                (false, Standard) => K::Area,
                (false, Stacked) => K::AreaStacked,
                (false, Percent) => K::AreaPercent,
                (true, Standard) => K::Area3d,
                (true, Stacked) => K::Area3dStacked,
                (true, Percent) => K::Area3dPercent,
            },
            Kind::Pie(pie) if pie.hole > 0.0 => K::Doughnut,
            Kind::Pie(pie) if pie.deep => K::Pie3d,
            Kind::Pie(_) => K::Pie,
            Kind::PieOfPie(pie) if pie.bar => K::BarOfPie,
            Kind::PieOfPie(_) => K::PieOfPie,
            Kind::Scatter => {
                let smooth = group.series.iter().any(|series| series.smooth);
                match (lined(group), marked(group), smooth) {
                    (false, _, _) => K::Scatter,
                    (true, true, true) => K::ScatterSmoothMarkers,
                    (true, false, true) => K::ScatterSmooth,
                    (true, true, false) => K::ScatterLinesMarkers,
                    (true, false, false) => K::ScatterLines,
                }
            }
            Kind::Bubble(bubbles) if bubbles.deep => K::Bubble3d,
            Kind::Bubble(_) => K::Bubble,
            Kind::Radar { filled: true } => K::RadarFilled,
            Kind::Radar { filled: false } if marked(group) => K::RadarMarkers,
            Kind::Radar { .. } => K::Radar,
            Kind::Surface(surface) => match (surface.contour, surface.wireframe) {
                (false, false) => K::Surface,
                (false, true) => K::SurfaceWireframe,
                (true, false) => K::Contour,
                (true, true) => K::ContourWireframe,
            },
            Kind::Treemap { .. } => K::Treemap,
            Kind::Sunburst => K::Sunburst,
            Kind::Histogram(_) => K::Histogram,
            Kind::Pareto(_) => K::Pareto,
            Kind::Boxes(_) => K::BoxWhisker,
            Kind::Waterfall { .. } => K::Waterfall,
            Kind::Funnel { .. } => K::Funnel,
        })
    }

    /// The chart drawn as another kind.
    pub fn as_kind(&self, kind: ChartKind) -> Chart {
        if self.kind() == Some(kind) {
            return self.clone();
        }
        let bubbles = kind.family() == Family::Scatter
            && matches!(kind, ChartKind::Bubble | ChartKind::Bubble3d);
        let mut table = Table::default();
        // The series, each beside how it looked, in the order it was in.
        let mut were: Vec<(&Group, &Series)> = Vec::new();
        for (group, series) in self.series() {
            if were.is_empty() {
                table.categories = series.categories.clone();
            }
            were.push((group, series));
            table
                .series
                .push((series.name.clone(), series.values.clone()));
            if !series.sizes.is_empty() {
                table.series.push((Name::default(), series.sizes.clone()));
            } else if bubbles {
                // One size for all, as nothing says another.
                let same = Numbers::new(series.values.values.iter().map(|_| 1.0));
                table.series.push((Name::default(), same));
            }
        }
        let sized = were.iter().any(|(_, series)| !series.sizes.is_empty());
        if sized && !bubbles {
            // What only told how large bubbles were is no series elsewhere.
            table.series = were
                .iter()
                .map(|(_, series)| (series.name.clone(), series.values.clone()))
                .collect();
        }
        let mut chart = Chart::new(kind, &table, self.text.size.unwrap_or(TEXT_SIZE));
        self.dress(&mut chart, &were);
        self.lend_axes(&mut chart);
        chart.title.clone_from(&self.title);
        let names_slices = |chart: &Chart| {
            let mut groups = chart.groups.iter();
            groups.any(|group| varies(group) && group.labels.is_none())
        };
        match &self.legend {
            Some(legend) => {
                // Not where the new kind has none: it would say nothing.
                if let Some(own) = &mut chart.legend {
                    let hidden = std::mem::take(&mut own.hidden);
                    let side = own.side;
                    own.clone_from(legend);
                    own.hidden = hidden;
                    if kind == ChartKind::Waterfall {
                        own.side = side;
                    }
                }
            }
            // One series needs none, but slices do.
            None if names_slices(&chart) && !self.groups.iter().any(varies) => {}
            None => chart.legend = None,
        }
        chart.area.clone_from(&self.area);
        chart.plot_area.clone_from(&self.plot_area);
        chart.text.clone_from(&self.text);
        chart.colors.clone_from(&self.colors);
        chart.blanks = self.blanks;
        chart.hidden_cells = self.hidden_cells;
        chart.rounded_corners = self.rounded_corners;
        chart.date1904 = self.date1904;
        if !chart.axes.is_empty() && !self.axes.is_empty() {
            chart.data_table.clone_from(&self.data_table);
        }
        chart
    }

    /// Gives the new chart's series what those they were had: which they
    /// are, and their colours, labels, trends and errors.
    fn dress(&self, chart: &mut Chart, were: &[(&Group, &Series)]) {
        for group in &mut chart.groups {
            let (many, linear) = (varies(group), is_linear(&group.kind));
            let kind = group.kind.clone();
            for series in &mut group.series {
                let Some((from, was)) = were.get(series.id as usize) else {
                    continue;
                };
                series.id = was.id;
                series.explosion = 0.0;
                if !many && !varies(from) && keeps_colors(&kind) {
                    let color = shown_color(self, from, was);
                    recolor(series, color, linear);
                    if !linear && !is_linear(&from.kind) {
                        if let Some(fill) = &was.look.fill
                            && fill.color().is_none()
                        {
                            series.look.fill = Some(fill.clone());
                        }
                        series.inverted = was.inverted;
                    }
                }
                series.look.effects.clone_from(&was.look.effects);
                if varies(from) == many && is_linear(&from.kind) == linear {
                    for (at, point) in &was.points {
                        let look = point.look.clone();
                        series.points.entry(*at).or_default().look = look;
                    }
                }
                if let Some(labels) = was.labels.as_ref().or(from.labels.as_ref())
                    && kinds_labels(&from.kind) == kinds_labels(&kind)
                {
                    let mut labels = labels.clone();
                    // Each kind has sides of its own.
                    labels.look.side = None;
                    for label in labels.points.values_mut() {
                        label.place = None;
                        if let Some(look) = &mut label.look {
                            look.side = None;
                        }
                    }
                    series.labels = Some(labels);
                }
                if takes_trends(&kind) {
                    series.trendlines.clone_from(&was.trendlines);
                }
                if takes_errors(&kind) {
                    series.errors.clone_from(&was.errors);
                    let across = matches!(kind, Kind::Scatter | Kind::Bubble(_));
                    series.errors.retain(|errors| across || !errors.along_x);
                }
            }
        }
        if !chart.has_own_ids() {
            chart.repair_ids();
        }
    }

    /// Gives the new chart's axes what was set on those that were there:
    /// the first of names to the first of names, and of values to values.
    fn lend_axes(&self, chart: &mut Chart) {
        let percent = |chart: &Chart| {
            let mut groups = chart.groups.iter();
            groups.any(|group| crate::data::grouping(&group.kind) == Grouping::Percent)
        };
        let same_scale = percent(self) == percent(chart);
        let is_value = |axis: &Axis| axis.kind == AxisKind::Value;
        for values in [false, true] {
            let mut were = self.axes.iter().filter(|axis| is_value(axis) == values);
            for axis in chart.axes.iter_mut() {
                if is_value(axis) != values {
                    continue;
                }
                let Some(was) = were.next() else { break };
                if axis.kind == AxisKind::Series || was.kind == AxisKind::Series {
                    continue;
                }
                axis.title.clone_from(&was.title);
                axis.text.clone_from(&was.text);
                if !values {
                    axis.kind = was.kind;
                    axis.label_every = was.label_every;
                    axis.tick_every = was.tick_every;
                    axis.base_unit = was.base_unit;
                    axis.major_unit = was.major_unit;
                    axis.minor_unit = was.minor_unit;
                } else if same_scale {
                    axis.format.clone_from(&was.format);
                    axis.units.clone_from(&was.units);
                    (axis.min, axis.max) = (was.min, was.max);
                    (axis.major, axis.minor) = (was.major, was.minor);
                    axis.log = was.log;
                }
            }
        }
    }
}

/// Whether series of a kind have a colour each that can be told.
fn keeps_colors(kind: &Kind) -> bool {
    !matches!(
        kind,
        Kind::Waterfall { .. } | Kind::Surface(_) | Kind::Line(Lines { stock: true, .. })
    )
}

/// Pies and their like label slices, the others points along an axis.
fn kinds_labels(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Pie(_) | Kind::PieOfPie(_) | Kind::Treemap { .. } | Kind::Sunburst
    )
}

/// Whether Office draws trendlines for a kind: not over what is stacked or
/// has depth.
pub(crate) fn takes_trends(kind: &Kind) -> bool {
    match kind {
        Kind::Bar(bars) => bars.grouping == Grouping::Standard && bars.body.is_none(),
        Kind::Line(lines) => lines.grouping == Grouping::Standard && !lines.deep,
        Kind::Area(areas) => areas.grouping == Grouping::Standard && !areas.deep,
        Kind::Scatter | Kind::Bubble(_) => true,
        _ => false,
    }
}

/// Whether Office draws error bars for a kind.
pub(crate) fn takes_errors(kind: &Kind) -> bool {
    match kind {
        Kind::Bar(bars) => bars.body.is_none(),
        Kind::Line(lines) => !lines.deep,
        Kind::Area(areas) => !areas.deep,
        Kind::Scatter | Kind::Bubble(_) => true,
        _ => false,
    }
}

/// The one colour a series is seen in.
fn shown_color(chart: &Chart, group: &Group, series: &Series) -> Color {
    let own = || own_color(chart, group, series, None);
    let line = series.look.line.as_ref().and_then(|line| line.ink.color());
    let marker = series.marker.look.fill.as_ref().and_then(Fill::color);
    let fill = match series.look.fill.as_ref() {
        Some(Fill::Gradient(gradient)) => gradient.stops.first().map(|stop| stop.color),
        fill => fill.and_then(Fill::color),
    };
    match is_linear(&group.kind) {
        true => line.or(marker),
        false => fill,
    }
    .unwrap_or_else(own)
}

/// Puts a series in another colour, as its kind wears it.
fn recolor(series: &mut Series, color: Color, linear: bool) {
    if linear {
        if let Some(line) = &mut series.look.line
            && !line.ink.is_none()
        {
            line.ink = color.into();
        }
        if series
            .marker
            .symbol
            .is_some_and(|symbol| symbol != Symbol::None)
        {
            series.marker.look.fill = Some(color.into());
            if let Some(line) = &mut series.marker.look.line {
                line.ink = color.into();
            }
        }
    } else if let Some(fill) = &mut series.look.fill
        && let Some(was) = fill.color()
    {
        // As clear as the kind has it.
        *fill = color.with_alpha(was.alpha()).into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Phrases;

    fn sample(kind: ChartKind) -> Chart {
        Chart::new(kind, &Table::sample(kind, &Phrases::chinese()), 9.0)
    }

    #[test]
    fn every_kind_knows_what_it_is() {
        for kind in ChartKind::ALL {
            assert_eq!(sample(*kind).kind(), Some(*kind));
        }
    }

    #[test]
    fn every_kind_becomes_every_other_with_what_it_says() {
        for from in ChartKind::ALL {
            let mut old = sample(*from);
            old.title = Some(Title::typed("去年的销售"));
            for kind in ChartKind::ALL {
                let new = old.as_kind(*kind);
                assert!(new.has_own_ids(), "{from:?} {kind:?}");
                assert_eq!(new.kind(), Some(*kind), "{from:?}");
                assert_eq!(new.title, old.title);
                // Every series is still there, or is a bubble's size.
                let names = |chart: &Chart| -> Vec<String> {
                    chart
                        .series()
                        .map(|(_, one)| one.name.text.clone())
                        .collect()
                };
                assert_eq!(names(&new).len(), names(&old).len(), "{from:?} {kind:?}");
            }
        }
    }

    #[test]
    fn colours_labels_and_axes_go_along() {
        let mut old = sample(ChartKind::ColumnClustered);
        let red = Color::rgb(200, 30, 30);
        old.groups[0].series[1].look.fill = Some(red.into());
        old.groups[0].series[1].labels = Some(DataLabels {
            look: LabelLook {
                side: Some(LabelSide::OutsideEnd),
                format: Some("0.0".into()),
                ..LabelLook::default()
            },
            ..DataLabels::default()
        });
        old.groups[0].series[0]
            .trendlines
            .push(Trendline::default());
        old.axes[1].max = Some(9.0);
        old.axes[1].title = Some(Title::typed("万元"));

        let line = old.as_kind(ChartKind::LineMarkers);
        let series = &line.groups[0].series[1];
        assert_eq!(series.look.line.as_ref().unwrap().color(), Some(red));
        assert_eq!(series.marker.look.fill, Some(red.into()));
        let labels = &series.labels.as_ref().unwrap().look;
        assert_eq!((labels.side, labels.format.as_deref()), (None, Some("0.0")));
        assert_eq!(line.groups[0].series[0].trendlines.len(), 1);
        assert_eq!(line.axes[1].max, Some(9.0));
        assert_eq!(line.axes[1].title, old.axes[1].title);

        // Lying down, the values run along the bottom.
        let bars = old.as_kind(ChartKind::BarClustered);
        assert_eq!(
            (bars.axes[1].side, bars.axes[1].max),
            (Side::Bottom, Some(9.0))
        );
        // Shares of a whole have a scale of their own, and no trends.
        let shares = old.as_kind(ChartKind::ColumnPercent);
        assert_eq!(shares.axes[1].max, None);
        assert!(shares.groups[0].series[0].trendlines.is_empty());
        // Slices have a colour each, not the series'.
        let pie = old.as_kind(ChartKind::Pie);
        assert!(pie.groups[0].series[1].look.fill.is_none());
        // And back again nothing is lost that the kind between could hold.
        let again = line.as_kind(ChartKind::ColumnClustered);
        assert_eq!(again.groups[0].series[1].look.fill, Some(red.into()));
        assert_eq!(again.axes, old.axes);
    }

    #[test]
    fn a_pie_of_one_series_says_what_its_slices_are() {
        let mut old = sample(ChartKind::ColumnClustered);
        old.groups[0].series.truncate(1);
        old.legend = None;
        assert!(old.as_kind(ChartKind::Pie).legend.is_some());
        assert!(old.as_kind(ChartKind::Line).legend.is_none());
    }
}
