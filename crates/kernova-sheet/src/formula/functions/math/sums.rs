//! Sums of cells that meet conditions, of products, of squares and of
//! powers.

use super::super::criteria::{numbers_at, places};
use super::super::engineering::toolpak;
use crate::formula::eval::Calc;
use crate::formula::functions::Args;
use crate::formula::value::{Array, Res, Val, number, zip_arrays};
use crate::{CellError, Value};

/// The numbers SUMIF and AVERAGEIF work on.
pub(in crate::formula::functions) fn sum_if(calc: &mut Calc, args: &[Val]) -> Res<Vec<f64>> {
    let places = places(calc, &args[..2])?;
    let range = match args.get(2) {
        None | Some(Val::Missing) => &args[0],
        Some(range) => range,
    };
    numbers_at(calc, range, &places, true)
}

/// The numbers SUMIFS and AVERAGEIFS work on.
pub(in crate::formula::functions) fn sum_ifs(calc: &mut Calc, args: &[Val]) -> Res<Vec<f64>> {
    let places = places(calc, &args[1..])?;
    numbers_at(calc, &args[0], &places, false)
}

pub(super) fn sum_product(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let mut arrays = Vec::new();
    for arg in args {
        arrays.push(calc.array(arg)?);
    }
    let size = (arrays[0].rows(), arrays[0].cols());
    if arrays.iter().any(|a| (a.rows(), a.cols()) != size) {
        return Err(CellError::Value);
    }
    let borrowed: Vec<&Array> = arrays.iter().map(|array| &**array).collect();
    let products = zip_arrays(&borrowed, |values| {
        let mut product = 1.0;
        for value in values {
            match value {
                Value::Number(n) => product *= n,
                Value::Error(error) => return Value::Error(*error),
                _ => product = 0.0,
            }
        }
        number(product)
    })?;
    let mut sum = 0.0;
    for value in products.held_values() {
        match value {
            Value::Number(n) => sum += n,
            Value::Error(error) => return Err(*error),
            _ => {}
        }
    }
    if let Value::Number(n) = products.rest() {
        sum += n * products.rest_count() as f64;
    }
    Ok(number(sum))
}

/// SUMX2MY2 and its kin: `f` of each pair of numbers, added up.
pub(super) fn of_pairs(calc: &mut Calc, args: &[Val], f: fn(f64, f64) -> f64) -> Val {
    let result = calc.pairs(&args[0], &args[1]).map(|(xs, ys)| {
        let sum: f64 = xs.iter().zip(&ys).map(|(x, y)| f(*x, *y)).sum();
        number(sum)
    });
    Val::from(result)
}

/// PERCENTOF.
pub(super) fn share(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let part: f64 = calc.numbers(&args[..1])?.iter().sum();
    let whole: f64 = calc.numbers(&args[1..])?.iter().sum();
    if whole == 0.0 {
        return Err(CellError::Div0);
    }
    Ok(number(part / whole))
}

/// SERIESSUM: the coefficients are gone through row by row, an empty cell
/// counting as 0.
pub(super) fn series(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let mut given = [0.0; 3];
    for (i, arg) in args[..3].iter().enumerate() {
        let missing = arg.is_missing();
        let value = [calc.single(arg.clone())];
        given[i] = toolpak::num(&Args::new(&value, u64::from(missing)), 0)?;
    }
    let [x, first, step] = given;
    let coefficients = calc.array(&args[3])?;
    let (rows, cols) = coefficients.held();
    let mut sum = 0.0;
    for r in 0..rows {
        for c in 0..cols {
            let coefficient = match coefficients.get(r, c) {
                Value::Number(n) => *n,
                Value::Empty => continue,
                Value::Error(error) => return Err(*error),
                _ => return Err(CellError::Value),
            };
            let place = r * coefficients.cols() + c;
            let power = first + place as f64 * step;
            if x == 0.0 && power <= 0.0 {
                return Err(CellError::Num);
            }
            sum += coefficient * libm::pow(x, power);
        }
    }
    Ok(number(sum))
}
