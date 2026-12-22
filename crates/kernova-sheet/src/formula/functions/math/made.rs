//! Numbers made from nothing: random ones and sequences.

use super::super::engineering::toolpak::num;
use crate::formula::eval::Calc;
use crate::formula::functions::Args;
use crate::formula::value::{Array, Res, Val, number, to_bool, to_number};
use crate::{CellError, MAX_COLS, MAX_ROWS, Value};

/// A number of RANDARRAY's or SEQUENCE's, or `default` if it is left out,
/// at the end or between commas.
fn given(args: &[Val], i: usize, default: f64) -> Res<f64> {
    match args.get(i) {
        Some(Val::V(value)) => to_number(value),
        _ => Ok(default),
    }
}

/// How many rows or columns to make: none is `#CALC!`, as Excel has no
/// empty arrays, and more than a sheet has is `#VALUE!`.
fn side(args: &[Val], i: usize, most: u32) -> Res<usize> {
    let n = given(args, i, 1.0)?.trunc();
    if n == 0.0 {
        return Err(CellError::Calc);
    }
    if !(1.0..=f64::from(most)).contains(&n) {
        return Err(CellError::Value);
    }
    Ok(n as usize)
}

pub(super) fn sequence(args: &[Val]) -> Res<Array> {
    let (rows, cols) = (side(args, 0, MAX_ROWS)?, side(args, 1, MAX_COLS)?);
    let (start, step) = (given(args, 2, 1.0)?, given(args, 3, 1.0)?);
    Array::build(rows, cols, |r, c| {
        number(start + (r * cols + c) as f64 * step)
    })
}

pub(super) fn rand_array(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    let (rows, cols) = (side(args, 0, MAX_ROWS)?, side(args, 1, MAX_COLS)?);
    let (least, most) = (given(args, 2, 0.0)?, given(args, 3, 1.0)?);
    let whole = match args.get(4) {
        Some(Val::V(value)) => to_bool(value)?,
        _ => false,
    };
    if least > most || whole && (least.fract() != 0.0 || most.fract() != 0.0) {
        return Err(CellError::Value);
    }
    Array::build(rows, cols, |_, _| {
        number(if whole {
            whole_between(calc, least, most)
        } else {
            least + calc.random() * (most - least)
        })
    })
}

/// One of the whole numbers from `least` to `most`, each as likely.
fn whole_between(calc: &mut Calc, least: f64, most: f64) -> f64 {
    let n = least + (calc.random() * (most - least + 1.0)).floor();
    // Rounding could go one too far with big numbers.
    n.min(most)
}

/// RANDBETWEEN. Bounds that are not whole are taken away from 0, both of
/// them: RANDBETWEEN(1.2,1.8) is always 2.
pub(super) fn rand_between(calc: &mut Calc, a: &Args) -> Res<Value> {
    let away = |x: f64| x.abs().ceil().copysign(x);
    let (least, most) = (away(num(a, 0)?), away(num(a, 1)?));
    if least > most {
        return Err(CellError::Num);
    }
    Ok(number(whole_between(calc, least, most)))
}
