//! ROUND and its kin, to decimal places and to multiples; and the whole
//! and the rest of a division.
//!
//! Excel rounds a number by the 15 digits it shows, not by the binary
//! fraction it is kept as: 1.005 is a little less than that in binary, and
//! `ROUND(1.005,2)` is 1.01 all the same.

use super::super::engineering::toolpak;
use crate::format::round15;
use crate::formula::functions::Args;
use crate::formula::value::{Res, number};
use crate::{CellError, Value};

/// Where a number between two goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Way {
    /// To the nearer; from the middle, away from 0.
    Nearest,
    /// Away from 0.
    Up,
    /// Towards 0.
    Down,
}

/// How many digits a number is taken by.
const DIGITS: i64 = 15;

/// `x` rounded at `places` after the point, or before it if negative.
pub(super) fn round(x: f64, places: f64, way: Way) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    // No number has a digit at 400 places either way.
    let places = places.trunc().clamp(-400.0, 400.0) as i64;
    // x is ±digits × 10^last, of 15 digits.
    let text = format!("{:.14e}", x.abs());
    let Some((mantissa, exponent)) = text.split_once('e') else {
        return x;
    };
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let (Ok(digits), Ok(exponent)) = (digits.parse::<u64>(), exponent.parse::<i64>()) else {
        return x;
    };
    let last = exponent - (DIGITS - 1);
    // How many of the digits go.
    let gone = -places - last;
    if gone < 0 {
        return x;
    }
    // More than 15 leave nothing before them.
    let unit = 10u64.pow(gone.min(DIGITS + 1) as u32);
    let (kept, rest) = (digits / unit, digits % unit);
    let kept = kept
        + u64::from(match way {
            Way::Nearest => rest * 2 >= unit,
            Way::Up => rest > 0,
            Way::Down => false,
        });
    // Reading decimal digits gives the nearest f64 there is.
    let result: f64 = format!("{kept}e{}", -places).parse().unwrap_or(x);
    result.copysign(x)
}

pub(super) fn at(a: &Args, way: Way) -> Res<Value> {
    Ok(number(round(a.num(0)?, a.num(1)?, way)))
}

pub(super) fn trunc(a: &Args) -> Res<Value> {
    Ok(number(round(a.num(0)?, a.num_or(1, 0.0)?, Way::Down)))
}

/// The number itself, or the whole number its first 15 digits make.
fn settle(x: f64) -> f64 {
    let whole = x.round();
    if whole != x && round15(x) == whole {
        whole
    } else {
        x
    }
}

/// A multiple of `unit`, written as short as it can be: 71 times 0.1 is
/// 7.1 and not 7.1000000000000005.
fn multiple(times: f64, unit: f64) -> f64 {
    let exact = times * unit;
    let short = round15(exact);
    if (short - exact).abs() <= exact.abs() * f64::EPSILON {
        short
    } else {
        exact
    }
}

/// `x` taken to a multiple of `unit` by `f`.
fn to_multiple(x: f64, unit: f64, f: fn(f64) -> f64) -> Value {
    if unit == 0.0 {
        return Value::Number(0.0);
    }
    let times = f(settle(x / unit));
    if !times.is_finite() {
        // So many units that each is nothing to it.
        return number(x);
    }
    number(multiple(times, unit))
}

/// CEILING: away from 0 for two numbers of one sign, up for a negative
/// number and a positive unit.
pub(super) fn ceiling(a: &Args) -> Res<Value> {
    let (x, unit) = (a.num(0)?, a.num(1)?);
    if x > 0.0 && unit < 0.0 {
        return Err(CellError::Num);
    }
    Ok(to_multiple(x, unit, f64::ceil))
}

pub(super) fn floor(a: &Args) -> Res<Value> {
    let (x, unit) = (a.num(0)?, a.num(1)?);
    if x > 0.0 && unit < 0.0 {
        return Err(CellError::Num);
    }
    if unit == 0.0 && x != 0.0 {
        return Err(CellError::Div0);
    }
    Ok(to_multiple(x, unit, f64::floor))
}

/// CEILING.PRECISE and FLOOR.PRECISE: the sign of the unit is of no
/// matter.
pub(super) fn precise(a: &Args, f: fn(f64) -> f64) -> Res<Value> {
    let (x, unit) = (a.num(0)?, a.num_or(1, 1.0)?);
    Ok(to_multiple(x, unit.abs(), f))
}

/// CEILING.MATH and FLOOR.MATH: negative numbers go the other way, `back`,
/// if the third argument is not 0.
pub(super) fn math(a: &Args, f: fn(f64) -> f64, back: fn(f64) -> f64) -> Res<Value> {
    let x = a.num(0)?;
    let unit = a.opt_num(1)?.unwrap_or(1.0);
    let mode = a.num_or(2, 0.0)?;
    let f = if x < 0.0 && mode != 0.0 { back } else { f };
    Ok(to_multiple(x, unit.abs(), f))
}

/// MROUND. The quotient is taken as it comes in binary, for that is what
/// Excel does: MROUND(6.05,0.1) is 6 and MROUND(7.05,0.1) is 7.1.
pub(super) fn mround(a: &Args) -> Res<Value> {
    let (x, unit) = (toolpak::num(a, 0)?, toolpak::num(a, 1)?);
    if x == 0.0 || unit == 0.0 {
        return Ok(Value::Number(0.0));
    }
    if (x > 0.0) != (unit > 0.0) {
        return Err(CellError::Num);
    }
    let times = (x / unit).round();
    if !times.is_finite() {
        return Ok(number(x));
    }
    Ok(number(multiple(times, unit)))
}

/// The next even number away from 0, or with `odd` the next odd one.
pub(super) fn even(a: &Args, odd: bool) -> Res<Value> {
    let x = a.num(0)?;
    let extra = f64::from(u8::from(odd));
    let half = (round15(x).abs() - extra) / 2.0;
    let size = half.ceil().max(0.0) * 2.0 + extra;
    // From 2^53 on every number is even.
    let size = if x.abs() >= 9e15 { x.abs() } else { size };
    Ok(number(if x < 0.0 { -size } else { size }))
}

/// The least number of times MOD refuses the divisor goes into the number.
/// Excel before 2010 stopped at 2^27.
const MOST_TIMES: f64 = 1_125_900_000_000.0;

pub(super) fn modulo(a: &Args) -> Res<Value> {
    let (x, y) = (a.num(0)?, a.num(1)?);
    if y == 0.0 {
        return Err(CellError::Div0);
    }
    let times = x / y;
    if times.abs() >= MOST_TIMES {
        return Err(CellError::Num);
    }
    if x.fract() == 0.0 && y.fract() == 0.0 {
        // Exactly: a big quotient could be rounded up to the next number.
        let rest = x % y;
        let other_side = rest != 0.0 && (rest < 0.0) != (y < 0.0);
        return Ok(number(if other_side { rest + y } else { rest }));
    }
    Ok(number(x - y * times.floor()))
}

pub(super) fn quotient(a: &Args) -> Res<Value> {
    let (x, y) = (toolpak::num(a, 0)?, toolpak::num(a, 1)?);
    if y == 0.0 {
        return Err(CellError::Div0);
    }
    Ok(number((x / y).trunc()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_far_away_change_nothing_and_near_ones_do() {
        let nearest = |x, places| round(x, places, Way::Nearest);
        assert_eq!(nearest(1.0 / 3.0, 16.0), 1.0 / 3.0);
        assert_eq!(nearest(1.0 / 3.0, 15.0), 0.333333333333333);
        assert_eq!(nearest(1.2345e-15, 17.0), 1.23e-15);
        assert_eq!(nearest(1.5e20, -20.0), 2e20);
        assert_eq!(nearest(4.9e19, -20.0), 0.0);
        assert_eq!(nearest(9007199254740992.0, 0.0), 9007199254740992.0);
        assert_eq!(round(-0.001, 0.0, Way::Up), -1.0);
        assert_eq!(round(123.0, -20.0, Way::Up), 1e20);
        assert_eq!(round(2.3, 1.0, Way::Down), 2.3);
        assert_eq!(round(f64::MAX, -308.0, Way::Up), f64::INFINITY);
    }
}
