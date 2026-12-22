//! Finding a value in a row or a column, as MATCH, VLOOKUP and XLOOKUP do.

use super::criteria::Pattern;
use crate::Value;
use crate::formula::value::{Array, compare, sort_order};
use std::cmp::Ordering;

/// One row or column of an array.
#[derive(Clone, Copy)]
pub(crate) struct Line<'a> {
    array: &'a Array,
    /// Along a row, or down a column.
    across: bool,
    at: usize,
}

impl<'a> Line<'a> {
    pub fn row(array: &'a Array, row: usize) -> Self {
        Line {
            array,
            across: true,
            at: row,
        }
    }

    pub fn column(array: &'a Array, col: usize) -> Self {
        Line {
            array,
            across: false,
            at: col,
        }
    }

    /// An array of one row or one column as a line, `None` for a grid.
    pub fn of(array: &'a Array) -> Option<Self> {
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

/// Whether two values are of a kind that Excel compares when it looks for
/// one among the other: numbers with numbers, text with text.
fn same_kind(a: &Value, b: &Value) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// Where a value equal to `needle` is first, as MATCH and VLOOKUP find an
/// exact one: text may have `*` and `?` in it.
pub(crate) fn find_exact(needle: &Value, line: Line) -> Option<usize> {
    match needle {
        Value::Text(text) if text.contains(['*', '?', '~']) => {
            let pattern = Pattern::new(text);
            line.first(
                false,
                |value| matches!(value, Value::Text(text) if pattern.matches(text)),
            )
        }
        // An empty cell looked for stands for 0.
        Value::Empty => find_exact(&Value::Number(0.0), line),
        _ => line.first(false, |value| {
            same_kind(value, needle) && compare(value, needle).is_eq()
        }),
    }
}

/// The last value not past `needle` in sorted data, by halving the data as
/// Excel does. `down` is for data sorted downwards. Values of another kind
/// are passed over.
pub(crate) fn find_sorted(needle: &Value, line: Line, down: bool) -> Option<usize> {
    let zero = Value::Number(0.0);
    let needle = if needle.is_empty() { &zero } else { needle };
    let past = if down {
        Ordering::Less
    } else {
        Ordering::Greater
    };
    let (mut low, mut high) = (0, line.held().min(line.len()));
    let mut found = None;
    while low < high {
        let middle = low + (high - low) / 2;
        // The nearest value of the same kind from the middle on.
        let Some(at) = (middle..high).find(|&i| same_kind(line.get(i), needle)) else {
            high = middle;
            continue;
        };
        if compare(line.get(at), needle) == past {
            high = middle;
        } else {
            found = Some(at);
            low = at + 1;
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

/// Where XLOOKUP and XMATCH find `needle`. `regex` tells whether text fits
/// the pattern, for [`Matching::Regex`].
pub(crate) fn find_new(
    needle: &Value,
    line: Line,
    matching: Matching,
    way: Way,
    regex: &dyn Fn(&str) -> bool,
) -> Option<usize> {
    let equal =
        |value: &Value| same_kind(value, needle) && sort_order(value, needle) == Ordering::Equal;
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
            _ => line.first(backwards, equal),
        },
        Matching::Regex => line.first(
            backwards,
            |value| matches!(value, Value::Text(text) if regex(text)),
        ),
        Matching::Exact | Matching::Smaller | Matching::Larger => {
            if let Way::Halving { down } = way {
                return halve(needle, line, matching, down);
            }
            if let Some(at) = line.first(backwards, equal) {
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
            let mut best: Option<usize> = None;
            let mut consider = |i: usize| {
                let value = line.get(i);
                if value.is_empty() || sort_order(value, needle) != side {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(values: &[f64]) -> Array {
        Array::column(values.iter().map(|n| Value::Number(*n)).collect()).unwrap()
    }

    #[test]
    fn halving_finds_the_last_not_past() {
        let up = numbers(&[1., 3., 3., 5.]);
        let line = Line::of(&up).unwrap();
        let find = |x: f64| find_sorted(&Value::Number(x), line, false);
        assert_eq!(find(0.), None);
        assert_eq!(find(3.), Some(2));
        assert_eq!(find(4.), Some(2));
        assert_eq!(find(9.), Some(3));
        let down = numbers(&[5., 3., 1.]);
        let line = Line::of(&down).unwrap();
        assert_eq!(find_sorted(&Value::Number(4.), line, true), Some(0));
        assert_eq!(find_sorted(&Value::Number(6.), line, true), None);
    }

    #[test]
    fn the_nearest_on_a_side_is_found_in_any_order() {
        let mixed = numbers(&[10., 30., 20.]);
        let line = Line::of(&mixed).unwrap();
        let find =
            |x: f64, matching, way| find_new(&Value::Number(x), line, matching, way, &|_| false);
        assert_eq!(find(25., Matching::Smaller, Way::Forwards), Some(2));
        assert_eq!(find(25., Matching::Larger, Way::Forwards), Some(1));
        assert_eq!(find(25., Matching::Exact, Way::Forwards), None);
        let up = numbers(&[10., 20., 30.]);
        let line = Line::of(&up).unwrap();
        let halving = Way::Halving { down: false };
        let find =
            |x: f64, matching| find_new(&Value::Number(x), line, matching, halving, &|_| false);
        assert_eq!(find(25., Matching::Smaller), Some(1));
        assert_eq!(find(25., Matching::Larger), Some(2));
        assert_eq!(find(20., Matching::Exact), Some(1));
        assert_eq!(find(5., Matching::Smaller), None);
    }
}
