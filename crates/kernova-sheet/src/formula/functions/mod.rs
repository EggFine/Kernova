//! The worksheet functions Kernova evaluates: one list per category, each
//! function with its help, its arguments and how it is calculated.
//!
//! # Adding a function
//!
//! Add a [`Func`] to its category's `FUNCS`, by name:
//!
//! ```ignore
//! func("PMT", Financial,
//!     "rate 每期利率|nper 付款总期数|pv 现值|[fv] 未来值，省略为 0|[type] 0 期末付款，1 期初付款",
//!     "按固定利率和等额分期，计算贷款每期的付款额。",
//!     Call::Each(pmt)),
//! ```
//!
//! The arguments are separated by `|`: the name Excel gives it, in brackets
//! if it may be left out, then what it is. `...` last means the ones before
//! it in brackets may be repeated. The number of arguments is checked from
//! this list, so a function never sees too few or too many.
//!
//! How it is calculated is one of [`Call`]'s ways. Most functions take one
//! value for each argument and are [`Call::Each`]: given an array or a range,
//! they are called once for each of its places, and need know nothing of it.

mod args;
mod compat;
pub(crate) mod criteria;
mod database;
mod date;
mod engineering;
mod financial;
mod info;
mod logical;
mod lookup;
mod math;
pub(super) mod search;
mod special;
mod stats;
mod text;
mod web;

pub(crate) use args::Args;
pub(crate) use search::Indexes;

use super::eval::Calc;
use super::node::Node;
use super::value::{Res, Val};
use crate::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

/// The categories of Excel's 插入函数 dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Financial,
    DateTime,
    Math,
    Statistical,
    Lookup,
    Database,
    Text,
    Logical,
    Information,
    Engineering,
    Web,
    Compatibility,
}

impl Category {
    /// In the order Excel's dialog lists them.
    pub const ALL: [Category; 12] = [
        Category::Financial,
        Category::DateTime,
        Category::Math,
        Category::Statistical,
        Category::Lookup,
        Category::Database,
        Category::Text,
        Category::Logical,
        Category::Information,
        Category::Engineering,
        Category::Web,
        Category::Compatibility,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Financial => "财务",
            Category::DateTime => "日期与时间",
            Category::Math => "数学与三角函数",
            Category::Statistical => "统计",
            Category::Lookup => "查找与引用",
            Category::Database => "数据库",
            Category::Text => "文本",
            Category::Logical => "逻辑",
            Category::Information => "信息",
            Category::Engineering => "工程",
            Category::Web => "Web",
            Category::Compatibility => "兼容性",
        }
    }
}

/// How a function is calculated.
#[derive(Clone, Copy)]
pub(crate) enum Call {
    /// From one value for each argument.
    Each(fn(&Args) -> Res<Value>),
    /// From one value for each argument and what the calculation knows,
    /// such as the time and the formula's own cell.
    EachIn(fn(&mut Calc, &Args) -> Res<Value>),
    /// From arguments of which some are one value (`v`; the function is
    /// called for each place of an array given there) and the others
    /// whatever is given (`r`), as the pattern has them in order. The part
    /// of the pattern after a `|` repeats: `"r|rv"` is SUMIFS. A `v`
    /// argument is a [`Val::V`], or [`Val::Missing`] if left out between
    /// commas; one past the end is not there.
    Mixed(&'static str, fn(&mut Calc, &[Val]) -> Val),
    /// From arguments the function works out itself, where not all of them
    /// are wanted (IF) or they are not values (LAMBDA's helpers).
    Lazy(fn(&mut Calc, &[Node]) -> Val),
}

/// How a function takes its argument at `i`: `v` for one value, `r` for
/// whatever is given. The part of the pattern after `|` repeats.
pub(crate) fn pattern_at(pattern: &str, i: usize) -> u8 {
    let (fixed, repeated) = pattern.split_once('|').unwrap_or((pattern, ""));
    let (fixed, repeated) = (fixed.as_bytes(), repeated.as_bytes());
    if i < fixed.len() {
        fixed[i]
    } else if repeated.is_empty() {
        fixed.last().copied().unwrap_or(b'r')
    } else {
        repeated[(i - fixed.len()) % repeated.len()]
    }
}

/// Calculated again at every recalculation, whatever it refers to.
pub(crate) const VOLATILE: u16 = 1;
/// Newer than Excel 2007: files write it with `_xlfn.` in front.
pub(crate) const NEW: u16 = 2;
/// Files write it with `_xlfn._xlws.` in front.
pub(crate) const NEW_SHEET: u16 = 4;
/// One of the old Analysis ToolPak's, which take arrays but give
/// `#VALUE!` for a range of more than one cell.
pub(crate) const NO_RANGES: u16 = 8;
/// Left out of the lists people choose from, as Excel leaves it out, but
/// evaluated.
pub(crate) const HIDDEN: u16 = 16;
/// Changes when rows are hidden or filtered.
pub(crate) const BY_ROWS_SHOWN: u16 = 32;
/// Asks where references are, or gives others from them, without reading
/// all their cells: it may stand in one of them, as `=ROWS(A$1:A1)` does.
pub(crate) const PLACES: u16 = 64;
/// Fetches something from outside the workbook, or sends something there,
/// when a program works it out or it is clicked, whether or not Kernova does;
/// or tells of the computer. An assistant that may only see a part of a
/// workbook may not write it.
pub(crate) const GOES_OUT: u16 = 128;

/// A worksheet function.
pub(crate) struct Func {
    pub name: &'static str,
    pub category: Category,
    /// The arguments; see the module's notes.
    pub args: &'static str,
    pub summary: &'static str,
    pub call: Call,
    pub traits: u16,
    /// The fewest and the most arguments, read from `args`.
    least: u16,
    most: u16,
}

impl std::fmt::Debug for Func {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

impl Func {
    pub fn takes(&self, args: usize) -> bool {
        (usize::from(self.least)..=usize::from(self.most)).contains(&args)
    }

    pub fn no_ranges(&self) -> bool {
        self.traits & NO_RANGES != 0
    }

    /// Whether it gives references that may differ for each place of an
    /// array it is called with.
    pub fn gives_references(&self) -> bool {
        matches!(self.name, "INDEX" | "INDIRECT" | "OFFSET" | "XLOOKUP")
    }

    /// Whether it takes several references one by one, giving a result for
    /// each: `SUBTOTAL(103,OFFSET(A2,ROW(A2:A9)-2,0))` is an array. Others
    /// take the values of all of them.
    pub fn takes_each_reference(&self) -> bool {
        const NAMES: [&str; 10] = [
            "AVERAGEIF",
            "AVERAGEIFS",
            "COUNTBLANK",
            "COUNTIF",
            "COUNTIFS",
            "MAXIFS",
            "MINIFS",
            "SUBTOTAL",
            "SUMIF",
            "SUMIFS",
        ];
        self.category == Category::Database || NAMES.contains(&self.name)
    }

    pub const fn with(mut self, traits: u16) -> Func {
        self.traits |= traits;
        self
    }
}

/// The most arguments a function takes, as in Excel.
const MOST: u16 = 255;

/// The fewest and the most arguments a list of them allows.
const fn counts(args: &str) -> (u16, u16) {
    let bytes = args.as_bytes();
    let (mut least, mut most) = (0, 0);
    let mut i = 0;
    let mut start = true;
    while i < bytes.len() {
        if start {
            if bytes[i] == b'.' {
                return (least, MOST);
            }
            most += 1;
            if bytes[i] != b'[' {
                least = most;
            }
            start = false;
        }
        if bytes[i] == b'|' {
            start = true;
        }
        i += 1;
    }
    (least, most)
}

/// An entry of a category's list.
pub(crate) const fn func(
    name: &'static str,
    category: Category,
    args: &'static str,
    summary: &'static str,
    call: Call,
) -> Func {
    let (least, most) = counts(args);
    Func {
        name,
        category,
        args,
        summary,
        call,
        traits: 0,
        least,
        most,
    }
}

/// Every category's functions.
const LISTS: &[&[Func]] = &[
    compat::FUNCS,
    database::FUNCS,
    date::FUNCS,
    engineering::FUNCS,
    financial::FUNCS,
    info::FUNCS,
    logical::FUNCS,
    lookup::FUNCS,
    math::FUNCS,
    stats::averages::FUNCS,
    stats::continuous::FUNCS,
    stats::discrete::FUNCS,
    stats::ets::FUNCS,
    stats::linest::FUNCS,
    stats::order::FUNCS,
    stats::pairs::FUNCS,
    stats::spread::FUNCS,
    stats::testing::FUNCS,
    text::FUNCS,
    web::FUNCS,
];

static BY_NAME: LazyLock<HashMap<&'static str, &'static Func>> = LazyLock::new(|| {
    LISTS
        .iter()
        .flat_map(|list| list.iter())
        .map(|func| (func.name, func))
        .collect()
});

/// The functions Kernova evaluates, in upper case and in order.
pub static FUNCTIONS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut names: Vec<&str> = BY_NAME
        .values()
        .filter(|func| func.traits & HIDDEN == 0)
        .map(|func| func.name)
        .collect();
    names.sort_unstable();
    names
});

/// Every function, in the order of their names.
pub(crate) fn all() -> impl Iterator<Item = &'static Func> {
    FUNCTIONS.iter().filter_map(|name| find(name))
}

/// A function by its name in upper case.
pub(crate) fn find(name: &str) -> Option<&'static Func> {
    BY_NAME.get(name).copied()
}

/// Whether Kernova evaluates a function, by its name in upper case.
pub fn is_known(name: &str) -> bool {
    BY_NAME.contains_key(name)
}

/// The functions that fetch or send something when they are worked out or
/// followed, or tell of the computer, in upper case.
pub fn going_out() -> impl Iterator<Item = &'static str> {
    let out = BY_NAME.values().filter(|func| func.traits & GOES_OUT != 0);
    out.map(|func| func.name)
}

/// What files write before a function's name.
pub(crate) fn file_prefix(name: &str) -> &'static str {
    match find(name) {
        Some(func) if func.traits & NEW_SHEET != 0 => "_xlfn._xlws.",
        Some(func) if func.traits & NEW != 0 => "_xlfn.",
        _ => "",
    }
}

/// What files call a function that Excel's Chinese version has another name
/// for. Excel does not know the Chinese one in a file.
pub(crate) fn file_name(name: &str) -> &str {
    match name.to_ascii_uppercase().as_str() {
        "RMB" => "DOLLAR",
        "WIDECHAR" => "DBCS",
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CellError, CellRef, Value};

    #[test]
    fn arguments_are_counted_from_their_help() {
        assert_eq!(counts(""), (0, 0));
        assert_eq!(counts("number 数字"), (1, 1));
        assert_eq!(counts("a 甲|b 乙|[c] 丙"), (2, 3));
        assert_eq!(counts("a 甲|[b] 乙|..."), (1, MOST));
    }

    #[test]
    fn files_have_the_names_every_excel_knows() {
        let in_file = |text: &str| crate::formula::parse(text).unwrap().to_file_text();
        assert_eq!(in_file("RMB(A1,2)&WIDECHAR(A2)"), "DOLLAR(A1,2)&DBCS(A2)");
        assert_eq!(in_file("DAYS(A1,A2)"), "_xlfn.DAYS(A1,A2)");
        assert_eq!(
            in_file("NETWORKDAYS.INTL(A1,A2)"),
            "NETWORKDAYS.INTL(A1,A2)"
        );
    }

    /// Whatever Kernova does not go online for would, in Excel.
    #[test]
    fn functions_that_go_online_are_marked() {
        let url = "\"https://example.com/a.png\"";
        let book = crate::Workbook::new();
        let mut blocked = Vec::new();
        for func in BY_NAME.values() {
            for count in 1..=3 {
                let args = vec![url; count].join(",");
                for text in [
                    format!("{}({args})", func.name),
                    format!("{}(1,{args})", func.name),
                ] {
                    let value = book.evaluate(book.active(), CellRef::new(0, 0), &text);
                    let error = Value::Error(CellError::Blocked);
                    if value.is_some_and(|rows| rows.concat().contains(&error)) {
                        blocked.push(func.name);
                    }
                }
            }
        }
        assert!(blocked.contains(&"WEBSERVICE") && blocked.contains(&"IMAGE"));
        let out: Vec<&str> = going_out().collect();
        assert!(blocked.iter().all(|name| out.contains(name)), "{blocked:?}");
    }

    #[test]
    fn no_function_is_listed_twice() {
        let count: usize = LISTS.iter().map(|list| list.len()).sum();
        assert_eq!(count, BY_NAME.len());
        for func in BY_NAME.values() {
            assert_eq!(func.name, func.name.to_uppercase());
            assert!(!func.summary.is_empty(), "{}", func.name);
            assert!(
                func.summary.ends_with('。'),
                "{}: {}",
                func.name,
                func.summary
            );
        }
    }
}
