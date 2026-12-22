//! 统计.

pub(super) mod averages;
pub(super) mod continuous;
pub(super) mod discrete;
pub(super) mod ets;
pub(super) mod linest;
pub(super) mod order;
pub(super) mod pairs;
pub(super) mod spread;
pub(super) mod testing;

use crate::formula::eval::Calc;
use crate::formula::value::{Res, Val, number, to_number};
use crate::{CellError, Value};

/// What `f` makes of the numbers of the arguments, taken as SUM takes them.
pub(super) fn of_numbers(calc: &mut Calc, args: &[Val], f: fn(&[f64]) -> Res<f64>) -> Val {
    Val::from(calc.numbers(args).and_then(|n| f(&n)).map(number))
}

/// What `f` makes of the arguments' values, text counting as 0 and TRUE
/// as 1.
fn of_all(calc: &mut Calc, args: &[Val], f: fn(&[f64]) -> Res<f64>) -> Val {
    Val::from(calc.numbers_a(args).and_then(|n| f(&n)).map(number))
}

/// The number a single argument holds.
fn single(val: &Val) -> Res<f64> {
    match val {
        Val::V(value) => to_number(value),
        _ => Ok(0.0),
    }
}

/// The mean, `#DIV/0!` of nothing.
pub(super) fn mean(numbers: &[f64]) -> Res<Value> {
    if numbers.is_empty() {
        return Err(CellError::Div0);
    }
    Ok(number(numbers.iter().sum::<f64>() / numbers.len() as f64))
}
