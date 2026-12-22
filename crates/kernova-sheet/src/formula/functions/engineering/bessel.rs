//! The Bessel functions of whole order. J and Y are `libm`'s; I and K are
//! worked out here, to about 14 digits. Excel's own are good for only some
//! seven: its `BESSELJ(1.9,2)` is 0.329925829, the true value 0.329925728.

use super::toolpak;
use crate::formula::functions::Args;
use crate::formula::value::{Res, number};
use crate::{CellError, Value};
use std::f64::consts::{LN_2, PI};

/// Orders above this are not worked out one by one.
const MOST_ORDER: f64 = 100_000.0;

/// The low part of ln 2: with [`LN_2`] it is good for 107 bits.
const LN_2_LOW: f64 = 2.319_046_813_846_299_6e-17;

/// A number times a power of two, for steps that go past what an `f64`
/// holds on the way to a result that does not.
#[derive(Clone, Copy)]
struct Scaled {
    m: f64,
    e: f64,
}

/// 2^500, where a [`Scaled`] is brought back.
const BIG: f64 = 3.273_390_607_896_142e150;

impl Scaled {
    fn new(m: f64) -> Scaled {
        Scaled { m, e: 0.0 }
    }

    /// e^x.
    fn exp(x: f64) -> Scaled {
        let e = (x / LN_2).round();
        // The rest of x after e times ln 2, exactly but for the last step.
        let rest = (-e).mul_add(LN_2, x) - e * LN_2_LOW;
        Scaled {
            m: libm::exp(rest),
            e,
        }
    }

    fn times(self, x: f64) -> Scaled {
        let m = self.m * x;
        if m == 0.0 {
            return Scaled::new(0.0);
        }
        if m.abs() > BIG {
            Scaled {
                m: m / BIG,
                e: self.e + 500.0,
            }
        } else if m.abs() < 1.0 / BIG {
            Scaled {
                m: m * BIG,
                e: self.e - 500.0,
            }
        } else {
            Scaled { m, e: self.e }
        }
    }

    fn value(self) -> f64 {
        libm::scalbn(self.m, self.e.clamp(-5000.0, 5000.0) as i32)
    }
}

/// The logarithm of I or 1/K of order `n` at `x`, to within a few units:
/// enough to know which results no number can hold. From the uniform
/// expansion for large orders, DLMF 10.41.
fn about_ln(n: f64, x: f64) -> f64 {
    let root = libm::hypot(n, x);
    root - n * libm::asinh(n / x)
}

/// `x` and the order, cut to a whole number.
fn arguments(a: &Args) -> Res<(f64, f64)> {
    let x = toolpak::num(a, 0)?;
    let n = toolpak::num(a, 1)?.trunc();
    if n < 0.0 {
        return Err(CellError::Num);
    }
    Ok((x, n))
}

pub(super) fn i(a: &Args) -> Res<Value> {
    let (x, n) = arguments(a)?;
    if x == 0.0 {
        return Ok(Value::Number(if n == 0.0 { 1.0 } else { 0.0 }));
    }
    let ln = about_ln(n, x.abs());
    if ln < -760.0 {
        return Ok(Value::Number(0.0));
    }
    // The part left out of the logarithm is that of 1/sqrt(2π(n²+x²)^½).
    if n > MOST_ORDER || ln - 0.5 * libm::log(1.0 + libm::hypot(n, x)) > 720.0 {
        return Err(CellError::Num);
    }
    let result = bessel_i(n, x.abs());
    Ok(number(if x < 0.0 && n % 2.0 != 0.0 {
        -result
    } else {
        result
    }))
}

/// I of order `n` at `x` > 0.
fn bessel_i(n: f64, x: f64) -> f64 {
    if x > 30.0 && x > n * n {
        return i_far(n, x);
    }
    // The power series (DLMF 10.25.2), whose terms are all positive:
    // (x/2)^n / n! times the sum of (x²/4)^k n! / (k! (n+k)!).
    let half = x / 2.0;
    let mut first = Scaled::new(1.0);
    let mut i = 1.0;
    while i <= n {
        first = first.times(half / i);
        i += 1.0;
    }
    let square = half * half;
    let (mut term, mut sum, mut k) = (1.0, 1.0, 1.0);
    loop {
        term *= square / (k * (k + n));
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
        if sum > BIG {
            first.e += 500.0;
            term /= BIG;
            sum /= BIG;
        }
        k += 1.0;
    }
    first.times(sum).value()
}

/// I for `x` well above `n`², by its expansion for large `x` (DLMF
/// 10.40.1).
fn i_far(n: f64, x: f64) -> f64 {
    let m = 4.0 * n * n;
    let (mut term, mut sum, mut k) = (1.0, 1.0, 1.0);
    while k < 60.0 {
        let odd = 2.0 * k - 1.0;
        let next = -term * (m - odd * odd) / (k * 8.0 * x);
        if next.abs() > term.abs() && next.abs() > 1e-17 {
            break;
        }
        term = next;
        sum += term;
        if term.abs() < sum.abs() * 1e-17 {
            break;
        }
        k += 1.0;
    }
    Scaled::exp(x).times(sum / libm::sqrt(2.0 * PI * x)).value()
}

pub(super) fn k(a: &Args) -> Res<Value> {
    let (x, n) = arguments(a)?;
    if x <= 0.0 {
        return Err(CellError::Num);
    }
    let ln = -about_ln(n, x);
    if ln < -760.0 {
        return Ok(Value::Number(0.0));
    }
    if n > MOST_ORDER || ln > 800.0 {
        return Err(CellError::Num);
    }
    let decay = Scaled::exp(-x);
    let (k0, k1) = (k_scaled(0.0, x), k_scaled(1.0, x));
    let (mut before, mut now) = (k0, k1);
    if n == 0.0 {
        return Ok(number(decay.times(k0).value()));
    }
    // K_{i+1} = K_{i−1} + 2i/x K_i, which is steady going up.
    let mut e = decay;
    let mut i = 1.0;
    while i < n {
        (before, now) = (now, before + now * (2.0 * i / x));
        if now > BIG {
            before /= BIG;
            now /= BIG;
            e.e += 500.0;
        }
        i += 1.0;
    }
    Ok(number(e.times(now).value()))
}

/// e^x K of order `n`, 0 or 1, at `x` > 0: the integral over t from 0 of
/// exp(−x (cosh t − 1)) cosh nt (DLMF 10.32.9) by the trapezoidal rule,
/// which for such a function is exact once the steps are small enough.
fn k_scaled(n: f64, x: f64) -> f64 {
    let step = 0.2f64.min(0.6 / libm::sqrt(x));
    let mut sum = 0.5;
    let mut i = 1.0;
    loop {
        let t = i * step;
        let half = libm::sinh(t / 2.0);
        let term = libm::exp(-2.0 * x * half * half) * libm::cosh(n * t);
        sum += term;
        if term < sum * 1e-18 || i > 1e5 {
            return sum * step;
        }
        i += 1.0;
    }
}

pub(super) fn j(a: &Args) -> Res<Value> {
    let (x, n) = arguments(a)?;
    if n > MOST_ORDER {
        return beyond(n, x);
    }
    Ok(number(libm::jn(n as i32, x)))
}

/// J of an order too high to go up to: 0 where no number is small enough
/// for it.
fn beyond(n: f64, x: f64) -> Res<Value> {
    let ratio = x.abs() / n;
    if ratio == 0.0 {
        return Ok(Value::Number(0.0));
    }
    if ratio < 1.0 {
        // DLMF 10.19.3: J_n(n sech α) is about exp(n (tanh α − α)).
        let alpha = libm::acosh(1.0 / ratio);
        if n * (libm::tanh(alpha) - alpha) < -760.0 {
            return Ok(Value::Number(0.0));
        }
    }
    Err(CellError::Num)
}

pub(super) fn y(a: &Args) -> Res<Value> {
    let (x, n) = arguments(a)?;
    if x <= 0.0 || n > MOST_ORDER {
        return Err(CellError::Num);
    }
    Ok(number(libm::yn(n as i32, x)))
}

/// The error function between two bounds. Far from 0, where erf is all but
/// 1, the difference is taken from what is missing to it.
pub(super) fn erf_between(from: f64, to: f64) -> f64 {
    if from > 0.5 && to > 0.5 {
        libm::erfc(from) - libm::erfc(to)
    } else if from < -0.5 && to < -0.5 {
        libm::erfc(-to) - libm::erfc(-from)
    } else {
        libm::erf(to) - libm::erf(from)
    }
}
