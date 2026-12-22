//! Loans and savings with equal payments at equal times, and the ways of
//! stating an interest rate.
//!
//! The five values of an annuity go together as
//! `pv (1+rate)^nper + pmt (1+rate type) ((1+rate)^nper - 1)/rate + fv = 0`.

use super::positive;
use super::rates::{Payments, gain, growth, growth_rate, log_ratio, present, saved};
use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};

/// The `type` argument: whether payments are made at the start of each
/// period. Any number but 0 means so.
fn at_start(a: &Args, i: usize) -> Res<bool> {
    Ok(a.num_or(i, 0.0)? != 0.0)
}

/// What a payment is worth at the end of its period.
fn due(rate: f64, at_start: bool) -> f64 {
    if at_start { 1.0 + rate } else { 1.0 }
}

pub(super) fn pv(a: &Args) -> Res<Value> {
    let (rate, nper, pmt) = (a.num(0)?, a.num(1)?, a.num(2)?);
    let (fv, at_start) = (a.num_or(3, 0.0)?, at_start(a, 4)?);
    if rate == -1.0 {
        return Err(CellError::Div0);
    }
    let paid = pmt * due(rate, at_start) * present(rate, nper);
    Ok((-(fv * growth(rate, -nper) + paid)).into())
}

pub(super) fn fv(a: &Args) -> Res<Value> {
    let (rate, nper, pmt) = (a.num(0)?, a.num(1)?, a.num(2)?);
    let (pv, at_start) = (a.num_or(3, 0.0)?, at_start(a, 4)?);
    if rate == -1.0 && nper < 0.0 {
        return Err(CellError::Div0);
    }
    let paid = pmt * due(rate, at_start) * saved(rate, nper);
    Ok((-(pv * growth(rate, nper) + paid)).into())
}

/// A loan paid off, or a sum saved up, by equal payments.
struct Loan {
    rate: f64,
    nper: f64,
    pv: f64,
    fv: f64,
    at_start: bool,
}

impl Loan {
    /// From a rate and, from the argument at `i` on, `nper, pv, [fv],
    /// [type]`.
    fn new(a: &Args, i: usize) -> Res<Loan> {
        let loan = Loan {
            rate: a.num(0)?,
            nper: a.num(i)?,
            pv: a.num(i + 1)?,
            fv: a.num_or(i + 2, 0.0)?,
            at_start: at_start(a, i + 3)?,
        };
        if loan.rate <= -1.0 || loan.nper == 0.0 {
            return Err(CellError::Num);
        }
        Ok(loan)
    }

    fn payment(&self) -> f64 {
        let Loan { rate, nper, .. } = *self;
        -(self.pv + self.fv * growth(rate, -nper)) / present(rate, nper) / due(rate, self.at_start)
    }

    /// The part of payment `per` that is interest and the part that pays
    /// off the loan. Neither is taken from the other, since next to the
    /// whole payment one of them can be very small.
    fn parts(&self, per: f64) -> Res<(f64, f64)> {
        let Loan { rate, nper, .. } = *self;
        if !(per >= 1.0 && per < nper + 1.0) {
            return Err(CellError::Num);
        }
        if self.at_start && per == 1.0 {
            // Paid at once, before there is any interest.
            return Ok((0.0, self.payment()));
        }
        let due = due(rate, self.at_start);
        let paid = growth(rate, per - 1.0);
        let all = saved(rate, nper);
        let principal = -paid * (self.pv + self.fv) / all;
        let interest = if rate == 0.0 {
            0.0
        } else {
            (self.fv * gain(rate, per - 1.0) - self.pv * paid * gain(rate, nper - per + 1.0)) / all
        };
        Ok((interest / due, principal / due))
    }
}

pub(super) fn pmt(a: &Args) -> Res<Value> {
    Ok(Loan::new(a, 1)?.payment().into())
}

/// The interest and the principal of one payment, as IPMT and PPMT take
/// their arguments.
fn one_payment(a: &Args) -> Res<(f64, f64)> {
    a.num(0)?;
    let per = a.num(1)?;
    Loan::new(a, 2)?.parts(per)
}

pub(super) fn ipmt(a: &Args) -> Res<Value> {
    Ok(one_payment(a)?.0.into())
}

pub(super) fn ppmt(a: &Args) -> Res<Value> {
    Ok(one_payment(a)?.1.into())
}

/// The interest and the principal paid from one period to another, as
/// CUMIPMT and CUMPRINC take their arguments.
fn cumulative(a: &Args) -> Res<(f64, f64)> {
    let (rate, nper, pv) = (positive(a, 0)?, positive(a, 1)?, positive(a, 2)?);
    // A start within a period leaves that period out.
    let (from, to) = (a.num(3)?.ceil(), a.int(4)?);
    let at_start = match a.num(5)? {
        0.0 => false,
        1.0 => true,
        _ => return Err(CellError::Num),
    };
    if a.num(3)? < 1.0 || from > to || to > nper {
        return Err(CellError::Num);
    }
    let loan = Loan {
        rate,
        nper,
        pv,
        fv: 0.0,
        at_start,
    };
    if to - from < 1000.0 {
        let (mut interest, mut principal) = (0.0, 0.0);
        for per in 0..=(to - from) as u32 {
            let parts = loan.parts(from + f64::from(per))?;
            interest += parts.0;
            principal += parts.1;
        }
        return Ok((interest, principal));
    }
    // What is paid off grows by the rate from payment to payment, which
    // gives the sum of many without adding them up.
    let first = loan.parts(from)?;
    let after = if at_start && from == 1.0 {
        let rest = loan.parts(2.0)?.1 * saved(rate, to - 1.0);
        first.1 + rest
    } else {
        first.1 * saved(rate, to - from + 1.0)
    };
    Ok((loan.payment() * (to - from + 1.0) - after, after))
}

pub(super) fn cum_ipmt(a: &Args) -> Res<Value> {
    Ok(cumulative(a)?.0.into())
}

pub(super) fn cum_princ(a: &Args) -> Res<Value> {
    Ok(cumulative(a)?.1.into())
}

pub(super) fn ispmt(a: &Args) -> Res<Value> {
    let (rate, per, nper, pv) = (a.num(0)?, a.num(1)?, a.num(2)?, a.num(3)?);
    if nper == 0.0 {
        return Err(CellError::Div0);
    }
    Ok((pv * rate * (per - nper) / nper).into())
}

pub(super) fn nper(a: &Args) -> Res<Value> {
    let (rate, pmt, pv) = (a.num(0)?, a.num(1)?, a.num(2)?);
    let (fv, at_start) = (a.num_or(3, 0.0)?, at_start(a, 4)?);
    if rate == 0.0 {
        if pmt == 0.0 {
            return Err(CellError::Div0);
        }
        return Ok((-(pv + fv) / pmt).into());
    }
    if rate <= -1.0 {
        return Err(CellError::Num);
    }
    let pmt = pmt * due(rate, at_start);
    let growth = (pmt - fv * rate) / (pmt + pv * rate);
    if growth.is_nan() || growth <= 0.0 {
        return Err(CellError::Num);
    }
    let log = if (0.5..2.0).contains(&growth) {
        // Without taking apart what `pv` and `fv` add to the payment.
        (-rate * (pv + fv) / (pmt + pv * rate)).ln_1p()
    } else {
        growth.ln()
    };
    Ok((log / rate.ln_1p()).into())
}

pub(super) fn rate(a: &Args) -> Res<Value> {
    let (nper, pmt, pv) = (a.num(0)?, a.num(1)?, a.num(2)?);
    let (fv, at_start) = (a.num_or(3, 0.0)?, at_start(a, 4)?);
    let guess = a.opt_num(5)?.unwrap_or(0.1);
    if guess <= -1.0 {
        return Err(CellError::Value);
    }
    // Something has to be paid and something received.
    let signs = [pmt, pv, fv];
    let has = |f: fn(&f64) -> bool| signs.iter().any(f);
    if nper <= 0.0 || !has(|x| *x < 0.0) || !has(|x| *x > 0.0) {
        return Err(CellError::Num);
    }
    let payments = Payments {
        wait: 0.0,
        first: if at_start { pmt } else { 0.0 },
        regular: pmt,
        count: if at_start { nper - 1.0 } else { nper },
        last: fv,
        end: nper,
    };
    payments
        .rate(-pv, guess)
        .map(Value::from)
        .ok_or(CellError::Num)
}

pub(super) fn effect(a: &Args) -> Res<Value> {
    let (rate, npery) = (positive(a, 0)?, a.int(1)?);
    if npery < 1.0 {
        return Err(CellError::Num);
    }
    Ok(gain(rate / npery, npery).into())
}

pub(super) fn nominal(a: &Args) -> Res<Value> {
    let (rate, npery) = (positive(a, 0)?, a.int(1)?);
    if npery < 1.0 {
        return Err(CellError::Num);
    }
    Ok((gain(rate, 1.0 / npery) * npery).into())
}

pub(super) fn rri(a: &Args) -> Res<Value> {
    let (nper, pv, fv) = (a.num(0)?, a.num(1)?, a.num(2)?);
    if nper <= 0.0 {
        return Err(CellError::Num);
    }
    if pv == fv {
        return Ok(0.0.into());
    }
    if pv == 0.0 || fv / pv < 0.0 {
        return Err(CellError::Num);
    }
    Ok(growth_rate(pv, fv, nper).into())
}

pub(super) fn pduration(a: &Args) -> Res<Value> {
    let (rate, pv, fv) = (positive(a, 0)?, positive(a, 1)?, positive(a, 2)?);
    Ok((log_ratio(pv, fv) / rate.ln_1p()).into())
}
