//! The arguments of a function that takes one value for each.

use crate::format::serial_to_date;
use crate::formula::value::{Res, to_bool, to_number, to_text};
use crate::{CellError, Value};

/// The arguments a function is called with, each one value. Reading one as
/// a number, text or a logical value converts it as Excel does, and gives
/// the argument's error if it holds one, so taking them in order with `?`
/// gives the first error of a call.
///
/// Excel tells an argument left out at the end (`LOG(8)`) from one left out
/// between or after commas (`LOG(8,)`). The first takes its default; the
/// second is 0, empty text or FALSE for most functions, and the default for
/// some. The `_or` readers do the first and the `opt_` readers the second.
pub(crate) struct Args<'a> {
    values: &'a [Value],
    /// A bit for each argument left out between commas.
    missing: u64,
}

impl<'a> Args<'a> {
    pub fn new(values: &'a [Value], missing: u64) -> Self {
        Args { values, missing }
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// The argument as it is; empty past the end.
    pub fn value(&self, i: usize) -> &'a Value {
        self.values.get(i).unwrap_or(&Value::Empty)
    }

    /// Whether the argument is there and not left out between commas.
    pub fn given(&self, i: usize) -> bool {
        i < self.values.len() && self.missing & (1 << i.min(63)) == 0
    }

    pub fn num(&self, i: usize) -> Res<f64> {
        to_number(self.value(i))
    }

    /// A number, or `default` for an argument past the end.
    pub fn num_or(&self, i: usize, default: f64) -> Res<f64> {
        if i < self.values.len() {
            self.num(i)
        } else {
            Ok(default)
        }
    }

    /// A number, or `None` for an argument left out either way.
    pub fn opt_num(&self, i: usize) -> Res<Option<f64>> {
        if self.given(i) {
            self.num(i).map(Some)
        } else {
            Ok(None)
        }
    }

    /// A number cut to a whole one, towards zero.
    pub fn int(&self, i: usize) -> Res<f64> {
        self.num(i).map(f64::trunc)
    }

    pub fn int_or(&self, i: usize, default: f64) -> Res<f64> {
        self.num_or(i, default).map(f64::trunc)
    }

    pub fn text(&self, i: usize) -> Res<String> {
        to_text(self.value(i))
    }

    pub fn text_or(&self, i: usize, default: &str) -> Res<String> {
        if i < self.values.len() {
            self.text(i)
        } else {
            Ok(default.to_owned())
        }
    }

    pub fn truth(&self, i: usize) -> Res<bool> {
        to_bool(self.value(i))
    }

    pub fn truth_or(&self, i: usize, default: bool) -> Res<bool> {
        if i < self.values.len() {
            self.truth(i)
        } else {
            Ok(default)
        }
    }

    /// A day as a serial number, its time of day dropped; `#NUM!` for one
    /// Excel's calendar does not have.
    pub fn day(&self, i: usize) -> Res<f64> {
        let serial = self.num(i)?.floor();
        serial_to_date(serial).map(|_| serial).ok_or(CellError::Num)
    }
}
