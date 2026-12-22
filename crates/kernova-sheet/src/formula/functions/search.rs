//! Finding a value in a row or a column, as MATCH, VLOOKUP and XLOOKUP do.

use super::criteria::Pattern;
use crate::format::round15;
use crate::formula::value::{Array, Res, compare, folded, sort_order};
use crate::{CellError, Value};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

/// A value by which others are told to be the same: text whatever its
/// case, numbers by 15 digits, and an empty cell only like another.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Empty,
    Number(u64),
    Text(String),
    Bool(bool),
    Error(CellError),
}

impl Key {
    pub fn new(value: &Value) -> Key {
        match value {
            Value::Empty => Key::Empty,
            // Adding 0 makes one of the two zeros.
            Value::Number(n) => Key::Number((round15(*n) + 0.0).to_bits()),
            Value::Text(text) => Key::Text(folded(text).collect()),
            Value::Bool(b) => Key::Bool(*b),
            Value::Error(error) => Key::Error(*error),
        }
    }
}

/// Where each value of a line is first and last, for the lines that are
/// searched again and again, as by formulas filled down a column.
#[derive(Default)]
pub(crate) struct Indexes(HashMap<(usize, bool, usize), Index>);

struct Index {
    /// Kept so that no other array takes its place in memory.
    _array: Arc<Array>,
    searches: u32,
    places: HashMap<Key, (usize, usize)>,
}

/// Lines shorter than this are as quick to go through.
const WORTH_AN_INDEX: usize = 64;
/// Searches of a line before it gets an index.
const SEARCHES: u32 = 3;
/// Lines kept at a time.
const MOST_INDEXES: usize = 32;

impl Indexes {
    /// The first and the last place of a value among those a line holds
    /// one by one; `None` if there is no index for the line.
    fn places(&mut self, needle: &Value, line: Line) -> Option<Option<(usize, usize)>> {
        // An array nothing else holds is gone after this search.
        if line.held() < WORTH_AN_INDEX || Arc::strong_count(line.array) < 2 {
            return None;
        }
        let key = (Arc::as_ptr(line.array) as usize, line.across, line.at);
        if self.0.len() >= MOST_INDEXES && !self.0.contains_key(&key) {
            self.0.clear();
        }
        let index = self.0.entry(key).or_insert_with(|| Index {
            _array: line.array.clone(),
            searches: 0,
            places: HashMap::new(),
        });
        index.searches = index.searches.saturating_add(1);
        if index.searches < SEARCHES {
            return None;
        }
        if index.searches == SEARCHES {
            for i in 0..line.held() {
                let place = index.places.entry(Key::new(line.get(i)));
                place.or_insert((i, i)).1 = i;
            }
        }
        Some(index.places.get(&Key::new(needle)).copied())
    }
}

/// One row or column of an array.
#[derive(Clone, Copy)]
pub(crate) struct Line<'a> {
    array: &'a Arc<Array>,
    /// Along a row, or down a column.
    across: bool,
    at: usize,
}

impl<'a> Line<'a> {
    pub fn row(array: &'a Arc<Array>, row: usize) -> Self {
        Line {
            array,
            across: true,
            at: row,
        }
    }

    pub fn column(array: &'a Arc<Array>, col: usize) -> Self {
        Line {
            array,
            across: false,
            at: col,
        }
    }

    /// An array of one row or one column as a line, `None` for a grid.
    pub fn of(array: &'a Arc<Array>) -> Option<Self> {
        if array.cols() == 1 {
            Some(Line::column(array, 0))
        } else if array.rows() == 1 {
            Some(Line::row(array, 0))
        } else {
            None
        }
    }

    pub fn len(&self) -> usize {
        if self.across {
            self.array.cols()
        } else {
            self.array.rows()
        }
    }

    /// How many values from the start are kept one by one; the rest are
    /// all alike.
    fn held(&self) -> usize {
        let (rows, cols) = self.array.held();
        if self.across { cols } else { rows }
    }

    pub fn get(&self, i: usize) -> &'a Value {
        if self.across {
            self.array.get(self.at, i)
        } else {
            self.array.get(i, self.at)
        }
    }

    /// The first value `f` takes, from the front or from the back.
    fn first(&self, backwards: bool, f: impl Fn(&Value) -> bool) -> Option<usize> {
        let held = self.held();
        let rest = held < self.len() && f(self.get(held));
        if backwards {
            if rest {
                return Some(self.len() - 1);
            }
            (0..held).rev().find(|&i| f(self.get(i)))
        } else {
            (0..held).find(|&i| f(self.get(i))).or(rest.then_some(held))
        }
    }
}

/// The first value of a line that is the same as `needle`, or the last.
fn find_same(indexes: &mut Indexes, needle: &Value, line: Line, backwards: bool) -> Option<usize> {
    let same = |value: &Value| same_kind(value, needle) && sort_order(value, needle).is_eq();
    let Some(places) = indexes.places(needle, line) else {
        return line.first(backwards, same);
    };
    let held = line.held();
    let past = held < line.len() && same(line.get(held));
    match (places, backwards) {
        (_, true) if past => Some(line.len() - 1),
        (Some((_, last)), true) => Some(last),
        (Some((first, _)), false) => Some(first),
        (None, _) => past.then_some(held),
    }
}

/// Whether two values are of a kind that Excel compares when it looks for
/// one among the other: numbers with numbers, text with text.
fn same_kind(a: &Value, b: &Value) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// Where a value equal to `needle` is first, as MATCH and VLOOKUP find an
/// exact one: text may have `*` and `?` in it.
pub(crate) fn find_exact(indexes: &mut Indexes, needle: &Value, line: Line) -> Option<usize> {
    match needle {
        Value::Text(text) if text.contains(['*', '?', '~']) => {
            let pattern = Pattern::new(text);
            line.first(
                false,
                |value| matches!(value, Value::Text(text) if pattern.matches(text)),
            )
        }
        // An empty cell looked for stands for 0.
        Value::Empty => find_same(indexes, &Value::Number(0.0), line, false),
        _ => find_same(indexes, needle, line, false),
    }
}

/// The last value not above `needle` in data sorted upwards, by halving the
/// data as Excel does. Values of another kind are passed over.
pub(crate) fn find_sorted(needle: &Value, line: Line) -> Option<usize> {
    let zero = Value::Number(0.0);
    let needle = if needle.is_empty() { &zero } else { needle };
    let (mut low, mut high) = (0, line.held().min(line.len()));
    let mut found = None;
    while low < high {
        let middle = low + (high - low) / 2;
        // The nearest value of the same kind from the middle on.
        let Some(at) = (middle..high).find(|&i| same_kind(line.get(i), needle)) else {
            high = middle;
            continue;
        };
        if compare(line.get(at), needle).is_gt() {
            high = middle;
        } else {
            found = Some(at);
            low = at + 1;
        }
    }
    found
}

/// The last value not below `needle` in data sorted downwards, or the first
/// equal to it. Excel goes from the front here and stops at the first value
/// that is below, so data sorted upwards has none.
pub(crate) fn find_sorted_down(needle: &Value, line: Line) -> Option<usize> {
    let zero = Value::Number(0.0);
    let needle = if needle.is_empty() { &zero } else { needle };
    let mut found = None;
    for i in 0..line.held().min(line.len()) {
        let value = line.get(i);
        if !same_kind(value, needle) {
            continue;
        }
        match compare(value, needle) {
            Ordering::Less => break,
            Ordering::Equal => return Some(i),
            Ordering::Greater => found = Some(i),
        }
    }
    found
}

/// How XLOOKUP and XMATCH match.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Matching {
    Exact,
    /// Exact, or else the next smaller.
    Smaller,
    /// Exact, or else the next larger.
    Larger,
    Wildcard,
    Regex,
}

/// Which way XLOOKUP and XMATCH go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Way {
    Forwards,
    Backwards,
    /// By halving data sorted upwards or downwards.
    Halving {
        down: bool,
    },
}

/// Whether text fits a regular expression.
pub(crate) type Fits = Box<dyn Fn(&str) -> bool>;

/// A regular expression made ready, for [`Matching::Regex`].
///
/// The engine is that of the REGEX functions, which the text functions
/// have yet to bring; until then every pattern is `#VALUE!`, as one that
/// cannot be read is in Excel.
pub(crate) fn regex(_pattern: &str) -> Res<Fits> {
    Err(CellError::Value)
}

/// Where XLOOKUP and XMATCH find `needle`. `regex` tells whether text fits
/// the pattern, for [`Matching::Regex`].
pub(crate) fn find_new(
    indexes: &mut Indexes,
    needle: &Value,
    line: Line,
    matching: Matching,
    way: Way,
    regex: &dyn Fn(&str) -> bool,
) -> Option<usize> {
    let backwards = way == Way::Backwards;
    match matching {
        Matching::Wildcard => match needle {
            Value::Text(text) => {
                let pattern = Pattern::new(text);
                line.first(
                    backwards,
                    |value| matches!(value, Value::Text(text) if pattern.matches(text)),
                )
            }
            _ => find_same(indexes, needle, line, backwards),
        },
        Matching::Regex => line.first(
            backwards,
            |value| matches!(value, Value::Text(text) if regex(text)),
        ),
        Matching::Exact | Matching::Smaller | Matching::Larger => {
            if let Way::Halving { down } = way {
                return halve(needle, line, matching, down);
            }
            if let Some(at) = find_same(indexes, needle, line, backwards) {
                return Some(at);
            }
            if matching == Matching::Exact {
                return None;
            }
            let side = if matching == Matching::Smaller {
                Ordering::Less
            } else {
                Ordering::Greater
            };
            // The nearest on that side; of several alike, the first met.
            // Errors are near to nothing.
            let mut best: Option<usize> = None;
            let mut consider = |i: usize| {
                let value = line.get(i);
                if is_nothing(value) || sort_order(value, needle) != side {
                    return;
                }
                if best.is_none_or(|best| sort_order(line.get(best), value) == side) {
                    best = Some(i);
                }
            };
            let held = line.held();
            if backwards {
                (0..held).rev().for_each(&mut consider);
            } else {
                (0..held).for_each(&mut consider);
            }
            best
        }
    }
}

fn halve(needle: &Value, line: Line, matching: Matching, down: bool) -> Option<usize> {
    // The first place whose value is not before `needle` in the data's
    // order.
    let (mut low, mut high) = (0, line.held().min(line.len()));
    // Empty cells below the data are no part of it.
    while high > 0 && line.get(high - 1).is_empty() {
        high -= 1;
    }
    let before = if down {
        Ordering::Greater
    } else {
        Ordering::Less
    };
    let end = high;
    while low < high {
        let middle = low + (high - low) / 2;
        if sort_order(line.get(middle), needle) == before {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    if low < end && sort_order(line.get(low), needle) == Ordering::Equal {
        return Some(low);
    }
    let after = (low < end).then_some(low);
    let ahead = low.checked_sub(1);
    match (matching, down) {
        (Matching::Smaller, false) | (Matching::Larger, true) => ahead,
        (Matching::Larger, false) | (Matching::Smaller, true) => after,
        _ => None,
    }
    .filter(|&at| !is_nothing(line.get(at)))
}

/// Whether a value is never the next one to another.
fn is_nothing(value: &Value) -> bool {
    matches!(value, Value::Empty | Value::Error(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(values: &[f64]) -> Arc<Array> {
        Arc::new(Array::column(values.iter().map(|n| Value::Number(*n)).collect()).unwrap())
    }

    #[test]
    fn halving_finds_the_last_not_past() {
        let up = numbers(&[1., 3., 3., 5.]);
        let line = Line::of(&up).unwrap();
        let find = |x: f64| find_sorted(&Value::Number(x), line);
        assert_eq!(find(0.), None);
        assert_eq!(find(3.), Some(2));
        assert_eq!(find(4.), Some(2));
        assert_eq!(find(9.), Some(3));
        let down = numbers(&[5., 3., 3., 1.]);
        let line = Line::of(&down).unwrap();
        let find = |x: f64| find_sorted_down(&Value::Number(x), line);
        assert_eq!(find(4.), Some(0));
        assert_eq!(find(3.), Some(1));
        assert_eq!(find(0.), Some(3));
        assert_eq!(find(6.), None);
    }

    #[test]
    fn the_nearest_on_a_side_is_found_in_any_order() {
        let mixed = numbers(&[10., 30., 20.]);
        let line = Line::of(&mixed).unwrap();
        let mut indexes = Indexes::default();
        let mut find = |x: f64, matching, way| {
            find_new(
                &mut indexes,
                &Value::Number(x),
                line,
                matching,
                way,
                &|_| false,
            )
        };
        assert_eq!(find(25., Matching::Smaller, Way::Forwards), Some(2));
        assert_eq!(find(25., Matching::Larger, Way::Forwards), Some(1));
        assert_eq!(find(25., Matching::Exact, Way::Forwards), None);
        let up = numbers(&[10., 20., 30.]);
        let line = Line::of(&up).unwrap();
        let halving = Way::Halving { down: false };
        let mut find = |x: f64, matching| {
            find_new(
                &mut indexes,
                &Value::Number(x),
                line,
                matching,
                halving,
                &|_| false,
            )
        };
        assert_eq!(find(25., Matching::Smaller), Some(1));
        assert_eq!(find(25., Matching::Larger), Some(2));
        assert_eq!(find(20., Matching::Exact), Some(1));
        assert_eq!(find(5., Matching::Smaller), None);
    }

    #[test]
    fn an_index_finds_the_same_places() {
        let values = (0..200).map(|i| match i % 7 {
            0 => Value::Text(format!("K{}", i % 40)),
            1 => Value::Empty,
            2 => Value::Bool(i % 2 == 0),
            _ => Value::Number(f64::from(i % 13)),
        });
        let array = Arc::new(Array::with_rest(
            (500, 1),
            (200, 1),
            values.collect(),
            Value::Number(99.0),
        ));
        let line = Line::of(&array).unwrap();
        let needles = [
            Value::Text("k7".into()),
            Value::Text("none".into()),
            Value::Bool(true),
            Value::Number(5.0),
            Value::Number(99.0),
            Value::Number(-1.0),
        ];
        let kept = array.clone();
        let mut indexes = Indexes::default();
        for _ in 0..SEARCHES {
            for needle in &needles {
                for backwards in [false, true] {
                    let slow = find_same(&mut Indexes::default(), needle, line, backwards);
                    let quick = find_same(&mut indexes, needle, line, backwards);
                    assert_eq!(slow, quick, "{needle:?}");
                }
            }
        }
        assert!(!indexes.0.is_empty() && kept.len() == 500);
    }
}
