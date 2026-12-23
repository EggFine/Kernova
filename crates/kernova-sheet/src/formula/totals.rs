//! What ranges come to, for the functions that want no more of them: SUM,
//! COUNT, MAX and their kin.
//!
//! Formulas filled down a column often add up the same cells or, as
//! `=SUM(A$1:A1)` does, those of the one above and a few more. So what a
//! range came to is kept while a recalculation lasts, and one that starts
//! where another did goes on from there.

use super::eval::Calc;
use super::value::Val;
use crate::{CellError, CellRange, CellRef, Value};

/// What the cells of a range come to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Total {
    /// Of the numbers, added in the order they are read.
    pub sum: f64,
    pub least: f64,
    pub greatest: f64,
    /// How many hold numbers, and how many anything.
    pub numbers: u64,
    pub filled: u64,
    /// The first error among them.
    pub error: Option<CellError>,
}

impl Total {
    const NOTHING: Total = Total {
        sum: 0.0,
        least: f64::INFINITY,
        greatest: f64::NEG_INFINITY,
        numbers: 0,
        filled: 0,
        error: None,
    };

    fn add(&mut self, value: &Value) {
        self.filled += 1;
        match value {
            Value::Number(n) => {
                self.sum += n;
                self.least = self.least.min(*n);
                self.greatest = self.greatest.max(*n);
                self.numbers += 1;
            }
            Value::Error(error) => {
                self.error.get_or_insert(*error);
            }
            _ => {}
        }
    }

    fn and(self, other: Total) -> Total {
        Total {
            sum: self.sum + other.sum,
            least: self.least.min(other.least),
            greatest: self.greatest.max(other.greatest),
            numbers: self.numbers + other.numbers,
            filled: self.filled + other.filled,
            error: self.error.or(other.error),
        }
    }
}

/// Where a range starts and which column it ends in, and the row up to
/// which it has been added up.
pub(crate) type Totals = crate::calc::hash::QuickMap<(u32, CellRef, u32), (u32, Total)>;

/// Ranges of fewer cells are as quick to read again.
const WORTH_KEEPING: u64 = 24;

impl Calc<'_> {
    /// What the arguments come to together, if all of them are ranges.
    pub(crate) fn totals(&mut self, vals: &[Val]) -> Option<Total> {
        if !vals.iter().all(|val| matches!(val, Val::Area(..))) {
            return None;
        }
        vals.iter()
            .map(|val| match val {
                Val::Area(sheet, range) => self.total(*sheet, *range),
                _ => Total::NOTHING,
            })
            .reduce(Total::and)
    }

    fn total(&mut self, sheet: usize, range: CellRange) -> Total {
        let mut total = Total::NOTHING;
        let cells = u64::from(range.rows()) * u64::from(range.cols());
        if cells < WORTH_KEEPING {
            self.read(sheet, range, &mut |_, value| total.add(value));
            return total;
        }
        let key = (sheet as u32, range.start, range.end.col);
        let mut rest = Some(range);
        if let Some(&(row, before)) = self.totals.get(&key)
            && row <= range.end.row
        {
            total = before;
            let start = CellRef::new(row + 1, range.start.col);
            rest = (row < range.end.row).then_some(CellRange { start, ..range });
        }
        if let Some(rest) = rest {
            let low = std::mem::replace(&mut self.low, u32::MAX);
            self.read(sheet, rest, &mut |_, value| total.add(value));
            // Only what is final is kept.
            if self.low == u32::MAX && !self.stopped() {
                self.totals.insert(key, (range.end.row, total));
            }
            self.low = self.low.min(low);
        }
        total
    }
}
