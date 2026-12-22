//! Angles, exponents and logarithms. `libm` works them out, so that a
//! sheet gives the same digits on every system.

use crate::formula::functions::Args;
use crate::formula::value::{Res, number};
use crate::{CellError, Value};
use std::f64::consts::PI;

/// Excel gives `#NUM!` for angles from 2^27 on.
const TOO_FAR: f64 = 134_217_728.0;

/// A function of an angle. Where it has no value at 0 that is `#DIV/0!`.
pub(super) fn angle(a: &Args, f: fn(f64) -> f64) -> Res<Value> {
    let x = a.num(0)?;
    if x.abs() >= TOO_FAR {
        return Err(CellError::Num);
    }
    let result = f(x);
    if result.is_infinite() && x == 0.0 {
        return Err(CellError::Div0);
    }
    Ok(number(result))
}

/// Any other function of one number; what is not a number is `#NUM!`.
pub(super) fn of(a: &Args, f: fn(f64) -> f64) -> Res<Value> {
    Ok(number(f(a.num(0)?)))
}

pub(super) fn cot(x: f64) -> f64 {
    let (sin, cos) = libm::sincos(x);
    cos / sin
}

pub(super) fn coth(x: f64) -> f64 {
    1.0 / libm::tanh(x)
}

pub(super) fn csc(x: f64) -> f64 {
    1.0 / libm::sin(x)
}

pub(super) fn csch(x: f64) -> f64 {
    1.0 / libm::sinh(x)
}

pub(super) fn sec(x: f64) -> f64 {
    1.0 / libm::cos(x)
}

pub(super) fn sech(x: f64) -> f64 {
    1.0 / libm::cosh(x)
}

/// From 0 to π, as Excel has it, and not from −π/2 to π/2.
pub(super) fn acot(x: f64) -> f64 {
    libm::atan2(1.0, x)
}

pub(super) fn acoth(x: f64) -> f64 {
    if x.abs() <= 1.0 {
        return f64::NAN;
    }
    libm::copysign(0.5 * libm::log1p(2.0 / (x.abs() - 1.0)), x)
}

pub(super) fn atanh(x: f64) -> f64 {
    if x.abs() >= 1.0 {
        f64::NAN
    } else {
        libm::atanh(x)
    }
}

pub(super) fn atan2(a: &Args) -> Res<Value> {
    let (x, y) = (a.num(0)?, a.num(1)?);
    if x == 0.0 && y == 0.0 {
        return Err(CellError::Div0);
    }
    Ok(number(libm::atan2(y, x)))
}

pub(super) fn sqrt_pi(x: f64) -> f64 {
    libm::sqrt(x * PI)
}

/// A logarithm; there is none of 0 and less.
fn positive(x: f64) -> Res<f64> {
    if x > 0.0 { Ok(x) } else { Err(CellError::Num) }
}

pub(super) fn ln(a: &Args) -> Res<Value> {
    Ok(number(libm::log(positive(a.num(0)?)?)))
}

pub(super) fn log10(a: &Args) -> Res<Value> {
    Ok(number(whole_power(positive(a.num(0)?)?, 10.0)))
}

pub(super) fn log(a: &Args) -> Res<Value> {
    let (x, base) = (a.num(0)?, a.num_or(1, 10.0)?);
    let (x, base) = (positive(x)?, positive(base)?);
    if base == 1.0 {
        return Err(CellError::Div0);
    }
    Ok(number(whole_power(x, base)))
}

/// The logarithm of `x`, and exactly so if `x` is a whole power of the
/// base: ln 125 / ln 5 is a little more than 3.
fn whole_power(x: f64, base: f64) -> f64 {
    let about = if base == 10.0 {
        libm::log10(x)
    } else if base == 2.0 {
        libm::log2(x)
    } else {
        libm::log(x) / libm::log(base)
    };
    let whole = about.round();
    if whole != about && (about - whole).abs() < 1e-9 && libm::pow(base, whole) == x {
        whole
    } else {
        about
    }
}
