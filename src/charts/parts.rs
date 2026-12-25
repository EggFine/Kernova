//! What the parts of a chart are called, as Chinese Excel calls them.

use kernova_chart::model::{Axis, AxisKind, Categories, Series, Side};
use kernova_chart::{Chart, Numerals, Part, SeriesAt};

/// An axis: 水平(类别)轴, or on the other side 次坐标轴 垂直(值)轴.
fn axis_name(chart: &Chart, at: usize) -> String {
    let Some(axis) = chart.axes.get(at) else {
        return "坐标轴".into();
    };
    let across = matches!(axis.side, Side::Bottom | Side::Top);
    let way = match across {
        true => "水平",
        false => "垂直",
    };
    let of = |axis: &Axis| match axis.kind {
        AxisKind::Value => "值",
        AxisKind::Category { .. } | AxisKind::Date => "类别",
        AxisKind::Series => "系列",
    };
    if axis.kind == AxisKind::Series {
        return "竖(系列)坐标轴".into();
    }
    let mut groups = chart.groups.iter();
    let own = groups.find(|group| group.axes.contains(&axis.id));
    let second = match own.is_some_and(|group| chart.is_second(group)) {
        true => "次坐标轴 ",
        false => "",
    };
    format!("{second}{way}({})轴", of(axis))
}

/// A series: 系列“手机”, or 系列 2 when it has no name.
fn series_name(chart: &Chart, at: SeriesAt) -> String {
    let group = chart.groups.get(at.group);
    match group.and_then(|group| group.series.get(at.series)) {
        Some(series) if !series.name.text.is_empty() => format!("系列“{}”", series.name.text),
        Some(series) => format!("系列 {}", series.id + 1),
        // The line over sorted columns, which adds them up.
        None => "累计百分比".into(),
    }
}

/// What a point stands over: its category, or its x.
fn category(series: &Series, point: usize, numerals: &dyn Numerals) -> Option<String> {
    match &series.categories {
        Categories::Names { levels, .. } => {
            let names = levels.iter().rev().filter_map(|level| {
                // A wider group's name stands before its first.
                let known = level.iter().take(point + 1).rev();
                known.flatten().next().cloned()
            });
            let names: Vec<String> = names.collect();
            (!names.is_empty()).then(|| names.join(" "))
        }
        Categories::Numbers(numbers) => {
            let value = numbers.get(point)?;
            Some(numerals.format(value, &numbers.format))
        }
    }
}

fn point_name(chart: &Chart, at: SeriesAt, point: usize, numerals: &dyn Numerals) -> String {
    let group = chart.groups.get(at.group);
    let series = group.and_then(|group| group.series.get(at.series));
    match series.and_then(|series| category(series, point, numerals)) {
        Some(name) => format!("点“{name}”"),
        None => format!("点 {}", point + 1),
    }
}

/// What a part is called.
pub(crate) fn part_name(chart: &Chart, part: Part, numerals: &dyn Numerals) -> String {
    let series = |at| series_name(chart, at);
    let point = |at, i| point_name(chart, at, i, numerals);
    match part {
        Part::Area => "图表区".into(),
        Part::PlotArea => "绘图区".into(),
        Part::Title => "图表标题".into(),
        Part::Legend => "图例".into(),
        Part::LegendEntry(at) => format!("图例项 {}", at + 1),
        Part::Axis(at) => axis_name(chart, at),
        Part::AxisTitle(at) => format!("{} 标题", axis_name(chart, at)),
        Part::DisplayUnits(at) => format!("{} 显示单位标签", axis_name(chart, at)),
        Part::MajorGridlines(at) => format!("{} 主要网格线", axis_name(chart, at)),
        Part::MinorGridlines(at) => format!("{} 次要网格线", axis_name(chart, at)),
        Part::Series(at) => series(at),
        Part::Point(at, i) => format!("{} {}", series(at), point(at, i)),
        Part::Labels(at) => format!("{} 数据标签", series(at)),
        Part::Label(at, i) => format!("{} {} 数据标签", series(at), point(at, i)),
        Part::LeaderLines(at) => format!("{} 引导线", series(at)),
        Part::Trendline(at, i) => format!("{} 趋势线 {}", series(at), i + 1),
        Part::TrendlineLabel(at, i) => format!("{} 趋势线 {} 公式", series(at), i + 1),
        Part::ErrorBars(at, _) => format!("{} 误差线", series(at)),
        Part::DropLines(_) => "垂直线".into(),
        Part::HighLowLines(_) => "高低点连线".into(),
        Part::UpBars(_) => "涨柱线".into(),
        Part::DownBars(_) => "跌柱线".into(),
        Part::SeriesLines(_) => "系列线".into(),
        Part::DataTable => "数据表".into(),
        Part::Walls => "背景墙".into(),
    }
}

/// What the pointer resting on a part is told: what the part is, and for a
/// point what it says.
pub(crate) fn part_tip(chart: &Chart, part: Part, numerals: &dyn Numerals) -> Vec<String> {
    let mut lines = vec![part_name(chart, part, numerals)];
    if let Part::Point(at, point) | Part::Label(at, point) = part {
        let group = chart.groups.get(at.group);
        let series = group.and_then(|group| group.series.get(at.series));
        if let Some(series) = series {
            let value = series.values.get(point);
            lines.extend(value.map(|value| {
                let value = numerals.format(value, &series.values.format);
                format!("数值：{value}")
            }));
            let size = series.sizes.get(point);
            lines.extend(size.map(|size| {
                let size = numerals.format(size, &series.sizes.format);
                format!("大小：{size}")
            }));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::{part_name, part_tip};
    use kernova_chart::{Chart, ChartKind, Part, Phrases, PlainNumerals, SeriesAt, Table};

    fn new(kind: ChartKind) -> Chart {
        Chart::new(kind, &Table::sample(kind, &Phrases::chinese()), 9.0)
    }

    #[test]
    fn parts_are_called_what_excel_calls_them() {
        let chart = new(ChartKind::ColumnLineSecondary);
        let name = |part| part_name(&chart, part, &PlainNumerals);
        assert_eq!(name(Part::Axis(0)), "水平(类别)轴");
        assert_eq!(name(Part::MajorGridlines(1)), "垂直(值)轴 主要网格线");
        let seconds: Vec<String> = (2..4).map(|at| name(Part::Axis(at))).collect();
        assert!(
            seconds.contains(&"次坐标轴 垂直(值)轴".to_owned()),
            "{seconds:?}"
        );
        let first = SeriesAt {
            group: 0,
            series: 0,
        };
        assert_eq!(name(Part::Labels(first)), "系列“系列 1” 数据标签");
        let bars = new(ChartKind::BarClustered);
        let name = |part| part_name(&bars, part, &PlainNumerals);
        assert_eq!(name(Part::Axis(0)), "垂直(类别)轴");
        assert_eq!(name(Part::Axis(1)), "水平(值)轴");
    }

    #[test]
    fn a_point_says_its_category_and_its_value() {
        let chart = new(ChartKind::ColumnClustered);
        let second = SeriesAt {
            group: 0,
            series: 1,
        };
        let tip = part_tip(&chart, Part::Point(second, 2), &PlainNumerals);
        assert_eq!(tip, ["系列“系列 2” 点“类别 3”", "数值：1.8"]);
    }
}
