//! What each function Kernova evaluates is for, as Excel's 插入函数
//! dialog and its argument hints tell it: the category, the arguments in
//! Excel's own words and a line on what it gives.

use super::functions::{self, Category, Func};
use std::collections::HashMap;
use std::sync::LazyLock;

/// One argument of a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArgumentHelp {
    /// As Excel names it: `number1`, in brackets if it may be left out
    /// (`[number2]`), and `...` where more of those before may follow.
    pub name: &'static str,
    /// What it is; empty for `...`.
    pub about: &'static str,
}

/// One function's help.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionHelp {
    pub name: &'static str,
    pub category: Category,
    pub args: Vec<ArgumentHelp>,
    pub summary: &'static str,
}

impl FunctionHelp {
    fn new(func: &'static Func) -> FunctionHelp {
        FunctionHelp {
            name: func.name,
            category: func.category,
            args: func
                .args
                .split('|')
                .filter(|arg| !arg.is_empty())
                .map(|arg| {
                    let (name, about) = arg.split_once(' ').unwrap_or((arg, ""));
                    ArgumentHelp { name, about }
                })
                .collect(),
            summary: func.summary,
        }
    }

    /// `SUM(number1, [number2], ...)`.
    pub fn syntax(&self) -> String {
        let args: Vec<&str> = self.args.iter().map(|arg| arg.name).collect();
        format!("{}({})", self.name, args.join(", "))
    }

    /// Which of [`Self::args`] the argument at `index` is: past the end of
    /// those that go on, one of the repeated ones before the `...`.
    pub fn arg_at(&self, index: usize) -> Option<usize> {
        let goes_on = self.args.last().is_some_and(|arg| arg.name == "...");
        let named = self.args.len() - usize::from(goes_on);
        if index < named {
            return Some(index);
        }
        if !goes_on || named == 0 {
            return None;
        }
        let repeated = self.repeated();
        Some(named - repeated + (index - named) % repeated)
    }

    /// What the argument at `index` is called, those that go on counted on:
    /// `number3` of SUM. In brackets if it may be left out.
    pub fn arg_name(&self, index: usize) -> Option<String> {
        let at = self.arg_at(index)?;
        let name = self.args[at].name;
        if at == index {
            return Some(name.to_owned());
        }
        let bare = name.trim_matches(['[', ']']);
        let word = bare.trim_end_matches(|c: char| c.is_ascii_digit());
        let first: usize = bare[word.len()..].parse().unwrap_or(1);
        Some(format!(
            "[{word}{}]",
            first + (index - at) / self.repeated()
        ))
    }

    /// How many arguments go on together: pairs, as SUMIFS takes them, go
    /// on as pairs.
    pub fn repeated(&self) -> usize {
        self.args
            .iter()
            .rev()
            .skip(1)
            .take_while(|arg| arg.name.starts_with('['))
            .count()
            .max(1)
    }
}

static HELP: LazyLock<Vec<FunctionHelp>> =
    LazyLock::new(|| functions::all().map(FunctionHelp::new).collect());

static BY_NAME: LazyLock<HashMap<&'static str, usize>> = LazyLock::new(|| {
    HELP.iter()
        .enumerate()
        .map(|(i, help)| (help.name, i))
        .collect()
});

/// The help of a function Kernova evaluates, by its name in any case.
pub fn function_help(name: &str) -> Option<&'static FunctionHelp> {
    let at = BY_NAME.get(name.to_uppercase().as_str())?;
    HELP.get(*at)
}

/// The functions of a category, or all of them, by name.
pub fn functions_in(category: Option<Category>) -> impl Iterator<Item = &'static FunctionHelp> {
    HELP.iter()
        .filter(move |help| category.is_none_or(|category| help.category == category))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_go_on_as_they_are_repeated() {
        let sum = function_help("sum").unwrap();
        assert_eq!(sum.syntax(), "SUM(number1, [number2], ...)");
        assert_eq!(sum.arg_at(0), Some(0));
        assert_eq!(sum.arg_at(5), Some(1), "past the end, number2 again");
        let if_ = function_help("IF").unwrap();
        assert_eq!(if_.arg_at(2), Some(2));
        assert_eq!(if_.arg_at(3), None);
        assert_eq!(function_help("PI").unwrap().syntax(), "PI()");
        let sumifs = function_help("SUMIFS").unwrap();
        assert_eq!(
            sumifs.args[sumifs.arg_at(5).unwrap()].name,
            "[criteria_range2]"
        );
        assert_eq!(sumifs.args[sumifs.arg_at(8).unwrap()].name, "[criteria2]");
        assert_eq!(sum.arg_name(0).unwrap(), "number1");
        assert_eq!(sum.arg_name(1).unwrap(), "[number2]");
        assert_eq!(sum.arg_name(4).unwrap(), "[number5]");
        assert_eq!(sumifs.arg_name(5).unwrap(), "[criteria_range3]");
        assert_eq!(sumifs.arg_name(8).unwrap(), "[criteria4]");
    }

    #[test]
    fn every_argument_says_what_it_is() {
        for help in HELP.iter() {
            for arg in &help.args {
                assert!(
                    arg.name == "..." || !arg.about.is_empty(),
                    "{}: {}",
                    help.name,
                    arg.name
                );
            }
        }
    }
}
