//! Securities whose first or last coupon period is shorter or longer than
//! the others: the ODD functions.

use super::coupons::{Schedule, period_days};
use super::days::{Basis, Day, us_days};
use super::rates::Payments;
use super::{basis, day, frequency, positive, zero_or_more};
use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};

/// Days that count as none where the dates are the other way round.
fn days(basis: Basis, start: Day, end: Day) -> f64 {
    basis.days(start, end).max(0.0)
}

/// What a security with an odd first period pays, and the interest built
/// up at settlement.
struct OddFirst {
    payments: Payments,
    accrued: f64,
}

impl OddFirst {
    /// From the arguments ODDFPRICE and ODDFYIELD share.
    fn new(a: &Args) -> Res<OddFirst> {
        let (settlement, maturity) = (day(a, 0)?, day(a, 1)?);
        let (issue, first) = (day(a, 2)?, day(a, 3)?);
        let rate = zero_or_more(a, 4)?;
        let redemption = positive(a, 6)?;
        let (frequency, basis) = (frequency(a, 7)?, basis(a, 8)?);
        if !(issue < settlement && settlement < first && first < maturity) {
            return Err(CellError::Num);
        }
        // The first coupon must be paid on one of the days that maturity
        // makes coupon dates.
        let regular = Schedule::new(maturity, frequency);
        let coupons = regular.periods_back_to(first)?;
        if regular.date(-coupons)? != first {
            return Err(CellError::Num);
        }
        let coupon = 100.0 * rate / frequency;
        // The days before the first coupon are set against periods counted
        // back from it.
        let before = Schedule::new(first, frequency);
        let place = before.place(settlement)?;
        let period = period_days(&place, frequency, basis);
        let whole = days(basis, issue, first);
        let (wait, share, gone) = if whole < period {
            (
                days(basis, settlement, first) / period,
                whole / period,
                days(basis, issue, settlement) / period,
            )
        } else {
            let (share, gone) = long_first(issue, settlement, first, &before, basis, period)?;
            let wait = match basis {
                Basis::Actual360 | Basis::Actual365 => days(basis, settlement, place.next),
                _ => period - basis.days(place.previous, settlement),
            };
            let full = full_periods(settlement, first, before.months)?;
            (full + wait / period, share, gone)
        };
        Ok(OddFirst {
            payments: Payments {
                wait,
                first: coupon * share,
                regular: coupon,
                count: coupons as f64,
                last: redemption,
                end: coupons as f64,
            },
            accrued: coupon * gone,
        })
    }
}

/// How many regular periods a long first period makes up, and how many of
/// them have gone by at settlement.
fn long_first(
    issue: Day,
    settlement: Day,
    first: Day,
    schedule: &Schedule,
    basis: Basis,
    period: f64,
) -> Res<(f64, f64)> {
    let count = schedule.periods_back_to(issue)?;
    let (mut share, mut gone) = (0.0, 0.0);
    let mut late = first;
    for left in (0..count).rev() {
        // Excel keeps to the day of the month here, not to its end.
        let early = late.after_months(-schedule.months, false)?;
        let normal = if basis == Basis::Actual {
            days(basis, early, late)
        } else {
            period
        };
        let whole = if left > 0 {
            normal
        } else {
            days(basis, issue, late)
        };
        share += whole / normal;
        gone += days(basis, issue.max(early), settlement.min(late)) / normal;
        late = early;
    }
    Ok((share, gone))
}

/// The full periods between settlement and the first coupon, counted the
/// way Excel does: from settlement forward, which if the first coupon is
/// paid at the end of a month is first moved to the end of its own, and
/// that move counted as one. For a settlement in a month without a coupon
/// date this is one more than there are.
fn full_periods(settlement: Day, first: Day, months: i64) -> Res<f64> {
    // The 30th of a month of 31 days goes with the end of the month if
    // settlement is at one.
    let at_end = first.ends_month() || first.is_30th_of_31() && settlement.ends_month();
    let start = settlement.after_months(0, at_end)?;
    let moved = i64::from(settlement < start);
    let count = (first.months() - start.months()) / months;
    let reached = start.after_months(count * months, at_end)? >= first;
    Ok((moved + (count - i64::from(reached)).max(0)) as f64)
}

pub(super) fn oddf_price(a: &Args) -> Res<Value> {
    let bond = OddFirst::new(a)?;
    let yld = zero_or_more(a, 5)? / frequency(a, 7)?;
    Ok((bond.payments.worth(yld) - bond.accrued).into())
}

pub(super) fn oddf_yield(a: &Args) -> Res<Value> {
    let bond = OddFirst::new(a)?;
    let price = positive(a, 5)?;
    let frequency = frequency(a, 7)?;
    let guess = a.num(4)? / frequency;
    let yld = bond.payments.rate(price + bond.accrued, guess);
    Ok((yld.ok_or(CellError::Num)? * frequency).into())
}

/// A security in its odd last period, in regular periods: all of it, the
/// part gone by at settlement, and the part left.
struct OddLast {
    whole: f64,
    gone: f64,
    left: f64,
    coupon: f64,
    redemption: f64,
    frequency: f64,
}

impl OddLast {
    /// From the arguments ODDLPRICE and ODDLYIELD share.
    fn new(a: &Args) -> Res<OddLast> {
        let (settlement, maturity, last) = (day(a, 0)?, day(a, 1)?, day(a, 2)?);
        let rate = zero_or_more(a, 3)?;
        let redemption = positive(a, 5)?;
        let (frequency, basis) = (frequency(a, 6)?, basis(a, 7)?);
        if !(last < settlement && settlement < maturity) {
            return Err(CellError::Num);
        }
        let schedule = Schedule::new(maturity, frequency);
        let count = schedule.periods_back_to(last)?;
        let normal_days = |start, end| {
            if basis == Basis::Us30 {
                us_days(start, end, true).max(0.0)
            } else {
                days(basis, start, end)
            }
        };
        let (mut whole, mut gone, mut left) = (0.0, 0.0, 0.0);
        let mut early = last;
        for later in (0..count).rev() {
            let late = early.after_months(schedule.months, false)?;
            let normal = normal_days(early, late);
            let all = if later > 0 {
                normal
            } else {
                normal_days(early, maturity)
            };
            whole += all / normal;
            gone += if late < settlement {
                all
            } else if early < settlement {
                days(basis, early, settlement)
            } else {
                0.0
            } / normal;
            left += days(basis, settlement.max(early), maturity.min(late)) / normal;
            early = late;
        }
        Ok(OddLast {
            whole,
            gone,
            left,
            coupon: 100.0 * rate / frequency,
            redemption,
            frequency,
        })
    }
}

pub(super) fn oddl_price(a: &Args) -> Res<Value> {
    let bond = OddLast::new(a)?;
    let yld = zero_or_more(a, 4)? / bond.frequency;
    let paid = bond.redemption + bond.coupon * bond.whole;
    Ok((paid / (1.0 + bond.left * yld) - bond.coupon * bond.gone).into())
}

pub(super) fn oddl_yield(a: &Args) -> Res<Value> {
    let bond = OddLast::new(a)?;
    let price = positive(a, 4)?;
    let paid = price + bond.coupon * bond.gone;
    let more = (bond.redemption - price) + bond.coupon * (bond.whole - bond.gone);
    Ok((more / paid / bond.left * bond.frequency).into())
}
