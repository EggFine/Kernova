//! Filling a series as Excel does: its fill handle (自动填充), which
//! carries on what the cells it starts from show, and its 序列 dialog
//! (等差、等比、日期).

use crate::format::{DateKind, date_to_serial, days_in_month, round15, serial_to_date, weekday};
use crate::{CellContent, Value};

/// Which way a fill goes from the cells it starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillDirection {
    Down,
    Up,
    Right,
    Left,
}

/// The step of a date series.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateUnit {
    Day,
    /// Days from Monday to Friday.
    Weekday,
    Month,
    Year,
}

/// The kind of series of Excel's 序列 dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SeriesType {
    /// 等差序列: the step is added.
    Linear,
    /// 等比序列: multiplied by the step.
    Growth,
    /// 日期: the step counts days, weekdays, months or years.
    Date(DateUnit),
    /// 自动填充: as the fill handle carries on the cells a line starts
    /// with.
    AutoFill,
}

/// A series to fill, as Excel's 序列 dialog sets it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Series {
    /// Each row is filled from its first cell to the right (序列产生在
    /// 行); otherwise each column downward (列).
    pub rows: bool,
    pub kind: SeriesType,
    pub step: f64,
    /// Where the series stops (终止值): no cell goes past it.
    pub stop: Option<f64>,
}

/// What a paste puts down, as Excel's 选择性粘贴 offers it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PasteWhat {
    /// Content, styles and merges (全部).
    #[default]
    All,
    /// Content only, the cells keeping their own look (公式).
    Formulas,
    /// What the cells show, formulas turned into their values (数值).
    Values,
    /// Styles and merges only (格式).
    Formats,
    /// Only the columns' widths (列宽).
    ColumnWidths,
}

/// A paste's choices: what goes down, whether rows and columns swap
/// (转置), and whether empty cells copied leave what is there (跳过空单元).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PasteOptions {
    pub what: PasteWhat,
    pub transpose: bool,
    pub skip_blanks: bool,
}

/// Excel's built-in lists (自定义序列): the fill handle carries on a cell
/// that holds one of their members.
const LISTS: &[&[&str]] = &[
    &["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    &[
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ],
    &[
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ],
    &[
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ],
    &["日", "一", "二", "三", "四", "五", "六"],
    &[
        "星期日",
        "星期一",
        "星期二",
        "星期三",
        "星期四",
        "星期五",
        "星期六",
    ],
    &[
        "一月",
        "二月",
        "三月",
        "四月",
        "五月",
        "六月",
        "七月",
        "八月",
        "九月",
        "十月",
        "十一月",
        "十二月",
    ],
    &["第一季", "第二季", "第三季", "第四季"],
    &[
        "正月", "二月", "三月", "四月", "五月", "六月", "七月", "八月", "九月", "十月", "冬月",
        "腊月",
    ],
    &[
        "子", "丑", "寅", "卯", "辰", "巳", "午", "未", "申", "酉", "戌", "亥",
    ],
    &["甲", "乙", "丙", "丁", "戊", "己", "庚", "辛", "壬", "癸"],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Case {
    AsListed,
    Upper,
    Lower,
}

/// What one of the cells a fill starts from holds, as the fill handle
/// sees it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    Number(f64),
    Date(f64),
    Time(f64),
    /// Text with a number in it, "第1周": the last run of digits counts.
    Text {
        before: String,
        number: u64,
        digits: usize,
        after: String,
    },
    Member {
        list: usize,
        index: usize,
        case: Case,
    },
    /// Copied as it is: other text, a formula, an empty cell.
    Fixed,
}

impl Item {
    /// What a cell holds, `date` saying whether its format shows a date or
    /// a time.
    pub(crate) fn of(content: Option<&CellContent>, date: Option<DateKind>) -> Item {
        match content {
            Some(CellContent::Value(Value::Number(x))) => match date {
                Some(DateKind::Date) => Item::Date(*x),
                Some(DateKind::Time) => Item::Time(*x),
                None => Item::Number(*x),
            },
            Some(CellContent::Value(Value::Text(text))) => Item::text(text),
            _ => Item::Fixed,
        }
    }

    fn text(text: &str) -> Item {
        for (list, members) in LISTS.iter().enumerate() {
            if let Some(index) = members.iter().position(|m| m.eq_ignore_ascii_case(text)) {
                let listed = members[index];
                let case = if text == listed || !text.is_ascii() {
                    Case::AsListed
                } else if text == listed.to_ascii_uppercase() {
                    Case::Upper
                } else if text == listed.to_ascii_lowercase() {
                    Case::Lower
                } else {
                    Case::AsListed
                };
                return Item::Member { list, index, case };
            }
        }
        let Some(end) = text.rfind(|c: char| c.is_ascii_digit()) else {
            return Item::Fixed;
        };
        let end = end + 1;
        let start = text[..end]
            .rfind(|c: char| !c.is_ascii_digit())
            .map_or(0, |i| {
                i + text[i..].chars().next().map_or(1, char::len_utf8)
            });
        let digits = &text[start..end];
        let Ok(number) = digits.parse::<u64>() else {
            return Item::Fixed;
        };
        Item::Text {
            before: text[..start].to_owned(),
            number,
            digits: digits.len(),
            after: text[end..].to_owned(),
        }
    }
}

/// How the fill handle carries on a line of cells.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Plan {
    /// The cells are repeated, formulas moving with each copy.
    Copy,
    /// A best-fit straight line through the numbers, `a + b·x` with the
    /// cells the fill starts from at `x` = 0, 1, …; `whole` rounds to
    /// whole numbers.
    Line {
        a: f64,
        b: f64,
        n: usize,
        whole: bool,
    },
    /// Dates a whole number of months apart.
    Months { last: f64, step: i64 },
    /// Text whose number follows a line.
    Text {
        before: String,
        after: String,
        digits: usize,
        a: f64,
        b: f64,
        n: usize,
    },
    Members {
        list: usize,
        last: usize,
        step: usize,
        case: Case,
    },
}

/// The best-fit line through `ys` at x = 0, 1, …: `(a, b)`.
fn fit(ys: &[f64]) -> (f64, f64) {
    let n = ys.len() as f64;
    let mx = (n - 1.0) / 2.0;
    let my = ys.iter().sum::<f64>() / n;
    let (mut num, mut den) = (0.0, 0.0);
    for (x, y) in ys.iter().enumerate() {
        let dx = x as f64 - mx;
        num += dx * (y - my);
        den += dx * dx;
    }
    let b = if den == 0.0 { 0.0 } else { num / den };
    (my - b * mx, b)
}

/// Months from one date to another, if both fall on the same day of the
/// month.
fn months_between(a: f64, b: f64) -> Option<i64> {
    let (ya, ma, da) = serial_to_date(a)?;
    let (yb, mb, db) = serial_to_date(b)?;
    (da == db && a.fract() == b.fract())
        .then(|| (yb - ya) * 12 + i64::from(mb) - i64::from(ma))
        .filter(|months| *months != 0)
}

/// A date moved by whole months, its day kept where the month has it and
/// otherwise the month's last day, as EDATE does.
pub(crate) fn add_months(serial: f64, months: i64) -> Option<f64> {
    // No two dates are further apart.
    if months.unsigned_abs() > 12 * 10_000 {
        return None;
    }
    let (y, m, d) = serial_to_date(serial)?;
    let total = y * 12 + i64::from(m) - 1 + months;
    let (year, month) = (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32);
    let day = d.min(days_in_month(year, month));
    Some(date_to_serial(year, i64::from(month), i64::from(day))? + serial.fract())
}

/// A date moved by whole weekdays, Saturdays and Sundays skipped.
pub(crate) fn add_weekdays(serial: f64, days: i64) -> Option<f64> {
    let mut at = serial;
    let step = days.signum() as f64;
    // From a weekend it goes as from the last weekday passed.
    if days != 0 {
        while matches!(weekday(at)?, 0 | 6) {
            at -= step;
        }
    }
    // Five of them make a week, wherever they start.
    at += (days / 5) as f64 * 7.0;
    weekday(at)?;
    let mut left = days.abs() % 5;
    while left > 0 {
        at += step;
        if !matches!(weekday(at)?, 0 | 6) {
            left -= 1;
        }
    }
    Some(at)
}

impl Plan {
    /// How the fill handle carries on `items`, in the order the fill goes;
    /// `back` when it goes up or left, where one cell counts down.
    pub(crate) fn of(items: &[Item], back: bool) -> Plan {
        let one = if back { -1.0 } else { 1.0 };
        let Some(first) = items.first() else {
            return Plan::Copy;
        };
        let numbers = |pick: fn(&Item) -> Option<f64>| -> Option<Vec<f64>> {
            items.iter().map(pick).collect()
        };
        match first {
            Item::Number(_) => match numbers(|i| match i {
                Item::Number(x) => Some(*x),
                _ => None,
            }) {
                // One number is copied, as Excel's fill handle does.
                Some(ys) if ys.len() > 1 => {
                    let (a, b) = fit(&ys);
                    Plan::Line {
                        a,
                        b,
                        n: ys.len(),
                        whole: false,
                    }
                }
                _ => Plan::Copy,
            },
            Item::Date(_) => {
                let Some(ys) = numbers(|i| match i {
                    Item::Date(x) => Some(*x),
                    _ => None,
                }) else {
                    return Plan::Copy;
                };
                if ys.len() == 1 {
                    return Plan::Line {
                        a: ys[0],
                        b: one,
                        n: 1,
                        whole: false,
                    };
                }
                let steps: Option<Vec<i64>> =
                    ys.windows(2).map(|w| months_between(w[0], w[1])).collect();
                if let Some(steps) = steps
                    && steps.iter().all(|s| *s == steps[0])
                {
                    return Plan::Months {
                        last: ys[ys.len() - 1],
                        step: steps[0],
                    };
                }
                let (a, b) = fit(&ys);
                Plan::Line {
                    a,
                    b,
                    n: ys.len(),
                    whole: ys.iter().all(|y| y.fract() == 0.0),
                }
            }
            Item::Time(_) => match numbers(|i| match i {
                Item::Time(x) => Some(*x),
                _ => None,
            }) {
                Some(ys) if ys.len() > 1 => {
                    let (a, b) = fit(&ys);
                    Plan::Line {
                        a,
                        b,
                        n: ys.len(),
                        whole: false,
                    }
                }
                Some(ys) => Plan::Line {
                    a: ys[0],
                    b: one / 24.0,
                    n: 1,
                    whole: false,
                },
                None => Plan::Copy,
            },
            Item::Text {
                before,
                after,
                digits,
                ..
            } => {
                let ys: Option<Vec<f64>> = items
                    .iter()
                    .map(|i| match i {
                        Item::Text {
                            before: b,
                            after: a,
                            number,
                            ..
                        } if b == before && a == after => Some(*number as f64),
                        _ => None,
                    })
                    .collect();
                let Some(ys) = ys else {
                    return Plan::Copy;
                };
                let (a, b) = if ys.len() == 1 {
                    (ys[0], one)
                } else {
                    fit(&ys)
                };
                Plan::Text {
                    before: before.clone(),
                    after: after.clone(),
                    digits: *digits,
                    a,
                    b,
                    n: ys.len(),
                }
            }
            Item::Member { list, case, .. } => {
                let indices: Option<Vec<usize>> = items
                    .iter()
                    .map(|i| match i {
                        Item::Member { list: l, index, .. } if l == list => Some(*index),
                        _ => None,
                    })
                    .collect();
                let Some(indices) = indices else {
                    return Plan::Copy;
                };
                let len = LISTS[*list].len();
                let step = if indices.len() == 1 {
                    if back { len - 1 } else { 1 }
                } else {
                    let steps: Vec<usize> = indices
                        .windows(2)
                        .map(|w| (w[1] + len - w[0]) % len)
                        .collect();
                    if steps.iter().any(|s| *s != steps[0]) {
                        return Plan::Copy;
                    }
                    steps[0]
                };
                Plan::Members {
                    list: *list,
                    last: indices[indices.len() - 1],
                    step,
                    case: *case,
                }
            }
            Item::Fixed => Plan::Copy,
        }
    }

    /// The value of the `k`th cell past the cells the fill starts from;
    /// `None` to copy the cell `k % n` of them.
    pub(crate) fn value(&self, k: usize) -> Option<Value> {
        match self {
            Plan::Copy => None,
            Plan::Line { a, b, n, whole } => {
                let y = round15(a + b * (n + k) as f64);
                Some(Value::Number(if *whole { y.round() } else { y }))
            }
            Plan::Months { last, step } => {
                let months = step.checked_mul(k as i64 + 1)?;
                add_months(*last, months).map(Value::Number)
            }
            Plan::Text {
                before,
                after,
                digits,
                a,
                b,
                n,
            } => {
                // Excel counts on past nought as 0, 1, 2 …
                let number = (a + b * (n + k) as f64).round().abs() as u64;
                Some(Value::Text(format!(
                    "{before}{number:0digits$}{after}",
                    digits = *digits
                )))
            }
            Plan::Members {
                list,
                last,
                step,
                case,
            } => {
                let members = LISTS[*list];
                let member = members[(last + step * (k + 1)) % members.len()];
                Some(Value::Text(match case {
                    Case::AsListed => member.to_owned(),
                    Case::Upper => member.to_ascii_uppercase(),
                    Case::Lower => member.to_ascii_lowercase(),
                }))
            }
        }
    }
}

impl Series {
    /// The `k`th value after `start`, if it does not go past the stop.
    pub(crate) fn value(&self, start: f64, k: usize) -> Option<f64> {
        let count = k as i64;
        let k = k as f64;
        let value = match self.kind {
            SeriesType::Linear => round15(start + self.step * k),
            SeriesType::Growth => round15(start * self.step.powf(k)),
            SeriesType::Date(unit) => {
                let step = (self.step.round() as i64).checked_mul(count)?;
                match unit {
                    DateUnit::Day => start + step as f64,
                    DateUnit::Weekday => add_weekdays(start, step)?,
                    DateUnit::Month => add_months(start, step)?,
                    DateUnit::Year => add_months(start, step.checked_mul(12)?)?,
                }
            }
            SeriesType::AutoFill => return None,
        };
        if !value.is_finite() {
            return None;
        }
        let rising = match self.kind {
            SeriesType::Growth => start.abs() * self.step.abs() >= start.abs(),
            _ => self.step >= 0.0,
        };
        match self.stop {
            Some(stop) if rising && value > stop => None,
            Some(stop) if !rising && value < stop => None,
            _ => Some(value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Item {
        Item::of(Some(&CellContent::Value(Value::Text(s.into()))), None)
    }

    fn num(x: f64) -> Item {
        Item::Number(x)
    }

    fn values(items: &[Item], count: usize) -> Vec<Value> {
        let plan = Plan::of(items, false);
        (0..count)
            .map(|k| plan.value(k).expect("a series"))
            .collect()
    }

    fn texts(items: &[Item], count: usize) -> Vec<String> {
        values(items, count)
            .into_iter()
            .map(|v| match v {
                Value::Text(t) => t,
                other => panic!("not text: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn numbers_follow_their_line_and_one_number_is_copied() {
        assert_eq!(
            values(&[num(1.0), num(2.0)], 3),
            [3.0, 4.0, 5.0].map(Value::Number)
        );
        assert_eq!(
            values(&[num(10.0), num(8.0)], 2),
            [6.0, 4.0].map(Value::Number)
        );
        // A best fit, as Excel's fill handle makes it.
        let fitted = values(&[num(1.0), num(3.0), num(4.0)], 1);
        let Value::Number(x) = fitted[0] else {
            panic!()
        };
        assert!((x - 17.0 / 3.0).abs() < 1e-9, "{x}");
        assert_eq!(Plan::of(&[num(7.0)], false), Plan::Copy);
        assert_eq!(values(&[num(0.1), num(0.2)], 1), [Value::Number(0.3)]);
    }

    #[test]
    fn text_with_a_number_counts_on() {
        assert_eq!(texts(&[text("第1周")], 3), ["第2周", "第3周", "第4周"]);
        assert_eq!(
            texts(&[text("Item 1"), text("Item 3")], 2),
            ["Item 5", "Item 7"]
        );
        assert_eq!(texts(&[text("A-009")], 2), ["A-010", "A-011"]);
        assert_eq!(Plan::of(&[text("产品")], false), Plan::Copy);
        // Different words around the number are repeated.
        assert_eq!(Plan::of(&[text("a1"), text("b2")], false), Plan::Copy);
    }

    #[test]
    fn list_members_go_round_their_list() {
        assert_eq!(texts(&[text("十一月")], 3), ["十二月", "一月", "二月"]);
        assert_eq!(texts(&[text("星期五")], 3), ["星期六", "星期日", "星期一"]);
        assert_eq!(texts(&[text("jan"), text("mar")], 2), ["may", "jul"]);
        assert_eq!(texts(&[text("MON")], 1), ["TUE"]);
        assert_eq!(texts(&[text("第三季")], 2), ["第四季", "第一季"]);
        assert_eq!(texts(&[text("甲")], 2), ["乙", "丙"]);
    }

    #[test]
    fn dates_step_by_days_or_months() {
        let jan31 = date_to_serial(2026, 1, 31).unwrap();
        let feb28 = date_to_serial(2026, 2, 28).unwrap();
        assert_eq!(
            values(&[Item::Date(jan31)], 1),
            [Value::Number(jan31 + 1.0)]
        );
        // The same day of the month, a month apart.
        let jan15 = date_to_serial(2026, 1, 15).unwrap();
        let feb15 = date_to_serial(2026, 2, 15).unwrap();
        assert_eq!(
            values(&[Item::Date(jan15), Item::Date(feb15)], 1),
            [Value::Number(date_to_serial(2026, 3, 15).unwrap())]
        );
        assert_eq!(add_months(jan31, 1), Some(feb28));
        // One time steps by an hour.
        assert_eq!(
            values(&[Item::Time(0.375)], 1),
            [Value::Number(round15(0.375 + 1.0 / 24.0))]
        );
    }

    #[test]
    fn series_stop_at_their_stop_value() {
        let series = Series {
            rows: false,
            kind: SeriesType::Linear,
            step: 2.0,
            stop: Some(7.0),
        };
        let filled: Vec<Option<f64>> = (1..5).map(|k| series.value(1.0, k)).collect();
        assert_eq!(filled, [Some(3.0), Some(5.0), Some(7.0), None]);
        let growth = Series {
            kind: SeriesType::Growth,
            stop: None,
            ..series
        };
        assert_eq!(growth.value(3.0, 3), Some(24.0));
        // Friday to Monday is one weekday.
        let friday = date_to_serial(2026, 12, 25).unwrap();
        let weekdays = Series {
            kind: SeriesType::Date(DateUnit::Weekday),
            step: 1.0,
            stop: None,
            ..series
        };
        assert_eq!(weekdays.value(friday, 1), Some(friday + 3.0));
        let years = Series {
            kind: SeriesType::Date(DateUnit::Year),
            step: 1.0,
            stop: None,
            ..series
        };
        let leap = date_to_serial(2024, 2, 29).unwrap();
        assert_eq!(years.value(leap, 1), date_to_serial(2025, 2, 28));
    }

    #[test]
    fn weekdays_a_week_at_a_time_as_one_by_one() {
        let one_by_one = |serial: f64, days: i64| {
            let mut at = serial;
            let mut left = days.abs();
            while left > 0 {
                at += days.signum() as f64;
                left -= i64::from(!matches!(weekday(at).unwrap(), 0 | 6));
            }
            at
        };
        let start = date_to_serial(2026, 12, 21).unwrap() + 0.25;
        for from in (0..7).map(|day| start + f64::from(day)) {
            for days in -40..=40 {
                assert_eq!(add_weekdays(from, days), Some(one_by_one(from, days)));
            }
        }
    }

    /// Numbers no date can hold, as a file or an agent may give them, end
    /// the series: they neither overflow nor take an age.
    #[test]
    fn steps_beyond_reason() {
        let start = date_to_serial(2026, 12, 21).unwrap();
        for unit in [
            DateUnit::Day,
            DateUnit::Weekday,
            DateUnit::Month,
            DateUnit::Year,
        ] {
            for step in [1e18, -1e18, f64::MAX, f64::INFINITY, f64::NAN] {
                let series = Series {
                    rows: false,
                    kind: SeriesType::Date(unit),
                    step,
                    stop: None,
                };
                for k in [1, 2, 100, 1_048_575] {
                    if unit != DateUnit::Day && !step.is_nan() {
                        assert_eq!(series.value(start, k), None, "{unit:?} {step} {k}");
                    }
                    let _ = series.value(f64::MAX, k);
                }
            }
        }
        // A whole column of weekdays takes no time either.
        let all = (1..1_048_576).map(|k| add_weekdays(start, k));
        assert_eq!(all.flatten().count(), 1_048_575);
        let far = Plan::of(
            &[
                Item::Date(1.0),
                Item::Date(date_to_serial(9999, 1, 1).unwrap()),
            ],
            false,
        );
        for k in [0, 1_000, 1_048_575] {
            let _ = far.value(k);
        }
    }
}
