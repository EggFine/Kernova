//! Payments of any size, at equal times or on given days: what they are
//! worth, and the rate they earn.

use super::days::Day;
use super::rates::{growth, growth_rate, root};
use crate::formula::eval::Calc;
use crate::formula::value::{Array, Res, Val, number, to_number};
use crate::{CellError, Value};

/// An argument that is one value, or what stands for it if it is left out.
fn one(args: &[Val], i: usize, default: f64) -> Res<f64> {
    match args.get(i) {
        Some(Val::V(value)) => to_number(value),
        _ => Ok(default),
    }
}

/// The same for a function of the Analysis ToolPak, which take no logical
/// values.
fn one_plain(args: &[Val], i: usize, default: f64) -> Res<f64> {
    match args.get(i) {
        Some(Val::V(Value::Bool(_))) => Err(CellError::Value),
        _ => one(args, i, default),
    }
}

/// `NPV(rate, value1, [value2], ...)`.
pub(super) fn npv(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let rate = one(args, 0, 0.0)?;
    let values = calc.numbers(&args[1..])?;
    if rate == -1.0 {
        return Err(CellError::Div0);
    }
    let worth = values.iter().zip(1..).map(|(value, period)| {
        let period: i32 = period;
        value * growth(rate, -f64::from(period))
    });
    Ok(number(worth.sum()))
}

/// Whether there is something paid and something received among payments.
fn has_both(values: &[f64]) -> bool {
    values.iter().any(|value| *value < 0.0) && values.iter().any(|value| *value > 0.0)
}

/// `IRR(values, [guess])`.
pub(super) fn irr(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let values = calc.numbers(&args[..1])?;
    let guess = one(args, 1, 0.1)?;
    if guess <= -1.0 {
        return Err(CellError::Value);
    }
    if calc.stopped() || !has_both(&values) {
        return Err(CellError::Num);
    }
    // Payments of 0 at either end change nothing.
    let first = values.iter().position(|value| *value != 0.0).unwrap_or(0);
    let last = values.iter().rposition(|value| *value != 0.0).unwrap_or(0);
    let values = &values[first..=last];
    let rate = root(guess, |rate| worth_of_regular(values, rate));
    rate.map(Value::from).ok_or(CellError::Num)
}

/// What payments one period apart are worth at a rate, and how fast that
/// changes with it. Below 0, where that has no bounds, both are what they
/// come to at the last payment.
fn worth_of_regular(values: &[f64], rate: f64) -> (f64, f64) {
    let base = 1.0 + rate;
    let (mut worth, mut slope) = (0.0, 0.0);
    if rate >= 0.0 {
        let discount = 1.0 / base;
        for value in values.iter().rev() {
            slope = slope * discount + worth;
            worth = worth * discount + value;
        }
        (worth, -slope * discount * discount)
    } else {
        for value in values {
            slope = slope * base + worth;
            worth = worth * base + value;
        }
        (worth, slope - worth * (values.len() - 1) as f64 / base)
    }
}

/// `MIRR(values, finance_rate, reinvest_rate)`.
pub(super) fn mirr(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let values = calc.numbers(&args[..1])?;
    let (finance, reinvest) = (one(args, 1, 0.0)?, one(args, 2, 0.0)?);
    if !has_both(&values) || finance == -1.0 || reinvest == -1.0 {
        return Err(CellError::Div0);
    }
    let last = (values.len() - 1) as f64;
    let (mut received, mut paid) = (0.0, 0.0);
    for (i, value) in values.iter().enumerate() {
        if *value > 0.0 {
            received += value * growth(reinvest, last - i as f64);
        } else {
            paid -= value * growth(finance, -(i as f64));
        }
    }
    if paid == 0.0 {
        return Err(CellError::Div0);
    }
    Ok(number(growth_rate(paid, received, last)))
}

/// `FVSCHEDULE(principal, schedule)`.
pub(super) fn fv_schedule(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let principal = one_plain(args, 0, 0.0)?;
    let schedule = calc.array(&args[1])?;
    let mut sum = principal;
    for value in schedule.held_values() {
        sum *= 1.0 + or_zero(value)?;
    }
    if schedule.rest_count() > 0 {
        sum *= growth(or_zero(schedule.rest())?, schedule.rest_count() as f64);
    }
    Ok(number(sum))
}

/// The payments of XNPV and XIRR, and the days they are made on.
struct Dated {
    values: Vec<f64>,
    /// Years of 365 days since the first payment, before it if negative.
    years: Vec<f64>,
}

impl Dated {
    /// Pairs the payments with their days. `read` takes a value as a
    /// payment, and `day` is the error of a day that Excel's calendar does
    /// not have.
    fn new(
        values: &Array,
        days: &Array,
        read: fn(&Value) -> Res<f64>,
        day: CellError,
    ) -> Res<Dated> {
        if values.len() != days.len() {
            return Err(CellError::Num);
        }
        let mut dated = Dated {
            values: Vec::new(),
            years: Vec::new(),
        };
        let mut start = None;
        for (value, date) in places(values, days) {
            let value = read(value)?;
            let date = Day::new(or_zero(date)?).map_err(|_| day)?;
            let start = *start.get_or_insert(date);
            dated.values.push(value);
            dated.years.push(start.until(date) / 365.0);
        }
        // Of the places both arrays leave open, as the cells below the
        // last one in use, there can be many, but none is a payment.
        if values.rest_count() > 0 && or_zero(values.rest())? != 0.0 {
            return Err(CellError::Num);
        }
        Ok(dated)
    }
}

/// What two arrays of the same length hold at the same places, up to the
/// last place that either holds.
fn places<'a>(a: &'a Array, b: &'a Array) -> impl Iterator<Item = (&'a Value, &'a Value)> {
    let (rows, cols) = (a.held().0.max(b.held().0), a.held().1.max(b.held().1));
    let same_shape = a.cols() == b.cols();
    // Arrays of one shape go cell by cell, a row and a column by counting.
    let (rows, cols) = if same_shape {
        (rows, cols)
    } else {
        (1, rows.max(cols))
    };
    (0..rows).flat_map(move |r| {
        (0..cols).map(move |c| {
            if same_shape {
                (a.get(r, c), b.get(r, c))
            } else {
                (a.nth(c), b.nth(c))
            }
        })
    })
}

/// A number, an empty cell being 0, and anything else `#VALUE!`.
fn or_zero(value: &Value) -> Res<f64> {
    match value {
        Value::Number(n) => Ok(*n),
        Value::Empty => Ok(0.0),
        Value::Error(error) => Err(*error),
        Value::Text(_) | Value::Bool(_) => Err(CellError::Value),
    }
}

/// A number, and anything else, an empty cell too, `#NUM!`.
fn only_number(value: &Value) -> Res<f64> {
    match value {
        Value::Number(n) => Ok(*n),
        Value::Error(error) => Err(*error),
        _ => Err(CellError::Num),
    }
}

/// `XNPV(rate, values, dates)`.
pub(super) fn xnpv(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let rate = one_plain(args, 0, 0.0)?;
    let (values, days) = (calc.array(&args[1])?, calc.array(&args[2])?);
    let dated = Dated::new(&values, &days, only_number, CellError::Num)?;
    // Excel has no answer for a rate of 0 or below, although there is one.
    let early = dated.years.iter().any(|years| *years < 0.0);
    if rate <= 0.0 || early || values.rest_count() > 0 || days.rest_count() > 0 {
        return Err(CellError::Num);
    }
    let payments = dated.values.iter().zip(&dated.years);
    let worth = payments.map(|(value, years)| value * growth(rate, -years));
    Ok(number(worth.sum()))
}

/// `XIRR(values, dates, [guess])`.
pub(super) fn xirr(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let (values, days) = (calc.array(&args[0])?, calc.array(&args[1])?);
    let guess = one_plain(args, 2, 0.1)?;
    let dated = Dated::new(&values, &days, or_zero, CellError::Value)?;
    if guess <= -1.0 {
        return Err(CellError::Value);
    }
    if calc.stopped() || !has_both(&dated.values) {
        return Err(CellError::Num);
    }
    // The help says no date may come before the first one, but Excel takes
    // them in any order, and the rate does not depend on it.
    let payments: Vec<(f64, f64)> = dated
        .values
        .into_iter()
        .zip(dated.years)
        .filter(|(value, _)| *value != 0.0)
        .collect();
    let ends = payments.iter().fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(low, high), (_, at)| (low.min(*at), high.max(*at)),
    );
    let rate = root(guess, |rate| worth_of_dated(&payments, ends, rate));
    rate.map(Value::from).ok_or(CellError::Num)
}

/// What payments are worth at a rate, and how fast that changes with it,
/// at the time of the first or, for a rate below 0, the last of them, so
/// that neither grows without bounds.
fn worth_of_dated(payments: &[(f64, f64)], ends: (f64, f64), rate: f64) -> (f64, f64) {
    let log = rate.ln_1p();
    let from = if rate >= 0.0 { ends.0 } else { ends.1 };
    let (mut worth, mut slope) = (0.0, 0.0);
    for (value, years) in payments {
        let now = value * (-log * (years - from)).exp();
        worth += now;
        slope -= now * years;
    }
    (worth, slope / (1.0 + rate))
}
