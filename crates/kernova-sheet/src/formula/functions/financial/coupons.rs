//! The dates a security pays interest on, and the COUP functions.

use super::days::{Basis, Day, us_days};
use super::{basis, day, frequency};
use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};

/// The coupon dates of a security, counted back from one of them: its
/// maturity, or its first interest date. If that is the last day of a
/// month, all are.
#[derive(Clone, Copy)]
pub(super) struct Schedule {
    from: Day,
    /// Months between two coupons.
    pub months: i64,
    at_end: bool,
}

/// Where a date lies among the coupon dates.
pub(super) struct Place {
    /// The last coupon date on or before the date.
    pub previous: Day,
    /// The first after it.
    pub next: Day,
    /// Coupons after the date, up to the one the schedule is counted from.
    pub left: f64,
}

impl Schedule {
    pub fn new(from: Day, frequency: f64) -> Schedule {
        Schedule {
            from,
            months: 12 / frequency as i64,
            at_end: from.ends_month(),
        }
    }

    /// The coupon date `periods` after the one the schedule is counted
    /// from, or before it if that is negative.
    pub fn date(&self, periods: i64) -> Res<Day> {
        self.from.after_months(periods * self.months, self.at_end)
    }

    /// How many periods before the date the schedule is counted from the
    /// last coupon date on or before `day` lies.
    pub fn periods_back_to(&self, day: Day) -> Res<i64> {
        let mut back = (self.from.months() - day.months()).div_euclid(self.months);
        while self.date(-back)? > day {
            back += 1;
        }
        Ok(back)
    }

    pub fn place(&self, day: Day) -> Res<Place> {
        let back = self.periods_back_to(day)?;
        Ok(Place {
            previous: self.date(-back)?,
            next: self.date(1 - back)?,
            left: back as f64,
        })
    }
}

/// The days of the period between coupons a date lies in.
pub(super) fn period_days(place: &Place, frequency: f64, basis: Basis) -> f64 {
    basis
        .period(frequency)
        .unwrap_or_else(|| place.previous.until(place.next))
}

/// What the COUP functions are asked about.
struct Coupon {
    settlement: Day,
    schedule: Schedule,
    place: Place,
    frequency: f64,
    basis: Basis,
}

impl Coupon {
    fn new(a: &Args) -> Res<Coupon> {
        let (settlement, maturity) = (day(a, 0)?, day(a, 1)?);
        let frequency = frequency(a, 2)?;
        let basis = basis(a, 3)?;
        if settlement >= maturity {
            return Err(CellError::Num);
        }
        let schedule = Schedule::new(maturity, frequency);
        Ok(Coupon {
            settlement,
            schedule,
            place: schedule.place(settlement)?,
            frequency,
            basis,
        })
    }
}

pub(super) fn coup_day_bs(a: &Args) -> Res<Value> {
    let coupon = Coupon::new(a)?;
    let days = coupon.basis.days(coupon.place.previous, coupon.settlement);
    Ok(days.into())
}

pub(super) fn coup_days(a: &Args) -> Res<Value> {
    let coupon = Coupon::new(a)?;
    if let Some(days) = coupon.basis.period(coupon.frequency) {
        return Ok(days.into());
    }
    // Excel counts from the next coupon date back by the calendar, without
    // going to the end of the month, so that its answer can be a day or
    // two more than lie between the coupon dates: 184 for a settlement on
    // 2012-01-01 and a maturity on 2016-02-29. PRICE and the others count
    // between the dates.
    let next = coupon.place.next;
    let start = next.after_months(-coupon.schedule.months, false)?;
    Ok(start.until(next).into())
}

pub(super) fn coup_days_nc(a: &Args) -> Res<Value> {
    let Coupon {
        settlement,
        place,
        basis,
        ..
    } = Coupon::new(a)?;
    let days = if basis == Basis::Us30 {
        us_days(place.previous, place.next, true) - basis.days(place.previous, settlement)
    } else {
        basis.days(settlement, place.next)
    };
    Ok(days.into())
}

pub(super) fn coup_ncd(a: &Args) -> Res<Value> {
    Ok(Coupon::new(a)?.place.next.serial().into())
}

pub(super) fn coup_num(a: &Args) -> Res<Value> {
    Ok(Coupon::new(a)?.place.left.into())
}

pub(super) fn coup_pcd(a: &Args) -> Res<Value> {
    Ok(Coupon::new(a)?.place.previous.serial().into())
}
