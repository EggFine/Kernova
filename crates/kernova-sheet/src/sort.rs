//! Sorting and filtering as Excel's 排序和筛选 does: the order it puts
//! values in, and the conditions of its 自动筛选.

use crate::Value;
use crate::formula::functions::criteria::Pattern;
use crate::formula::value;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::CellRange;

/// One level of a sort: the column it goes by (the row, sorting left to
/// right), and which way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortKey {
    pub line: u32,
    pub descending: bool,
}

/// What Excel's 排序 dialog asks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SortOptions {
    /// The levels, the first one first; each later one orders what the
    /// ones before it leave equal.
    pub keys: Vec<SortKey>,
    /// 数据包含标题: the first line stays where it is.
    pub header: bool,
    /// 区分大小写: lower case before upper case where the letters are the
    /// same.
    pub case_sensitive: bool,
    /// 按行排序: the columns are put in order, by the values of rows.
    pub left_to_right: bool,
}

/// Where a value goes in Excel's ascending order: numbers (dates among
/// them), then text, then logical values, then errors. Blank cells come
/// last whichever way the sort goes.
fn rank(value: &Value) -> u8 {
    match value {
        Value::Number(_) => 0,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Error(_) => 3,
        Value::Empty => 4,
    }
}

/// Text in Excel's order: letters whatever their case and Chinese by
/// pinyin, then, with 区分大小写, lower case first.
fn compare_text(a: &str, b: &str, case_sensitive: bool) -> Ordering {
    let order = value::compare_text(a, b);
    if order == Ordering::Equal && case_sensitive {
        return lower_case_first(a, b);
    }
    order
}

/// Texts of the same letters, letter by letter.
fn lower_case_first(a: &str, b: &str) -> Ordering {
    for (x, y) in a.chars().zip(b.chars()) {
        if x != y {
            return match (x.is_lowercase(), y.is_lowercase()) {
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                _ => x.cmp(&y),
            };
        }
    }
    a.len().cmp(&b.len())
}

/// How `a` and `b` go in a sort: ascending, or descending, where blank
/// cells still come last.
pub fn compare_values(a: &Value, b: &Value, descending: bool, case_sensitive: bool) -> Ordering {
    let (ra, rb) = (rank(a), rank(b));
    if ra == 4 || rb == 4 {
        return ra.cmp(&rb);
    }
    let order = if ra != rb {
        ra.cmp(&rb)
    } else {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => (x + 0.0).total_cmp(&(y + 0.0)),
            (Value::Text(x), Value::Text(y)) => compare_text(x, y, case_sensitive),
            (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
            _ => Ordering::Equal,
        }
    };
    if descending { order.reverse() } else { order }
}

/// How the lines of a sort go, each by its values in the sort's keys:
/// the old index of each line, in the new order. Equal lines keep their
/// order, as in Excel.
pub fn sort_order(lines: &[Vec<Value>], options: &SortOptions) -> Vec<usize> {
    let keys: Vec<Key> = lines.iter().flatten().map(Key::of).collect();
    let levels = lines.first().map_or(0, Vec::len);
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|&a, &b| {
        for (index, key) in options.keys.iter().enumerate() {
            let (x, y) = (&keys[a * levels + index], &keys[b * levels + index]);
            let order = x.compare(y, key.descending, options.case_sensitive);
            if order != Ordering::Equal {
                return order;
            }
        }
        Ordering::Equal
    });
    order
}

/// A value made ready to be compared with many others, as
/// [`compare_values`] does.
struct Key<'a> {
    rank: u8,
    /// Numbers of their order that decide between most values: of a text,
    /// where its first two characters go.
    head: u64,
    places: Vec<u32>,
    text: &'a str,
}

impl<'a> Key<'a> {
    fn of(value: &'a Value) -> Key<'a> {
        let (mut places, mut text) = (Vec::new(), "");
        let head = match value {
            Value::Number(n) => {
                // The bits of numbers go as the numbers, but for the sign.
                let bits = (n + 0.0).to_bits() as i64;
                let bits = bits ^ (((bits >> 63) as u64) >> 1) as i64;
                (bits as u64) ^ (1 << 63)
            }
            Value::Text(own) => {
                (places, text) = (value::text_places(own), own);
                let place = |at: usize| places.get(at).map_or(0, |place| u64::from(*place) + 1);
                place(0) << 32 | place(1)
            }
            Value::Bool(b) => u64::from(*b),
            Value::Error(_) | Value::Empty => 0,
        };
        Key {
            rank: rank(value),
            head,
            places,
            text,
        }
    }

    fn compare(&self, other: &Key, descending: bool, case_sensitive: bool) -> Ordering {
        if self.rank == 4 || other.rank == 4 {
            return self.rank.cmp(&other.rank);
        }
        let mut order = (self.rank, self.head).cmp(&(other.rank, other.head));
        if order == Ordering::Equal && self.rank == 1 {
            order = self.places.cmp(&other.places);
            if order == Ordering::Equal && case_sensitive {
                order = lower_case_first(self.text, other.text);
            }
        }
        if descending { order.reverse() } else { order }
    }
}

/// What a condition of 自定义自动筛选 compares with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilterOp {
    Equal,
    NotEqual,
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
    BeginsWith,
    EndsWith,
    Contains,
    NotContains,
}

impl FilterOp {
    pub const ALL: [FilterOp; 10] = [
        FilterOp::Equal,
        FilterOp::NotEqual,
        FilterOp::Greater,
        FilterOp::GreaterOrEqual,
        FilterOp::Less,
        FilterOp::LessOrEqual,
        FilterOp::BeginsWith,
        FilterOp::EndsWith,
        FilterOp::Contains,
        FilterOp::NotContains,
    ];

    /// The words Excel's dialog shows.
    pub fn label(self) -> &'static str {
        match self {
            FilterOp::Equal => "等于",
            FilterOp::NotEqual => "不等于",
            FilterOp::Greater => "大于",
            FilterOp::GreaterOrEqual => "大于或等于",
            FilterOp::Less => "小于",
            FilterOp::LessOrEqual => "小于或等于",
            FilterOp::BeginsWith => "开头是",
            FilterOp::EndsWith => "结尾是",
            FilterOp::Contains => "包含",
            FilterOp::NotContains => "不包含",
        }
    }
}

/// One condition of 自定义自动筛选: an operator and what it compares
/// with, where `?` stands for any one character and `*` for any run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Condition {
    pub op: FilterOp,
    pub value: String,
}

/// What a column of an AutoFilter lets through.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum ColumnFilter {
    /// The values ticked in the list, as the cells show them, and
    /// whether 空白 is.
    Values {
        texts: BTreeSet<String>,
        blanks: bool,
    },
    /// 自定义自动筛选: one condition, or two joined by 与 or 或.
    Custom {
        first: Condition,
        second: Option<Condition>,
        and: bool,
    },
}

/// A condition made ready to look at many cells.
struct Check<'a> {
    op: FilterOp,
    wanted: &'a str,
    /// What is wanted, if that is a number.
    number: Option<f64>,
    pattern: Pattern,
}

impl Condition {
    fn check(&self) -> Check<'_> {
        let wanted = self.value.trim();
        let pattern = match self.op {
            FilterOp::BeginsWith => format!("{wanted}*"),
            FilterOp::EndsWith => format!("*{wanted}"),
            FilterOp::Contains | FilterOp::NotContains => format!("*{wanted}*"),
            _ => wanted.to_owned(),
        };
        Check {
            op: self.op,
            wanted,
            number: crate::parse_number(wanted).map(|(number, _)| number),
            pattern: Pattern::new(&pattern),
        }
    }

    /// Whether a cell holding `value`, shown as `shown`, meets the
    /// condition. Numbers compare as numbers with a number, anything
    /// else as text, case aside.
    pub fn matches(&self, value: &Value, shown: &str) -> bool {
        self.check().matches(value, shown)
    }
}

impl Check<'_> {
    fn matches(&self, value: &Value, shown: &str) -> bool {
        let ordered = |order: Ordering| match self.op {
            FilterOp::Greater => order == Ordering::Greater,
            FilterOp::GreaterOrEqual => order != Ordering::Less,
            FilterOp::Less => order == Ordering::Less,
            FilterOp::LessOrEqual => order != Ordering::Greater,
            _ => false,
        };
        match self.op {
            FilterOp::Equal | FilterOp::NotEqual => {
                let same = match (value, self.number) {
                    (Value::Number(x), Some(y)) => (x - y).abs() < 1e-9,
                    _ if self.wanted.is_empty() => shown.is_empty(),
                    _ => self.pattern.matches(shown),
                };
                same == (self.op == FilterOp::Equal)
            }
            FilterOp::Greater
            | FilterOp::GreaterOrEqual
            | FilterOp::Less
            | FilterOp::LessOrEqual => match (value, self.number) {
                (Value::Number(x), Some(y)) => ordered(x.total_cmp(&y)),
                (Value::Number(_), None) | (Value::Empty, _) => false,
                (_, Some(_)) => false,
                _ => ordered(compare_text(shown, self.wanted, false)),
            },
            FilterOp::BeginsWith | FilterOp::EndsWith | FilterOp::Contains => {
                self.pattern.matches(shown)
            }
            FilterOp::NotContains => !self.pattern.matches(shown),
        }
    }
}

impl ColumnFilter {
    /// Whether a cell holding `value`, shown as `shown`, is let through.
    pub fn matches(&self, value: &Value, shown: &str) -> bool {
        self.check()(value, shown)
    }

    /// As [`matches`](ColumnFilter::matches), for many cells.
    pub fn check(&self) -> impl Fn(&Value, &str) -> bool + '_ {
        let checks = match self {
            ColumnFilter::Values { .. } => None,
            ColumnFilter::Custom { first, second, .. } => {
                Some((first.check(), second.as_ref().map(Condition::check)))
            }
        };
        move |value, shown| match (self, &checks) {
            (ColumnFilter::Values { texts, blanks }, _) => {
                if shown.trim().is_empty() {
                    *blanks
                } else {
                    texts.contains(shown)
                }
            }
            (ColumnFilter::Custom { and, .. }, Some((first, second))) => {
                let one = first.matches(value, shown);
                match second {
                    None => one,
                    Some(second) if *and => one && second.matches(value, shown),
                    Some(second) => one || second.matches(value, shown),
                }
            }
            (ColumnFilter::Custom { .. }, None) => true,
        }
    }
}

/// A sheet's 自动筛选: the range with its headings on the first row, the
/// conditions on its columns, and the rows the conditions hid when they
/// were last applied, as Excel keeps them until 重新应用.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoFilter {
    pub range: CellRange,
    /// By the column's index on the sheet.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub columns: BTreeMap<u32, ColumnFilter>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden: BTreeSet<u32>,
}

impl AutoFilter {
    pub fn new(range: CellRange) -> Self {
        AutoFilter {
            range,
            columns: BTreeMap::new(),
            hidden: BTreeSet::new(),
        }
    }

    /// Whether any column holds a condition.
    pub fn is_filtering(&self) -> bool {
        !self.columns.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Value {
        Value::Text(s.into())
    }

    #[test]
    fn ascending_puts_numbers_text_logical_errors_then_blanks() {
        let mut values = vec![
            Value::Empty,
            Value::Bool(true),
            text("b"),
            Value::Error(crate::CellError::Div0),
            Value::Number(3.),
            text("A"),
            Value::Bool(false),
            Value::Number(-1.),
        ];
        values.sort_by(|a, b| compare_values(a, b, false, false));
        assert_eq!(
            values,
            [
                Value::Number(-1.),
                Value::Number(3.),
                text("A"),
                text("b"),
                Value::Bool(false),
                Value::Bool(true),
                Value::Error(crate::CellError::Div0),
                Value::Empty,
            ]
        );
        values.sort_by(|a, b| compare_values(a, b, true, false));
        assert_eq!(values.first(), Some(&Value::Error(crate::CellError::Div0)));
        assert_eq!(values.last(), Some(&Value::Empty), "blanks stay last");
    }

    #[test]
    fn case_sensitive_puts_lower_case_first_and_ties_keep_their_order() {
        assert_eq!(compare_text("a", "A", true), Ordering::Less);
        assert_eq!(compare_text("a", "A", false), Ordering::Equal);
        let lines = vec![vec![text("B")], vec![text("a")], vec![text("A")]];
        let mut options = SortOptions {
            keys: vec![SortKey {
                line: 0,
                descending: false,
            }],
            ..SortOptions::default()
        };
        assert_eq!(sort_order(&lines, &options), [1, 2, 0]);
        options.case_sensitive = true;
        assert_eq!(sort_order(&lines, &options), [1, 2, 0]);
        let lines = vec![vec![text("A")], vec![text("a")]];
        assert_eq!(sort_order(&lines, &options), [1, 0]);
    }

    #[test]
    fn chinese_goes_by_pinyin_after_other_letters() {
        let words = ["张三", "abc", "李四", "Zoe", "阿东", "赵六", "陈一", "李二"];
        let lines: Vec<Vec<Value>> = words.iter().map(|word| vec![text(word)]).collect();
        let mut options = SortOptions {
            keys: vec![SortKey {
                line: 0,
                descending: false,
            }],
            ..SortOptions::default()
        };
        let sorted = |options: &SortOptions| -> Vec<&str> {
            let order = sort_order(&lines, options);
            order.into_iter().map(|line| words[line]).collect()
        };
        let up = ["abc", "Zoe", "阿东", "陈一", "李二", "李四", "张三", "赵六"];
        assert_eq!(sorted(&options), up);
        options.keys[0].descending = true;
        assert!(sorted(&options).into_iter().rev().eq(up));
        // One at a time they go the same way.
        let mut values: Vec<Value> = lines.concat();
        values.sort_by(|a, b| compare_values(a, b, false, false));
        assert_eq!(values, up.map(text));
    }

    #[test]
    fn keys_go_as_values_do() {
        let mut values: Vec<Value> = [
            "", "a", "A", "ab", "aB", "Ab", "阿", "阿b", "张", "zz", "é", "a\0", "啊",
        ]
        .map(text)
        .into();
        values.extend([0., -0., 1., -1., 1e300, -1e300, 5e-324, -5e-324, 0.1].map(Value::Number));
        values.extend([Value::Bool(true), Value::Bool(false), Value::Empty]);
        values.push(Value::Error(crate::CellError::Na));
        for (a, b) in values
            .iter()
            .flat_map(|a| values.iter().map(move |b| (a, b)))
        {
            for (down, case) in [(false, false), (false, true), (true, false), (true, true)] {
                let keyed = Key::of(a).compare(&Key::of(b), down, case);
                assert_eq!(keyed, compare_values(a, b, down, case), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn many_stars_do_not_take_forever() {
        let pattern = Condition {
            op: FilterOp::Contains,
            value: "a*".repeat(30) + "b",
        };
        assert!(!pattern.matches(&text("a"), &"a".repeat(2000)));
        let star = Condition {
            op: FilterOp::Equal,
            value: "5~*".into(),
        };
        assert!(star.matches(&text("5*"), "5*"));
        assert!(!star.matches(&text("55"), "55"));
    }

    #[test]
    fn conditions_compare_numbers_as_numbers_and_text_with_wildcards() {
        let at_least = Condition {
            op: FilterOp::GreaterOrEqual,
            value: "1000".into(),
        };
        assert!(at_least.matches(&Value::Number(1200.), "1200"));
        assert!(!at_least.matches(&Value::Number(860.), "860"));
        assert!(!at_least.matches(&text("abc"), "abc"));
        let starts = Condition {
            op: FilterOp::BeginsWith,
            value: "苹".into(),
        };
        assert!(starts.matches(&text("苹果"), "苹果"));
        assert!(!starts.matches(&text("香蕉"), "香蕉"));
        let pattern = Condition {
            op: FilterOp::Equal,
            value: "?果".into(),
        };
        assert!(pattern.matches(&text("苹果"), "苹果"));
        assert!(!pattern.matches(&text("芒果干"), "芒果干"));
        let not = Condition {
            op: FilterOp::NotContains,
            value: "A".into(),
        };
        assert!(not.matches(&text("xyz"), "xyz"));
        assert!(!not.matches(&text("bad"), "bad"), "case aside");
        let either = ColumnFilter::Custom {
            first: Condition {
                op: FilterOp::Less,
                value: "700".into(),
            },
            second: Some(Condition {
                op: FilterOp::Greater,
                value: "1400".into(),
            }),
            and: false,
        };
        assert!(either.matches(&Value::Number(640.), "640"));
        assert!(either.matches(&Value::Number(1530.), "1530"));
        assert!(!either.matches(&Value::Number(860.), "860"));
        let ticked = ColumnFilter::Values {
            texts: ["苹果".to_owned()].into(),
            blanks: true,
        };
        assert!(ticked.matches(&text("苹果"), "苹果"));
        assert!(ticked.matches(&Value::Empty, ""));
        assert!(!ticked.matches(&text("香蕉"), "香蕉"));
    }
}
