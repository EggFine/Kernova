//! What formulas ask for again and again. Filled down a column they often
//! ask the same of the same cells, or something else of the same cells each
//! time: how often each name comes in a list, or which place each number
//! has. So while a recalculation lasts, what a function gave for its
//! arguments is kept, and so are the numbers of a range in order and where
//! each of its values is.

use super::eval::Calc;
use super::functions::Func;
use super::functions::search::Key;
use super::text_value::number_in;
use super::value::{Array, Val};
use crate::calc::hash::QuickMap;
use crate::{CellError, CellRange, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// Ranges of fewer cells are as quick to go through again.
const WORTH_KEEPING: u64 = 64;

/// The functions that go through a range from start to end each time, and
/// give the same for the same cells wherever the formula is.
const FUNCTIONS: [&str; 48] = [
    "AVEDEV",
    "AVERAGEA",
    "AVERAGEIF",
    "AVERAGEIFS",
    "CORREL",
    "COUNTBLANK",
    "COUNTIF",
    "COUNTIFS",
    "COVAR",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "DEVSQ",
    "GEOMEAN",
    "HARMEAN",
    "INTERCEPT",
    "KURT",
    "LARGE",
    "MAXA",
    "MAXIFS",
    "MEDIAN",
    "MINA",
    "MINIFS",
    "MODE",
    "MODE.SNGL",
    "PEARSON",
    "PERCENTILE",
    "PERCENTILE.EXC",
    "PERCENTILE.INC",
    "QUARTILE",
    "QUARTILE.EXC",
    "QUARTILE.INC",
    "RSQ",
    "SKEW",
    "SLOPE",
    "SMALL",
    "STDEV",
    "STDEV.P",
    "STDEV.S",
    "STDEVP",
    "STEYX",
    "SUMIF",
    "SUMIFS",
    "SUMSQ",
    "TRIMMEAN",
    "VAR",
    "VAR.P",
    "VAR.S",
    "VARP",
];

/// Answers kept at most.
const MOST_ANSWERS: usize = 200_000;
/// Numbers and places kept at most.
const MOST_HELD: usize = 8_000_000;

/// One argument, exactly as it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Given {
    Area(usize, CellRange),
    Missing,
    Empty,
    Number(u64),
    Text(String),
    Bool(bool),
    Error(CellError),
}

/// A function, by where it is in memory, and what it was given.
pub(crate) type Question = (usize, Vec<Given>);

/// The numbers of a range from the least to the greatest.
#[derive(Debug, Default)]
pub(crate) struct InOrder {
    pub numbers: Vec<f64>,
    /// The first error in the range.
    pub error: Option<CellError>,
}

/// Where each value of an array is, row by row.
struct Places {
    /// Kept so that no other array takes its place in memory.
    _array: Arc<Array>,
    searches: u32,
    of: HashMap<Key, Vec<u32>>,
}

/// Searches of an array before its places are noted.
const SEARCHES: u32 = 3;

#[derive(Default)]
pub(crate) struct Again {
    answers: HashMap<Question, Value>,
    ordered: QuickMap<(usize, CellRange), Arc<InOrder>>,
    places: HashMap<usize, Places>,
    held: usize,
}

impl Again {
    /// Where an array holds a value, counted along its rows as far as it is
    /// held cell by cell. A text that reads as a number counts as that too,
    /// as the conditions of COUNTIF have it. `None` for an array that is
    /// not worth it.
    pub fn places(&mut self, array: &Arc<Array>, key: &Key) -> Option<&[u32]> {
        let count = array.held_values().len();
        // An array nothing else holds is gone after this search.
        if (count as u64) < WORTH_KEEPING || count > MOST_HELD || Arc::strong_count(array) < 2 {
            return None;
        }
        let known = Arc::as_ptr(array) as usize;
        if !self.places.contains_key(&known) {
            self.make_room(count);
        }
        let places = self.places.entry(known).or_insert_with(|| Places {
            _array: array.clone(),
            searches: 0,
            of: HashMap::new(),
        });
        places.searches = places.searches.saturating_add(1);
        if places.searches < SEARCHES {
            return None;
        }
        if places.searches == SEARCHES {
            for (value, place) in array.held_values().iter().zip(0u32..) {
                if value.is_empty() {
                    continue;
                }
                if let Value::Text(text) = value
                    && let Some(n) = number_in(text)
                {
                    let number = Key::new(&Value::Number(n));
                    places.of.entry(number).or_default().push(place);
                }
                places.of.entry(Key::new(value)).or_default().push(place);
            }
        }
        Some(places.of.get(key).map_or(&[], Vec::as_slice))
    }

    fn make_room(&mut self, count: usize) {
        if self.held + count > MOST_HELD {
            self.held = 0;
            self.ordered.clear();
            self.places.clear();
        }
        self.held += count;
    }

    pub fn clear(&mut self) {
        *self = Again::default();
    }
}

impl Calc<'_> {
    /// What a function is asked, if the answer is worth keeping.
    pub(crate) fn question(&self, func: &'static Func, vals: &[Val]) -> Option<Question> {
        let big = |val: &Val| match val {
            Val::Area(sheet, range) => {
                let range = self.clip(*sheet, *range);
                range.is_some_and(|range| range.len() >= WORTH_KEEPING)
            }
            _ => false,
        };
        if !vals.iter().any(big) || FUNCTIONS.binary_search(&func.name).is_err() {
            return None;
        }
        let given = vals.iter().map(|val| {
            Some(match val {
                Val::Area(sheet, range) => Given::Area(*sheet, *range),
                Val::Missing => Given::Missing,
                Val::V(Value::Empty) => Given::Empty,
                Val::V(Value::Number(n)) => Given::Number(n.to_bits()),
                Val::V(Value::Text(text)) => Given::Text(text.clone()),
                Val::V(Value::Bool(b)) => Given::Bool(*b),
                Val::V(Value::Error(error)) => Given::Error(*error),
                _ => return None,
            })
        });
        Some((
            std::ptr::from_ref(func) as usize,
            given.collect::<Option<_>>()?,
        ))
    }

    /// Answers a question with what was answered before, or with `f`.
    pub(crate) fn answer(&mut self, question: Question, f: impl FnOnce(&mut Self) -> Val) -> Val {
        if let Some(value) = self.again.answers.get(&question) {
            return Val::V(value.clone());
        }
        let low = std::mem::replace(&mut self.low, u32::MAX);
        let result = f(self);
        // Only what is final is kept.
        if self.low == u32::MAX
            && !self.stopped()
            && let Val::V(value) = &result
        {
            if self.again.answers.len() >= MOST_ANSWERS {
                self.again.answers.clear();
            }
            self.again.answers.insert(question, value.clone());
        }
        self.low = self.low.min(low);
        result
    }

    /// The numbers of a range in order; `None` if it is no range or too
    /// small to be worth keeping.
    pub(crate) fn in_order(&mut self, val: &Val) -> Option<Arc<InOrder>> {
        let Val::Area(sheet, range) = val else {
            return None;
        };
        let count = self.clip(*sheet, *range)?.len();
        if count < WORTH_KEEPING {
            return None;
        }
        let key = (*sheet, *range);
        if let Some(known) = self.again.ordered.get(&key) {
            return Some(known.clone());
        }
        let mut found = InOrder::default();
        let low = std::mem::replace(&mut self.low, u32::MAX);
        self.read(*sheet, *range, &mut |_, value| match value {
            Value::Number(n) => found.numbers.push(*n),
            Value::Error(error) => {
                found.error.get_or_insert(*error);
            }
            _ => {}
        });
        found.numbers.sort_unstable_by(f64::total_cmp);
        let found = Arc::new(found);
        if self.low == u32::MAX && !self.stopped() && found.numbers.len() <= MOST_HELD {
            self.again.make_room(found.numbers.len());
            self.again.ordered.insert(key, found.clone());
        }
        self.low = self.low.min(low);
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formula::functions::find;

    #[test]
    fn the_functions_are_there_and_in_order() {
        assert!(FUNCTIONS.is_sorted());
        for name in FUNCTIONS {
            assert!(find(name).is_some(), "{name}");
        }
    }
}
