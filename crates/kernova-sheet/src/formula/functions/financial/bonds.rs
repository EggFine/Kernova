//! Securities that pay interest at regular times: PRICE, YIELD, their
//! duration, and the interest that has built up.

use super::coupons::{Schedule, period_days};
use super::days::{Basis, Day, us_days};
use super::rates::Payments;
use super::{basis, day, frequency, positive, positive_or, zero_or_more};
use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};

/// A security between two of its coupon dates.
struct Bond {
    /// Interest paid at each coupon date, per 100 of face value.
    coupon: f64,
    /// Coupons still to come.
    coupons: f64,
    /// The part of the present coupon period gone by, and the part left.
    gone: f64,
    left: f64,
}

impl Bond {
    fn new(settlement: Day, maturity: Day, rate: f64, frequency: f64, basis: Basis) -> Res<Bond> {
        if settlement >= maturity {
            return Err(CellError::Num);
        }
        let place = Schedule::new(maturity, frequency).place(settlement)?;
        let period = period_days(&place, frequency, basis);
        let days = basis.days(place.previous, settlement);
        Ok(Bond {
            coupon: 100.0 * rate / frequency,
            coupons: place.left,
            gone: days / period,
            left: (period - days) / period,
        })
    }

    /// Counts the last coupon period as YIELD does, which there goes by
    /// other days than PRICE: where the days counted are those there are,
    /// the period is as long as it is too, and what is left is not the
    /// rest of the period but counted by itself.
    fn count_last_period(
        &mut self,
        settlement: Day,
        maturity: Day,
        frequency: f64,
        basis: Basis,
    ) -> Res<()> {
        let start = Schedule::new(maturity, frequency).date(-1)?;
        let period = match basis {
            Basis::Us30 | Basis::Euro30 => 360.0 / frequency,
            _ => start.until(maturity),
        };
        self.gone = basis.days(start, settlement) / period;
        self.left = basis.days(settlement, maturity) / period;
        Ok(())
    }

    /// Interest built up since the last coupon.
    fn accrued(&self) -> f64 {
        self.coupon * self.gone
    }

    fn payments(&self, redemption: f64) -> Payments {
        Payments {
            wait: self.left,
            first: self.coupon,
            regular: self.coupon,
            count: self.coupons - 1.0,
            last: redemption,
            end: self.coupons - 1.0,
        }
    }
}

pub(super) fn price(a: &Args) -> Res<Value> {
    let (settlement, maturity) = (day(a, 0)?, day(a, 1)?);
    let (rate, yld) = (zero_or_more(a, 2)?, zero_or_more(a, 3)?);
    let redemption = positive(a, 4)?;
    let (frequency, basis) = (frequency(a, 5)?, basis(a, 6)?);
    let bond = Bond::new(settlement, maturity, rate, frequency, basis)?;
    let yld = yld / frequency;
    // With only the last coupon left, interest is simple.
    let worth = if bond.coupons == 1.0 {
        (redemption + bond.coupon) / (1.0 + bond.left * yld)
    } else {
        bond.payments(redemption).worth(yld)
    };
    Ok((worth - bond.accrued()).into())
}

pub(super) fn yield_(a: &Args) -> Res<Value> {
    let (settlement, maturity) = (day(a, 0)?, day(a, 1)?);
    let rate = zero_or_more(a, 2)?;
    let (price, redemption) = (positive(a, 3)?, positive(a, 4)?);
    let (frequency, basis) = (frequency(a, 5)?, basis(a, 6)?);
    let mut bond = Bond::new(settlement, maturity, rate, frequency, basis)?;
    if bond.coupons == 1.0 {
        bond.count_last_period(settlement, maturity, frequency, basis)?;
        // `paid` may be close to what comes back, so the difference is
        // taken without going through either.
        let paid = price + bond.accrued();
        let more = (redemption - price) + (bond.coupon - bond.accrued());
        return Ok((more / paid / bond.left * frequency).into());
    }
    // All payments are worth less the higher the rate, so there is one
    // rate for every price.
    let paid = price + bond.accrued();
    let yld = bond.payments(redemption).rate(paid, rate / frequency);
    Ok((yld.ok_or(CellError::Num)? * frequency).into())
}

/// The mean time until the payments of a security in years, each counted
/// by what it is worth today; and its yield per coupon period.
fn mean_time(a: &Args) -> Res<(f64, f64)> {
    let (settlement, maturity) = (day(a, 0)?, day(a, 1)?);
    let (rate, yld) = (zero_or_more(a, 2)?, zero_or_more(a, 3)?);
    let (frequency, basis) = (frequency(a, 4)?, basis(a, 5)?);
    let bond = Bond::new(settlement, maturity, rate, frequency, basis)?;
    let yld = yld / frequency;
    let discount = 1.0 / (1.0 + yld);
    // What is paid is worth at the next coupon date, and that times the
    // periods after it, summed from the last payment to the first.
    let (mut worth, mut timed) = (100.0, 0.0);
    for left in 0..bond.coupons as u32 {
        if left > 0 {
            timed = (timed + worth) * discount;
            worth *= discount;
        }
        worth += bond.coupon;
    }
    let mean = (bond.left + timed / worth) / frequency;
    Ok((mean, yld))
}

pub(super) fn duration(a: &Args) -> Res<Value> {
    Ok(mean_time(a)?.0.into())
}

pub(super) fn mduration(a: &Args) -> Res<Value> {
    let (mean, yld) = mean_time(a)?;
    Ok((mean / (1.0 + yld)).into())
}

/// `ACCRINT(issue, first_interest, settlement, rate, par, frequency,
/// [basis], [calc_method])`.
///
/// Interest is counted period by period: the period settlement lies in as
/// far as it has gone by, the full ones before it, and what the issue date
/// leaves of the first. With `calc_method` FALSE Excel leaves out only the
/// full ones, whatever its help says.
pub(super) fn accrint(a: &Args) -> Res<Value> {
    let (issue, first, settlement) = (day(a, 0)?, day(a, 1)?, day(a, 2)?);
    let (rate, par) = (positive(a, 3)?, positive_or(a, 4, 1000.0)?);
    let (frequency, basis) = (frequency(a, 5)?, basis(a, 6)?);
    let from_issue = if a.given(7) { a.truth(7)? } else { true };
    if issue >= settlement {
        return Err(CellError::Num);
    }
    let schedule = Schedule::new(first, frequency);
    let before_first = schedule.date(-1)?;
    // The coupon date the last part is counted from. The period before the
    // first interest date is used even for a settlement in an earlier one,
    // whose days then count against it.
    let last = if settlement > first && from_issue {
        let mut back = schedule.periods_back_to(settlement)?;
        if schedule.date(-back)? == settlement {
            back += 1;
        }
        -back
    } else {
        -1
    };
    let start = schedule.date(last)?;
    let normal = basis
        .period(frequency)
        .unwrap_or_else(|| before_first.until(first));
    let mut periods = basis.days(issue.max(start), settlement) / normal;
    if issue < start {
        let back = schedule.periods_back_to(issue)?;
        // The period the issue date lies in ends at this one.
        let end = schedule.date(1 - back)?;
        let begin = schedule.date(-back)?;
        let mut full = (last - (1 - back)) as f64;
        if begin == issue {
            full += 1.0;
        } else {
            let whole = match basis {
                Basis::Us30 | Basis::Actual360 => us_days(begin, end, basis == Basis::Us30),
                Basis::Actual365 => 365.0 / frequency,
                _ => basis.days(begin, end),
            };
            periods += basis.days(issue, end) / whole;
        }
        if from_issue {
            periods += full;
        }
    }
    Ok((par * rate / frequency * periods).into())
}

pub(super) fn accrintm(a: &Args) -> Res<Value> {
    let (issue, settlement) = (day(a, 0)?, day(a, 1)?);
    let (rate, par) = (positive(a, 2)?, positive_or(a, 3, 1000.0)?);
    let basis = basis(a, 4)?;
    if issue >= settlement {
        return Err(CellError::Num);
    }
    let years = basis.days(issue, settlement) / basis.year(issue, settlement);
    Ok((par * rate * years).into())
}

/// The three spans of a security that pays all its interest at maturity,
/// in years as long as the one from issue to settlement: from issue to
/// maturity, to settlement, and from settlement to maturity.
fn spans(a: &Args) -> Res<(f64, f64, f64)> {
    let (settlement, maturity, issue) = (day(a, 0)?, day(a, 1)?, day(a, 2)?);
    let basis = basis(a, 5)?;
    if settlement >= maturity || issue >= settlement {
        return Err(CellError::Num);
    }
    let year = basis.year(issue, settlement);
    let whole = basis.days(issue, maturity);
    let gone = basis.days(issue, settlement);
    Ok((whole / year, gone / year, (whole - gone) / year))
}

pub(super) fn price_mat(a: &Args) -> Res<Value> {
    let (whole, gone, left) = spans(a)?;
    let (rate, yld) = (zero_or_more(a, 3)?, zero_or_more(a, 4)?);
    let worth = (100.0 + whole * rate * 100.0) / (1.0 + left * yld);
    Ok((worth - gone * rate * 100.0).into())
}

pub(super) fn yield_mat(a: &Args) -> Res<Value> {
    let (_, gone, left) = spans(a)?;
    let (rate, price) = (zero_or_more(a, 3)?, positive(a, 4)?);
    if left == 0.0 {
        return Err(CellError::Div0);
    }
    let paid = price / 100.0 + gone * rate;
    let more = (100.0 - price) / 100.0 + left * rate;
    Ok((more / paid / left).into())
}

/// The days between the first two arguments and the length of a year, for
/// securities sold at a discount.
fn term(a: &Args) -> Res<(f64, f64)> {
    let (settlement, maturity) = (day(a, 0)?, day(a, 1)?);
    let basis = basis(a, 4)?;
    if settlement >= maturity {
        return Err(CellError::Num);
    }
    Ok((
        basis.days(settlement, maturity),
        basis.year(settlement, maturity),
    ))
}

/// A share per year from the share over the days of a term.
fn per_year(share: f64, (days, year): (f64, f64)) -> Res<Value> {
    if days == 0.0 {
        // From the 30th to the 31st, with months of 30 days.
        return Err(CellError::Div0);
    }
    Ok((share * year / days).into())
}

pub(super) fn disc(a: &Args) -> Res<Value> {
    let term = term(a)?;
    let (price, redemption) = (positive(a, 2)?, positive(a, 3)?);
    per_year((redemption - price) / redemption, term)
}

pub(super) fn yield_disc(a: &Args) -> Res<Value> {
    let term = term(a)?;
    let (price, redemption) = (positive(a, 2)?, positive(a, 3)?);
    per_year((redemption - price) / price, term)
}

pub(super) fn int_rate(a: &Args) -> Res<Value> {
    let term = term(a)?;
    let (investment, redemption) = (positive(a, 2)?, positive(a, 3)?);
    per_year((redemption - investment) / investment, term)
}

pub(super) fn price_disc(a: &Args) -> Res<Value> {
    let (days, year) = term(a)?;
    let (discount, redemption) = (positive(a, 2)?, positive(a, 3)?);
    Ok((redemption - discount * redemption * days / year).into())
}

pub(super) fn received(a: &Args) -> Res<Value> {
    let (days, year) = term(a)?;
    let (investment, discount) = (positive(a, 2)?, positive(a, 3)?);
    let share = 1.0 - discount * days / year;
    if share <= 0.0 {
        return Err(CellError::Num);
    }
    Ok((investment / share).into())
}

/// The settlement and maturity of a Treasury bill are at most a year
/// apart.
fn bill(a: &Args) -> Res<f64> {
    let (settlement, maturity) = (day(a, 0)?, day(a, 1)?);
    let year_on = settlement.after_months(12, false);
    if settlement >= maturity || year_on.is_ok_and(|last| maturity > last) {
        return Err(CellError::Num);
    }
    Ok(settlement.until(maturity))
}

pub(super) fn tbill_eq(a: &Args) -> Res<Value> {
    let days = bill(a)?;
    let discount = positive(a, 2)?;
    if days <= 182.0 {
        return Ok((365.0 * discount / (360.0 - discount * days)).into());
    }
    // Longer than half a year, the yield is that of a bond that pays
    // interest once in between, the root of
    // (1 + yield/2) (1 + (time - 1/2) yield) = 1/price.
    let below = discount * days / 360.0;
    let price = 1.0 - below;
    let time = days / if days == 366.0 { 366.0 } else { 365.0 };
    let after = 2.0 * time - 1.0;
    let gain = below / price;
    let root = time * time + after * gain;
    if price <= 0.0 || root < 0.0 {
        return Err(CellError::Num);
    }
    // Of the two ways to write it, the one that subtracts nothing.
    Ok((2.0 * gain / (root.sqrt() + time)).into())
}

pub(super) fn tbill_price(a: &Args) -> Res<Value> {
    let days = bill(a)?;
    let price = 100.0 * (1.0 - positive(a, 2)? * days / 360.0);
    if price <= 0.0 {
        return Err(CellError::Num);
    }
    Ok(price.into())
}

pub(super) fn tbill_yield(a: &Args) -> Res<Value> {
    let days = bill(a)?;
    let price = positive(a, 2)?;
    Ok(((100.0 - price) / price * 360.0 / days).into())
}

/// A price of whole units and a fraction of `fraction` parts, as in 1.02
/// for 1 2/16: the whole units, the digits after the point, the parts, and
/// ten to the number of digits the parts take.
fn quote(a: &Args) -> Res<(f64, f64, f64, f64)> {
    let (price, parts) = (a.num(0)?, a.int(1)?);
    if parts < 0.0 {
        return Err(CellError::Num);
    }
    if parts < 1.0 {
        return Err(CellError::Div0);
    }
    let mut places = 1.0;
    while places < parts {
        places *= 10.0;
    }
    Ok((price.trunc(), price.fract(), parts, places))
}

pub(super) fn dollar_de(a: &Args) -> Res<Value> {
    let (whole, rest, parts, places) = quote(a)?;
    Ok((whole + rest * places / parts).into())
}

pub(super) fn dollar_fr(a: &Args) -> Res<Value> {
    let (whole, rest, parts, places) = quote(a)?;
    Ok((whole + rest * parts / places).into())
}
