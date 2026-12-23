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
    /// Whether the names follow each other: months, days of the week, 第 1
    /// 周 and so on.
    sequence: bool,
    levels: usize,
    /// How wide the names are on average, a Chinese character being one.
    name_width: f64,
    /// Whether some series are of quite another scale than others.
    apart: bool,
    /// Whether every category has one share of a whole.
    whole: bool,
    /// Whether the first series says where the points of the others are.
    first_is_x: bool,
    /// Whether those go one way, so that a line through the points does too.
    x_in_order: bool,
    running: bool,
    /// Whether an only series is the shares of one whole.
    shares: bool,
    /// Whether an only series gets smaller from each step to the next.
    falling: bool,
    /// The stock chart the names of the series ask for.
    stock: Option<ChartKind>,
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

/// Whether an only series is all of something: percentages that make 100%.
fn is_shares(of: &Numbers) -> bool {
    let sum: f64 = numbers(of).sum();
    of.format.contains('%') && (sum - 1.0).abs() < 0.005
}

/// A number written in Arabic or Chinese digits up to 十二, with what is
/// before and after it.
fn counted(name: &str) -> Option<(&str, u32, &str)> {
    let digit = |ch: char| ch.is_ascii_digit();
    if let Some(start) = name.find(digit) {
        let digits = name[start..].chars().take_while(|ch| digit(*ch)).count();
        let (number, after) = name[start..].split_at(digits);
        return Some((&name[..start], number.parse().ok()?, after));
    }
    const DIGITS: [&str; 12] = [
        "一", "二", "三", "四", "五", "六", "七", "八", "九", "十", "十一", "十二",
    ];
    let among = |ch: char| "一二三四五六七八九十日天末".contains(ch);
    let start = name.find(among)?;
    let run = name[start..].chars().take_while(|ch| among(*ch));
    let long: usize = run.map(char::len_utf8).sum();
    let (number, after) = name[start..].split_at(long);
    let number = match number {
        // 星期日 and 周日 come after 六.
        "日" | "天" => 7,
        _ => DIGITS.iter().position(|digit| *digit == number)? as u32 + 1,
    };
    Some((&name[..start], number, after))
}

/// Whether names follow each other: 一月, 二月 …, 周一 …, 第 1 季度 …, Jan,
/// Feb …, also from December on to January.
fn follow(names: &[&str]) -> bool {
    const WORDS: [&[&str]; 2] = [
        &[
            "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
        ],
        &["mon", "tue", "wed", "thu", "fri", "sat", "sun"],
    ];
    if names.len() < 3 {
        return false;
    }
    for words in WORDS {
        let at = |name: &&str| {
            let start = name.get(..3)?.to_ascii_lowercase();
            words.iter().position(|word| *word == start)
        };
        let places: Option<Vec<usize>> = names.iter().map(at).collect();
        if let Some(places) = places {
            return places
                .windows(2)
                .all(|two| (two[0] + 1) % words.len() == two[1]);
        }
    }
    let Some(all) = names
        .iter()
        .map(|name| counted(name))
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    let (before, _, after) = all[0];
    let alike = all
        .iter()
        .all(|(own, _, end)| *own == before && *end == after);
    // Where they begin again: after December, Sunday or the fourth quarter.
    let round = match (before, after) {
        (_, "月" | "月份") => 12,
        ("周" | "星期" | "礼拜", _) => 7,
        (_, "季度" | "季") | ("Q", "") => 4,
        _ => u32::MAX,
    };
    // Things that are only numbered, such as 产品 1, are no sequence.
    let of_time = [
        "月", "月份", "季度", "季", "周", "天", "日", "号", "年", "年度", "点", "时", "小时", "期",
    ]
    .contains(&after)
        || ["周", "星期", "礼拜", "Q", "W"].contains(&before);
    alike
        && of_time
        && all
            .windows(2)
            .all(|two| two[1].1 == two[0].1 + 1 || (two[0].1 == round && two[1].1 == 1))
}

/// The stock chart that shows the series as they are named, one after the
/// other: 开盘, 盘高, 盘低, 收盘, and the volume before them.
fn stock(table: &Table) -> Option<ChartKind> {
    let role = |name: &str| {
        let name = name.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
        if has(&["成交量", "volume"]) {
            Some('v')
        } else if has(&["开盘", "open"]) {
            Some('o')
        } else if has(&["最高", "盘高", "high"]) {
            Some('h')
        } else if has(&["最低", "盘低", "low"]) {
            Some('l')
        } else if has(&["收盘", "close"]) {
            Some('c')
        } else {
            None
        }
    };
    let roles: Option<String> = table
        .series
        .iter()
        .map(|(name, _)| role(&name.text))
        .collect();
    match roles?.as_str() {
        "hlc" => Some(StockHighLowClose),
        "ohlc" => Some(StockOpenHighLowClose),
        "vhlc" => Some(StockVolumeHighLowClose),
        "vohlc" => Some(StockVolumeOpenHighLowClose),
        _ => None,
    }
}

impl Facts {
    fn of(table: &Table) -> Self {
        let series: Vec<&Numbers> = table.series.iter().map(|(_, values)| values).collect();
        let longest = series.iter().map(|of| of.values.len()).max().unwrap_or(0);
        let (mut in_order, mut named, mut levels, mut name_width) = (false, false, 0, 0.0);
        let mut sequence = false;
        match &table.categories {
            Categories::Numbers(own) if !own.is_empty() => {
                in_order = is_date_format(&own.format) || even(own);
                (named, levels) = (true, 1);
            }
            Categories::Names { levels: all, .. } if !all.is_empty() => {
                let names: Vec<&str> = all[0].iter().flatten().map(String::as_str).collect();
                let widths: f64 = names.iter().map(|name| width(name)).sum();
                name_width = widths / names.len().max(1) as f64;
                (named, levels) = (true, all.len());
                sequence = all.len() == 1 && names.len() == all[0].len() && follow(&names);
                // Of a few of them each is looked at, of many how they go on.
                in_order = sequence && names.len() > SLICES;
            }
            _ => {}
        }
        let all = || series.iter().flat_map(|of| numbers(of));
        let negative = all().any(|x| x < 0.0);
        Facts {
            points: longest.max(table.categories.len()),
            series: series.len(),
            in_order,
            named,
            sequence,
            levels,
            name_width,
            apart: series.len() > 1 && are_apart(&series),
            whole: !negative && all().sum::<f64>() > 0.0,
            first_is_x: !named
                && series.len() > 1
                && !even(series[0])
                && numbers(series[0]).count() == series[0].values.len(),
            x_in_order: series.first().is_some_and(|first| {
                let x: Vec<f64> = numbers(first).collect();
                x.windows(2).all(|two| two[0] < two[1]) || x.windows(2).all(|two| two[0] > two[1])
            }),
            running: series.len() == 1 && named && is_running(series[0]),
            shares: series.len() == 1 && named && !negative && is_shares(series[0]),
            falling: series.len() == 1
                && named
                && longest > 2
                && numbers(series[0]).count() == longest
                && series[0].values.windows(2).all(|two| two[1] < two[0]),
            stock: stock(table),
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
    let long = !facts.sequence
        && (facts.name_width > NAME_WIDTH || (facts.named && facts.points > NAMES_ACROSS));
    let mut kinds: Vec<ChartKind> = Vec::new();
    kinds.extend(facts.stock);
    if facts.running {
        kinds.extend([Waterfall]);
    }
    if facts.shares {
        kinds.extend([Pie, Doughnut]);
    }
    if facts.levels > 1 {
        kinds.extend([Treemap, Sunburst]);
    }
    if facts.first_is_x {
        kinds.extend([Scatter]);
        if facts.series == 3 {
            kinds.extend([Bubble]);
        }
        if facts.x_in_order {
            kinds.extend([ScatterSmoothMarkers, ScatterLinesMarkers]);
        }
        kinds.extend([ColumnClustered, BarClustered]);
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
        if facts.falling && !facts.sequence && facts.points <= NAMES_ACROSS {
            kinds.extend([Funnel]);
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
        let heights = table(Categories::default(), &heights);
        assert_eq!(first(&heights), Scatter);
        // A line through them would go to and fro.
        assert!(!recommend(&heights).contains(&ScatterSmoothMarkers));
        let cooling: [&[f64]; 2] = [&[0.0, 1.0, 3.0, 8.0], &[90.0, 81.0, 66.0, 40.0]];
        let cooling = recommend(&table(Categories::default(), &cooling));
        assert_eq!(cooling[..2], [Scatter, ScatterSmoothMarkers]);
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
