//! BITAND and its kin, on whole numbers of up to 48 bits.

use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};

/// 2^48 − 1, the greatest number they take.
const MOST: f64 = 281_474_976_710_655.0;

fn bits(a: &Args, i: usize) -> Res<u64> {
    let n = a.num(i)?;
    if n.fract() != 0.0 || !(0.0..=MOST).contains(&n) {
        return Err(CellError::Num);
    }
    Ok(n as u64)
}

pub(super) fn with(a: &Args, f: fn(u64, u64) -> u64) -> Res<Value> {
    let (x, y) = (bits(a, 0)?, bits(a, 1)?);
    Ok(Value::Number(f(x, y) as f64))
}

/// Shifts to the left by the second argument times `sign`.
pub(super) fn shift(a: &Args, sign: f64) -> Res<Value> {
    let n = bits(a, 0)?;
    let by = a.int(1)? * sign;
    if by.abs() > 53.0 {
        return Err(CellError::Num);
    }
    let by = by as i32;
    let result = if by >= 0 {
        // At most 101 bits.
        (u128::from(n) << by) as f64
    } else {
        (n >> -by) as f64
    };
    if result > MOST {
        return Err(CellError::Num);
    }
    Ok(Value::Number(result))
}
