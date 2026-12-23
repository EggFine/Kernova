//! Which charts suit a table of data, the best first: 推荐的图表.
//!
//! The rules look only at what the data is like: how many categories and
//! series there are, whether the categories are dates or long names,
//! whether parts of a whole make sense, and whether the series are of one
//! scale. A chart that would say something wrong about the data, such as a
//! pie of negative numbers, is never among them.

use crate::ChartKind::{self, *};
use crate::axes::is_date_format;
use crate::kinds::Table;
use crate::model::{Categories, Numbers};

/// The most charts that are recommended at once.
pub const MOST: usize = 8;

/// So many slices can still be told apart in a pie.
const SLICES: usize = 7;
/// Beyond so many names, or names so wide, they are read better in a list
/// down the side.
const NAMES_ACROSS: usize = 8;
const NAME_WIDTH: f64 = 8.0;
/// Series so many times larger than others leave those flat.
const SCALES_APART: f64 = 10.0;
/// So many numbers in one column are looked at for how they spread.
const SAMPLE: usize = 20;
/// Columns side by side can be told apart for so many series.
const SIDE_BY_SIDE: usize = 5;

/// What a table is like.
struct Facts {
    /// How many points there are along the category axis.
    points: usize,
    series: usize,
    /// Whether the categories follow each other: dates, or numbers counting
    /// evenly.
    in_order: bool,
    named: bool,
    levels: usize,
    /// How wide the names are on average, a Chinese character being one.
    name_width: f64,
    /// Whether some series are of quite another scale than others.
    apart: bool,
    /// Whether every category has one share of a whole.
    whole: bool,
    /// Whether the first series says where the points of the others are.
    first_is_x: bool,
    running: bool,
}

fn numbers(of: &Numbers) -> impl Iterator<Item = f64> + '_ {
    of.values
        .iter()
        .flatten()
        .copied()
        .filter(|x| x.is_finite())
}

/// Whether numbers go up or down by the same step each time.
fn even(of: &Numbers) -> bool {
    let all: Vec<f64> = numbers(of).collect();
    if all.len() != of.values.len() || all.len() < 2 {
        return false;
    }
    let step = all[1] - all[0];
    let near = |two: &[f64]| ((two[1] - two[0]) - step).abs() <= step.abs() * 1e-6;
    step != 0.0 && all.windows(2).all(near)
}

/// A name's width, a Chinese character being one and a Latin letter half.
fn width(name: &str) -> f64 {
    let wide = |ch: char| if ch.is_ascii() { 0.5 } else { 1.0 };
    name.chars().map(wide).sum()
}

/// Whether the last value is what those before it come to.
pub(crate) fn adds_up(of: &Numbers) -> bool {
    let all: Vec<f64> = numbers(of).collect();
    let Some((last, before)) = all.split_last() else {
        return false;
    };
    let sum: f64 = before.iter().sum();
    let size = before.iter().fold(0.0f64, |most, x| most.max(x.abs()));
    before.len() > 2 && size > 0.0 && (sum - last).abs() <= size * 0.005
}

/// Whether values go up and down to what they come to at last.
fn is_running(of: &Numbers) -> bool {
    adds_up(of) && numbers(of).any(|x| x < 0.0) && numbers(of).any(|x| x > 0.0)
}

/// Whether two series are too far apart to be seen on one axis: by size, or
/// because only one is in percent.
fn are_apart(series: &[&Numbers]) -> bool {
    let sizes = series.iter().map(|of| {
        let largest = numbers(of).fold(0.0f64, |most, x| most.max(x.abs()));
        (largest > 0.0).then_some(largest)
    });
    let sizes: Vec<f64> = sizes.flatten().collect();
    let least = sizes.iter().copied().fold(f64::INFINITY, f64::min);
    let most = sizes.iter().copied().fold(0.0, f64::max);
    let percent = |of: &&&Numbers| of.format.contains('%');
    let share = series.iter().filter(percent).count();
    most > least * SCALES_APART || (share > 0 && share < series.len())
}

impl Facts {
    fn of(table: &Table) -> Self {
        let series: Vec<&Numbers> = table.series.iter().map(|(_, values)| values).collect();
        let longest = series.iter().map(|of| of.values.len()).max().unwrap_or(0);
        let (in_order, named, levels, name_width) = match &table.categories {
            Categories::Numbers(own) if !own.is_empty() => {
                (is_date_format(&own.format) || even(own), true, 1, 0.0)
            }
            Categories::Names { levels, .. } if !levels.is_empty() => {
                let names: Vec<f64> = levels[0].iter().flatten().map(|name| width(name)).collect();
                let mean = names.iter().sum::<f64>() / names.len().max(1) as f64;
                (false, true, levels.len(), mean)
            }
            _ => (false, false, 0, 0.0),
        };
        let all = || series.iter().flat_map(|of| numbers(of));
        let negative = all().any(|x| x < 0.0);
        Facts {
            points: longest.max(table.categories.len()),
            series: series.len(),
            in_order,
            named,
            levels,
            name_width,
            apart: series.len() > 1 && are_apart(&series),
            whole: !negative && all().sum::<f64>() > 0.0,
            first_is_x: !named
                && series.len() > 1
                && !even(series[0])
                && numbers(series[0]).count() == series[0].values.len(),
            running: series.len() == 1 && named && is_running(series[0]),
        }
    }

    /// Whether a chart would say something of this data that is right, and
    /// can be read.
    fn suits(&self, kind: ChartKind) -> bool {
        let shares = self.whole && self.points > 1;
        match kind {
            Pie | Doughnut => shares && self.series == 1 && self.points <= SLICES,
            Treemap | Sunburst => shares,
            ColumnStacked | ColumnPercent | BarStacked | AreaStacked | AreaPercent => {
                self.whole && self.series > 1
            }
            ColumnLineSecondary | ColumnLine => self.series > 1,
            _ => true,
        }
    }
}

/// The charts that suit the data, the best first.
pub fn recommend(table: &Table) -> Vec<ChartKind> {
    let facts = Facts::of(table);
    if facts.series == 0 || facts.points == 0 {
        return Vec::new();
    }
    let long = facts.name_width > NAME_WIDTH || (facts.named && facts.points > NAMES_ACROSS);
    let mut kinds: Vec<ChartKind> = Vec::new();
    if facts.running {
        kinds.extend([Waterfall]);
    }
    if facts.levels > 1 {
        kinds.extend([Treemap, Sunburst]);
    }
    if facts.first_is_x {
        kinds.extend([Scatter]);
        if facts.series == 3 {
            kinds.extend([Bubble]);
        }
        kinds.extend([ScatterSmoothMarkers, ScatterLinesMarkers]);
    } else if !facts.named && facts.series == 1 && facts.points >= SAMPLE {
        kinds.extend([Histogram, BoxWhisker, Line, ColumnClustered]);
    }
    if facts.apart && !facts.first_is_x {
        kinds.extend([ColumnLineSecondary]);
    }
    if facts.in_order {
        // A line for what goes on, columns for a few steps of it.
        match facts.points > SLICES || facts.series > SIDE_BY_SIDE {
            true => kinds.extend([Line, Area, ColumnClustered]),
            false => kinds.extend([Line, ColumnClustered, LineMarkers]),
        }
        kinds.extend([AreaStacked, ColumnStacked, AreaPercent]);
    } else if !facts.first_is_x {
        match long {
            true => kinds.extend([BarClustered, ColumnClustered]),
            false => kinds.extend([ColumnClustered, BarClustered]),
        }
        match facts.series {
            1 => kinds.extend([Pie, Doughnut, Line, Treemap]),
            _ if long => kinds.extend([BarStacked, ColumnStacked, Line, ColumnPercent]),
            _ => kinds.extend([ColumnStacked, Line, ColumnPercent, BarStacked]),
        }
        if facts.series >= 3 && facts.points >= 3 && facts.points <= NAMES_ACROSS {
            kinds.extend([RadarMarkers]);
        }
    }
    let mut suited: Vec<ChartKind> = Vec::new();
    for kind in kinds {
        if facts.suits(kind) && !suited.contains(&kind) {
            suited.push(kind);
        }
    }
    suited.truncate(MOST);
    suited
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Name;

    fn table(categories: Categories, series: &[&[f64]]) -> Table {
        Table {
            categories,
            series: series
                .iter()
                .map(|values| (Name::default(), Numbers::new(values.iter().copied())))
                .collect(),
        }
    }

    fn named(names: &[&str], series: &[&[f64]]) -> Table {
        table(Categories::names(names.iter().copied()), series)
    }

    fn dated(count: usize, series: &[&[f64]]) -> Table {
        let mut days = Numbers::new((0..count).map(|day| 46_000.0 + day as f64 * 30.4));
        days.format = "yyyy-mm-dd".into();
        table(Categories::Numbers(days), series)
    }

    fn first(table: &Table) -> ChartKind {
        recommend(table)[0]
    }

    #[test]
    fn the_first_is_the_one_people_would_pick() {
        let quarters = ["一季度", "二季度", "三季度", "四季度"];
        let year: Vec<f64> = (0..12).map(|i| 100.0 + f64::from(i) * 7.0).collect();
        let spread: Vec<f64> = (0..40).map(|i| f64::from(i * i % 37)).collect();
        // One and several series of a few names.
        assert_eq!(
            first(&named(&quarters, &[&[3.0, 4.0, 5.0, 6.0]])),
            ColumnClustered
        );
        let two: [&[f64]; 2] = [&[3.0, 4.0, 5.0, 6.0], &[2.0, 6.0, 5.0, 4.0]];
        assert_eq!(first(&named(&quarters, &two)), ColumnClustered);
        // Names that are long, or many.
        let long = [
            "北京市海淀区中关村店",
            "上海市浦东新区陆家嘴店",
            "深圳市南山区科技园店",
        ];
        assert_eq!(first(&named(&long, &[&[3.0, 4.0, 5.0]])), BarClustered);
        let many: Vec<String> = (0..12).map(|i| format!("店{i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(first(&named(&many, &[&year])), BarClustered);
        // Dates.
        assert_eq!(first(&dated(12, &[&year])), Line);
        assert_eq!(first(&dated(12, &[&year, &year])), Line);
        // Sales and a margin.
        let mixed: [&[f64]; 2] = [&[1280.0, 1460.0, 1390.0, 1880.0], &[0.31, 0.33, 0.36, 0.38]];
        assert_eq!(first(&named(&quarters, &mixed)), ColumnLineSecondary);
        // One measured thing against another.
        let heights: [&[f64]; 2] = [&[158.0, 171.0, 165.0, 180.0], &[50.0, 66.0, 58.0, 79.0]];
        assert_eq!(first(&table(Categories::default(), &heights)), Scatter);
        // Many numbers of one thing.
        assert_eq!(first(&table(Categories::default(), &[&spread])), Histogram);
        // What comes in, what goes out, and what is left.
        let left = ["期初", "收入", "支出", "税", "期末"];
        let flow: [&[f64]; 1] = [&[100.0, 80.0, -50.0, -12.0, 118.0]];
        assert_eq!(first(&named(&left, &flow)), Waterfall);
        // Names within names.
        let nested = Categories::Names {
            source: String::new(),
            levels: vec![
                ["上海", "杭州", "广州"]
                    .map(|name| Some(name.to_owned()))
                    .into(),
                vec![Some("华东".into()), None, Some("华南".into())],
            ],
        };
        assert_eq!(first(&table(nested, &[&[3.0, 4.0, 5.0]])), Treemap);
    }

    #[test]
    fn nothing_wrong_is_recommended() {
        let names = ["甲", "乙", "丙"];
        let shares = [Pie, Doughnut, Treemap, Sunburst, ColumnPercent, AreaPercent];
        let none_of = |table: &Table, not: &[ChartKind]| {
            let kinds = recommend(table);
            assert!(!kinds.is_empty() && kinds.len() <= MOST, "{kinds:?}");
            assert!(kinds.iter().all(|kind| !not.contains(kind)), "{kinds:?}");
        };
        none_of(&named(&names, &[&[3.0, -4.0, 5.0]]), &shares);
        none_of(&named(&names, &[&[0.0, 0.0, 0.0]]), &shares);
        // Too many slices.
        let many: Vec<String> = (0..20).map(|i| format!("第{i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        none_of(&named(&many, &[&[1.0; 20]]), &[Pie, Doughnut]);
        assert!(recommend(&named(&names, &[&[3.0, 4.0, 5.0]])).contains(&Pie));
        // Nothing to draw.
        assert_eq!(recommend(&Table::default()), []);
        assert_eq!(recommend(&named(&names, &[])), []);
    }
}
