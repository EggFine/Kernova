//! The conditions of SUMIF, COUNTIFS and their kin: `">5"`, `"苹果*"`.

use super::search::Key;
use crate::formula::eval::Calc;
use crate::formula::text_value::number_in;
use crate::formula::value::{Array, Res, Val, compare_numbers, compare_text};
use crate::{CellError, CellRange, CellRef, Value};
use std::cmp::Ordering;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Test {
    Equal,
    Not,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl Test {
    fn holds(self, ordering: Ordering) -> bool {
        match self {
            Test::Equal => ordering.is_eq(),
            Test::Not => ordering.is_ne(),
            Test::Less => ordering.is_lt(),
            Test::LessOrEqual => ordering.is_le(),
            Test::Greater => ordering.is_gt(),
            Test::GreaterOrEqual => ordering.is_ge(),
        }
    }
}

#[derive(Clone, Debug)]
enum Target {
    /// `"="` alone: cells that hold nothing.
    Nothing,
    /// `""`: cells that hold nothing or empty text.
    Blank,
    Number(f64),
    Bool(bool),
    Error(CellError),
    Text(String),
    /// Text with `*` or `?` in it.
    Pattern(Pattern),
}

/// One condition.
#[derive(Clone, Debug)]
pub(crate) struct Criterion {
    test: Test,
    target: Target,
}

impl Criterion {
    pub fn new(value: &Value) -> Criterion {
        let equal = |target| Criterion {
            test: Test::Equal,
            target,
        };
        let text = match value {
            Value::Text(text) => text.as_str(),
            Value::Number(n) => return equal(Target::Number(*n)),
            Value::Bool(b) => return equal(Target::Bool(*b)),
            Value::Error(error) => return equal(Target::Error(*error)),
            // An empty cell as the condition stands for 0.
            Value::Empty => return equal(Target::Number(0.0)),
        };
        if text.is_empty() {
            return equal(Target::Blank);
        }
        let (test, rest) = [
            ("<>", Test::Not),
            ("<=", Test::LessOrEqual),
            (">=", Test::GreaterOrEqual),
            ("<", Test::Less),
            (">", Test::Greater),
            ("=", Test::Equal),
        ]
        .iter()
        .find_map(|(sign, test)| text.strip_prefix(sign).map(|rest| (*test, rest)))
        .unwrap_or((Test::Equal, text));
        let target = if rest.is_empty() {
            Target::Nothing
        } else if let Some(n) = number_in(rest) {
            Target::Number(n)
        } else if rest.eq_ignore_ascii_case("true") {
            Target::Bool(true)
        } else if rest.eq_ignore_ascii_case("false") {
            Target::Bool(false)
        } else if let Some(error) = CellError::parse(rest) {
            Target::Error(error)
        } else if matches!(test, Test::Equal | Test::Not) && rest.contains(['*', '?', '~']) {
            Target::Pattern(Pattern::new(rest))
        } else {
            Target::Text(rest.to_owned())
        };
        Criterion { test, target }
    }

    /// A condition of a database function's criteria range, `None` for a
    /// cell that asks for nothing. Text alone finds what begins with it
    /// there; `="=text"` finds the whole text.
    pub fn of_list(value: &Value) -> Option<Criterion> {
        match value {
            Value::Empty => None,
            Value::Text(text) if text.is_empty() => None,
            Value::Text(text) => {
                let read = Criterion::new(value);
                let plain = !text.starts_with(['=', '<', '>'])
                    && matches!(read.target, Target::Text(_) | Target::Pattern(_));
                Some(if plain {
                    Criterion {
                        test: Test::Equal,
                        target: Target::Pattern(Pattern::new(&format!("{text}*"))),
                    }
                } else {
                    read
                })
            }
            other => Some(Criterion::new(other)),
        }
    }

    /// The value cells have to hold, if there is just one.
    fn sought(&self) -> Option<Key> {
        if self.test != Test::Equal {
            return None;
        }
        Some(match &self.target {
            Target::Number(n) => Key::new(&Value::Number(*n)),
            Target::Text(text) => Key::new(&Value::Text(text.clone())),
            Target::Bool(b) => Key::Bool(*b),
            Target::Error(error) => Key::Error(*error),
            Target::Nothing | Target::Blank | Target::Pattern(_) => return None,
        })
    }

    pub fn matches(&self, value: &Value) -> bool {
        let same = match (&self.target, value) {
            (Target::Nothing, value) => value.is_empty(),
            (Target::Blank, value) => {
                value.is_empty() || matches!(value, Value::Text(text) if text.is_empty())
            }
            (Target::Number(n), Value::Number(x)) => {
                return self.test.holds(compare_numbers(*x, *n));
            }
            // Text that reads as the number counts as it, but only where
            // the two are to be equal or not.
            (Target::Number(n), Value::Text(text)) => {
                matches!(self.test, Test::Equal | Test::Not)
                    && number_in(text).is_some_and(|x| compare_numbers(x, *n).is_eq())
            }
            (Target::Bool(b), Value::Bool(x)) => return self.test.holds(x.cmp(b)),
            (Target::Error(e), Value::Error(x)) => e == x,
            (Target::Text(target), Value::Text(text)) => {
                return self.test.holds(compare_text(text, target));
            }
            (Target::Pattern(pattern), Value::Text(text)) => pattern.matches(text),
            _ => false,
        };
        match self.test {
            Test::Equal => same,
            Test::Not => !same,
            _ => false,
        }
    }
}

/// Text to find, with `*` for any characters, `?` for any one and `~`
/// before one of those meant as itself. Letters match in either case.
#[derive(Clone, Debug)]
pub(crate) struct Pattern(Vec<Part>);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Is(char),
    One,
    Any,
}

impl Pattern {
    pub fn new(text: &str) -> Pattern {
        let mut parts = Vec::new();
        let lower = text.to_lowercase();
        let mut chars = lower.chars().peekable();
        while let Some(c) = chars.next() {
            parts.push(match c {
                '~' if matches!(chars.peek(), Some('*' | '?' | '~')) => {
                    Part::Is(chars.next().unwrap_or('~'))
                }
                '*' => Part::Any,
                '?' => Part::One,
                c => Part::Is(c),
            });
        }
        Pattern(parts)
    }

    /// Whether all of `text` fits.
    pub fn matches(&self, text: &str) -> bool {
        let text: Vec<char> = text.to_lowercase().chars().collect();
        self.fits(&text)
    }

    fn fits(&self, text: &[char]) -> bool {
        let parts = &self.0;
        let (mut t, mut p) = (0, 0);
        // The last `*` and how much text it takes so far.
        let mut star: Option<(usize, usize)> = None;
        loop {
            if p == parts.len() && t == text.len() {
                return true;
            }
            let fits = match parts.get(p) {
                Some(Part::Any) => {
                    star = Some((p, t));
                    p += 1;
                    continue;
                }
                Some(Part::One) => t < text.len(),
                Some(Part::Is(c)) => text.get(t) == Some(c),
                None => false,
            };
            if fits {
                t += 1;
                p += 1;
            } else if let Some((at, taken)) = star
                && taken < text.len()
            {
                star = Some((at, taken + 1));
                p = at + 1;
                t = taken + 1;
            } else {
                return false;
            }
        }
    }
}

/// The places where conditions hold, counted from the top left of the
/// ranges they are on.
pub(crate) struct Places {
    pub rows: usize,
    pub cols: usize,
    pub at: Vec<(usize, usize)>,
    /// The rows and columns from the top left that were looked at one by
    /// one.
    held: (usize, usize),
    /// How many more places outside the cells in use hold, all of them
    /// empty.
    pub outside: usize,
}

/// The range a condition is on, as an array. Only references will do.
fn searched(calc: &mut Calc, val: &Val) -> Res<Arc<Array>> {
    match val {
        Val::V(Value::Error(error)) => Err(*error),
        Val::Area(..) => calc.array(val),
        _ => Err(CellError::Value),
    }
}

/// How many cells meet every one of the `(range, condition)` pairs.
pub(crate) fn count(calc: &mut Calc, pairs: &[Val]) -> Res<f64> {
    // More or less than a number: the numbers in order tell.
    if let [range, condition] = pairs {
        let criterion = calc.single(condition.clone());
        if let Criterion {
            test: test @ (Test::Less | Test::LessOrEqual | Test::Greater | Test::GreaterOrEqual),
            target: Target::Number(n),
        } = Criterion::new(&criterion)
            && let Some(ordered) = calc.in_order(range)
        {
            let numbers = &ordered.numbers;
            let less = numbers.partition_point(|x| compare_numbers(*x, n).is_lt());
            let not_more = numbers.partition_point(|x| compare_numbers(*x, n).is_le());
            return Ok(match test {
                Test::Less => less,
                Test::LessOrEqual => not_more,
                Test::Greater => numbers.len() - not_more,
                _ => numbers.len() - less,
            } as f64);
        }
    }
    places(calc, pairs).map(|places| (places.at.len() + places.outside) as f64)
}

/// The places where every one of the `(range, condition)` pairs holds.
/// `#VALUE!` unless the ranges are all of one size.
pub(crate) fn places(calc: &mut Calc, pairs: &[Val]) -> Res<Places> {
    if pairs.is_empty() || !pairs.len().is_multiple_of(2) {
        return Err(CellError::Value);
    }
    let mut tests = Vec::new();
    for pair in pairs.chunks(2) {
        let array = searched(calc, &pair[0])?;
        let criterion = calc.single(pair[1].clone());
        tests.push((array, Criterion::new(&criterion)));
    }
    let (rows, cols) = (tests[0].0.rows(), tests[0].0.cols());
    if tests
        .iter()
        .any(|(array, _)| (array.rows(), array.cols()) != (rows, cols))
    {
        return Err(CellError::Value);
    }
    // Places some range holds are looked at one by one; at the others all
    // are empty.
    let held_rows = tests.iter().map(|(a, _)| a.held().0).max().unwrap_or(0);
    let held_cols = tests.iter().map(|(a, _)| a.held().1).max().unwrap_or(0);
    let all_hold = |r: usize, c: usize| {
        let mut tests = tests.iter();
        tests.all(|(array, criterion)| criterion.matches(array.get(r, c)))
    };
    let mut at = Vec::new();
    // The condition that fewest cells meet, among those that ask for one
    // value and know where it is.
    let mut fewest: Option<(usize, Vec<u32>)> = None;
    for (array, criterion) in &tests {
        let Some(key) = criterion.sought() else {
            continue;
        };
        if let Some(places) = calc.again.places(array, &key)
            && fewest
                .as_ref()
                .is_none_or(|(_, few)| places.len() < few.len())
        {
            fewest = Some((array.held().1, places.to_vec()));
        }
    }
    if let Some((cols, places)) = fewest {
        let places = places.into_iter().map(|place| place as usize);
        let places = places.map(|place| (place / cols, place % cols));
        at.extend(places.filter(|(r, c)| all_hold(*r, *c)));
    } else {
        for r in 0..held_rows {
            for c in 0..held_cols {
                if all_hold(r, c) {
                    at.push((r, c));
                }
            }
        }
    }
    let empty = tests
        .iter()
        .all(|(_, criterion)| criterion.matches(&Value::Empty));
    Ok(Places {
        rows,
        cols,
        at,
        held: (held_rows, held_cols),
        outside: if empty {
            rows * cols - held_rows * held_cols
        } else {
            0
        },
    })
}

/// The numbers of `range` at some places. For SUMIF the range may be of
/// another size: it is then taken from its top left as far as needed.
pub(crate) fn numbers_at(
    calc: &mut Calc,
    range: &Val,
    places: &Places,
    any_size: bool,
) -> Res<Vec<f64>> {
    let range = match range {
        Val::V(Value::Error(error)) => return Err(*error),
        Val::Area(sheet, range) if any_size => {
            // As far as the sheet goes.
            let end = CellRef::new(
                (range.start.row + places.rows as u32 - 1).min(crate::MAX_ROWS - 1),
                (range.start.col + places.cols as u32 - 1).min(crate::MAX_COLS - 1),
            );
            Val::Area(
                *sheet,
                CellRange {
                    start: range.start,
                    end,
                },
            )
        }
        other => other.clone(),
    };
    let array = searched(calc, &range)?;
    if !any_size && (array.rows(), array.cols()) != (places.rows, places.cols) {
        return Err(CellError::Value);
    }
    let mut numbers = Vec::new();
    // Where the ranges with the conditions have nothing, on another sheet
    // perhaps, this one may.
    let (rows, cols) = array.held();
    let beyond = (0..if places.outside > 0 { rows } else { 0 })
        .flat_map(|r| (0..cols).map(move |c| (r, c)))
        .filter(|(r, c)| *r >= places.held.0 || *c >= places.held.1);
    for (r, c) in places.at.iter().copied().chain(beyond) {
        match array.get(r, c) {
            Value::Number(n) => numbers.push(*n),
            Value::Error(error) => return Err(*error),
            _ => {}
        }
    }
    Ok(numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holds(condition: &str, value: Value) -> bool {
        Criterion::new(&Value::Text(condition.into())).matches(&value)
    }

    fn t(text: &str) -> Value {
        Value::Text(text.into())
    }

    #[test]
    fn conditions_read_as_in_excel() {
        assert!(holds(">5", Value::Number(6.0)));
        assert!(!holds(">5", t("6")));
        assert!(holds("5", t("5")));
        assert!(holds("<>5", Value::Empty));
        assert!(holds("<>5", t("x")));
        assert!(holds("=", Value::Empty));
        assert!(!holds("=", t("")));
        assert!(holds("", t("")));
        assert!(holds("<>", t("")));
        assert!(holds("app*", t("Apple")));
        assert!(!holds("app", t("Apple")));
        assert!(holds("a~*", t("A*")));
        assert!(holds("<b", t("Apple")));
        assert!(!holds("<b", Value::Number(1.0)));
        assert!(holds("#N/A", Value::Error(CellError::Na)));
        assert!(holds("true", Value::Bool(true)));
    }

    #[test]
    fn patterns_fit_whole_texts() {
        let fits = |pattern: &str, text: &str| Pattern::new(pattern).matches(text);
        assert!(fits("a*", "Apple"));
        assert!(fits("?pple", "apple"));
        assert!(!fits("?pple", "pple"));
        assert!(fits("*", ""));
        assert!(fits("*b*", "abc"));
        assert!(fits("*a*a", "banana"));
        assert!(!fits("a?", "abc"));
    }
}
