//! Factorials, the ways to choose, and whole numbers' divisors. The
//! products are carried to 32 digits, so that a result is the `f64`
//! nearest to the true one.

use super::super::engineering::toolpak;
use super::wide::Wide;
use crate::formula::eval::Calc;
use crate::formula::functions::Args;
use crate::formula::value::{Res, Val, number};
use crate::{CellError, Value};

/// From 2^53 on not every whole number is an `f64`.
const WHOLE: f64 = 9_007_199_254_740_992.0;

/// A count, cut to a whole number.
fn count(n: f64) -> Res<f64> {
    if n < 0.0 {
        return Err(CellError::Num);
    }
    Ok(n.trunc())
}

/// n (n−step) (n−2 step) …, down to 1 or 2. Past `most` it is more than a
/// number can hold.
fn falling(n: f64, step: f64, most: f64) -> Res<Value> {
    if n > most {
        return Err(CellError::Num);
    }
    let mut product = Wide::new(1.0);
    let mut factor = n;
    while factor > 1.0 {
        product = product * Wide::new(factor);
        factor -= step;
    }
    Ok(number(product.hi))
}

pub(super) fn fact(a: &Args) -> Res<Value> {
    falling(count(a.num(0)?)?, 1.0, 170.0)
}

pub(super) fn fact_double(a: &Args) -> Res<Value> {
    let n = toolpak::num(a, 0)?.trunc();
    if n == -1.0 {
        return Ok(Value::Number(1.0));
    }
    falling(count(n)?, 2.0, 300.0)
}

/// The ways to choose `k` of `n`; infinite if there are more than a number
/// holds.
fn choose(n: f64, k: f64) -> Wide {
    let k = k.min(n - k);
    let mut ways = Wide::new(1.0);
    let mut i = 1.0;
    // Every step is a whole number and at least twice the one before, so
    // this ends within 1100 steps however big `k` is.
    while i <= k {
        let (up, down) = (Wide::new(n - k + i), Wide::new(i));
        ways = if ways.hi < 1e290 {
            (ways * up).over(down)
        } else {
            ways.over(down) * up
        };
        if !ways.hi.is_finite() {
            return Wide::new(f64::INFINITY);
        }
        i += 1.0;
    }
    ways
}

pub(super) fn combin(a: &Args) -> Res<Value> {
    let (n, k) = (count(a.num(0)?)?, count(a.num(1)?)?);
    if k > n {
        return Err(CellError::Num);
    }
    Ok(number(choose(n, k).hi))
}

pub(super) fn combina(a: &Args) -> Res<Value> {
    let (n, k) = (count(a.num(0)?)?, count(a.num(1)?)?);
    if n == 0.0 {
        return if k == 0.0 {
            Ok(Value::Number(1.0))
        } else {
            Err(CellError::Num)
        };
    }
    Ok(number(choose(n + k - 1.0, k).hi))
}

/// (a+b+c+…)! / (a! b! c! …), as the ways to choose a of a, b of a+b, c of
/// a+b+c and so on: the factorials themselves could be too big.
pub(super) fn multinomial(calc: &mut Calc, args: &[Val]) -> Val {
    let result = toolpak::numbers(calc, args).and_then(|numbers| {
        let mut ways = Wide::new(1.0);
        let mut all = 0.0;
        for n in numbers {
            let n = count(n)?;
            all += n;
            ways = ways * choose(all, n);
            if !ways.hi.is_finite() {
                return Err(CellError::Num);
            }
        }
        Ok(number(ways.hi))
    });
    Val::from(result)
}

/// The numbers of GCD and LCM: whole ones from 0 to 2^53.
fn wholes(calc: &mut Calc, args: &[Val]) -> Res<Vec<u64>> {
    toolpak::numbers(calc, args)?
        .into_iter()
        .map(|n| {
            let n = count(n)?;
            if n >= WHOLE {
                return Err(CellError::Num);
            }
            Ok(n as u64)
        })
        .collect()
}

fn common(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

pub(super) fn gcd(calc: &mut Calc, args: &[Val]) -> Val {
    let result = wholes(calc, args);
    Val::from(result.map(|all| Value::Number(all.into_iter().fold(0, common) as f64)))
}

pub(super) fn lcm(calc: &mut Calc, args: &[Val]) -> Val {
    let result = wholes(calc, args).and_then(|all| {
        if all.is_empty() || all.contains(&0) {
            return Ok(Value::Number(0.0));
        }
        let mut multiple = 1u64;
        for n in all {
            multiple = (multiple / common(multiple, n))
                .checked_mul(n)
                .filter(|m| (*m as f64) < WHOLE)
                .ok_or(CellError::Num)?;
        }
        Ok(Value::Number(multiple as f64))
    });
    Val::from(result)
}
