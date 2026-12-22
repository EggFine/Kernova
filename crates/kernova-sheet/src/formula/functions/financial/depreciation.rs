//! What an asset loses in value, by the different ways of accounting.

use super::days::{Basis, Day, is_leap};
use super::rates::{gain, growth};
use super::{basis, day, positive, zero_or_more};
use crate::format::{round_half_away, round15};
use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};

pub(super) fn sln(a: &Args) -> Res<Value> {
    let (cost, salvage, life) = (a.num(0)?, a.num(1)?, a.num(2)?);
    if life == 0.0 {
        return Err(CellError::Div0);
    }
    Ok(((cost - salvage) / life).into())
}

pub(super) fn syd(a: &Args) -> Res<Value> {
    let (cost, salvage, life, per) = (a.num(0)?, a.num(1)?, a.num(2)?, a.num(3)?);
    if life <= 0.0 || per <= 0.0 || per > life {
        return Err(CellError::Num);
    }
    let share = (life - per + 1.0) * 2.0 / (life * (life + 1.0));
    Ok(((cost - salvage) * share).into())
}

pub(super) fn db(a: &Args) -> Res<Value> {
    let (cost, salvage) = (zero_or_more(a, 0)?, zero_or_more(a, 1)?);
    let (life, period) = (positive(a, 2)?, positive(a, 3)?);
    let month = a.opt_num(4)?.unwrap_or(12.0).trunc();
    // A first year of fewer than twelve months leaves the others for one
    // year more.
    let years = if month == 12.0 { life } else { life + 1.0 };
    if !(1.0..=12.0).contains(&month) || period > years {
        return Err(CellError::Num);
    }
    if cost == 0.0 {
        return Ok(0.0.into());
    }
    let rate = round_half_away(1.0 - (salvage / cost).powf(1.0 / life), 3);
    let first = cost * rate * month / 12.0;
    let period = period.trunc();
    if period <= 1.0 {
        return Ok(first.into());
    }
    let left = (cost - first) * growth(-rate, period - 2.0);
    let months = if period == life.trunc() + 1.0 {
        12.0 - month
    } else {
        12.0
    };
    Ok((left * rate * months / 12.0).into())
}

/// An asset that loses the same share of what it is worth every period,
/// but never more than leaves its salvage value.
struct Declining {
    cost: f64,
    salvage: f64,
    /// The share lost each period.
    share: f64,
}

impl Declining {
    fn new(cost: f64, salvage: f64, life: f64, factor: f64) -> Declining {
        Declining {
            cost,
            salvage,
            share: (factor / life).min(1.0),
        }
    }

    /// The value after some full periods, if there were no salvage value.
    fn free(&self, periods: f64) -> f64 {
        self.cost * growth(-self.share, periods)
    }

    /// The value after `periods`; within a period it goes down evenly.
    fn value(&self, periods: f64) -> f64 {
        let full = periods.floor();
        let start = self.free(full).max(self.salvage);
        start - self.period(full) * (periods - full)
    }

    /// What is lost in the period after `full` ones.
    fn period(&self, full: f64) -> f64 {
        let start = self.free(full);
        (start * self.share).min(start - self.salvage).max(0.0)
    }

    /// What is lost from one time to another.
    fn between(&self, from: f64, to: f64) -> f64 {
        let (first, last) = (from.floor(), to.floor());
        if first == last {
            return self.period(first) * (to - from);
        }
        // The full periods between are one difference of two values, taken
        // so that late periods, which lose little, keep their digits.
        let start = self.free(first + 1.0);
        let full = last - first - 1.0;
        let end = self.free(last).max(self.salvage);
        let between = if end > self.salvage {
            -start * gain(-self.share, full)
        } else {
            (start - self.salvage).max(0.0)
        };
        self.period(first) * (first + 1.0 - from) + between + self.period(last) * (to - last)
    }
}

pub(super) fn ddb(a: &Args) -> Res<Value> {
    let (cost, salvage) = (zero_or_more(a, 0)?, zero_or_more(a, 1)?);
    let (life, period) = (positive(a, 2)?, positive(a, 3)?);
    let factor = match a.opt_num(4)? {
        Some(factor) if factor <= 0.0 => return Err(CellError::Num),
        factor => factor.unwrap_or(2.0),
    };
    if period > life {
        return Err(CellError::Num);
    }
    // A part of the first period counts as all of it.
    let asset = Declining::new(cost, salvage, life, factor);
    Ok(asset.period(period.max(1.0) - 1.0).into())
}

pub(super) fn vdb(a: &Args) -> Res<Value> {
    let (cost, salvage) = (zero_or_more(a, 0)?, zero_or_more(a, 1)?);
    let (life, start) = (positive(a, 2)?, zero_or_more(a, 3)?);
    let end = zero_or_more(a, 4)?;
    let factor = match a.opt_num(5)? {
        Some(factor) if factor <= 0.0 => return Err(CellError::Num),
        factor => factor.unwrap_or(2.0),
    };
    let switch = !(a.given(6) && a.truth(6)?);
    if start > end || end > life {
        return Err(CellError::Num);
    }
    let asset = Declining::new(cost, salvage, life, factor);
    if !switch {
        return Ok(asset.between(start, end).into());
    }
    // From the start on Excel works as if the asset were bought then, for
    // what it is still worth, counting its periods from there. For a start
    // within a period that gives other values than the parts of whole
    // periods would.
    let rest = Declining {
        cost: match evenly_from(&asset, life, start) {
            Some(first) => {
                let left = asset.value(first) - salvage;
                salvage + left * (life - start) / (life - first)
            }
            None => asset.value(start),
        },
        ..asset
    };
    let (life, time) = (life - start, end - start);
    let lost = match evenly_from(&rest, life, time) {
        Some(first) => {
            let left = rest.value(first) - salvage;
            rest.between(0.0, first) + left * (time - first) / (life - first)
        }
        None => rest.between(0.0, time),
    };
    Ok(lost.into())
}

/// The number of full periods after which an asset loses its value evenly
/// over the rest of its life because that is faster, if that happens
/// within `periods`.
fn evenly_from(asset: &Declining, life: f64, periods: f64) -> Option<f64> {
    // Once it is faster it stays so, thus the first such period is found
    // by halving. A period is known by the full ones before it.
    let faster = |full: f64| {
        let value = asset.free(full);
        (value - asset.salvage) / (life - full) > value * asset.share
    };
    let last = (periods.ceil() - 1.0).max(0.0);
    if last >= life || !faster(last) {
        return None;
    }
    let (mut before, mut first) = (-1.0, last);
    loop {
        let middle = ((before + first) / 2.0).ceil();
        if middle <= before || middle >= first {
            return Some(first);
        }
        if faster(middle) {
            first = middle;
        } else {
            before = middle;
        }
    }
}

/// What the French depreciation functions work from.
struct French {
    cost: f64,
    salvage: f64,
    /// Periods after the first, 0 being the first.
    period: f64,
    rate: f64,
    /// Years until the asset is written off, not counting a first one that
    /// is not full.
    life: f64,
    /// The part of a year the first period lasts.
    first: f64,
}

impl French {
    fn new(a: &Args) -> Res<French> {
        let cost = zero_or_more(a, 0)?;
        let (bought, first_end) = (day(a, 1)?, day(a, 2)?);
        let (salvage, period) = (zero_or_more(a, 3)?, zero_or_more(a, 4)?);
        let (rate, basis) = (positive(a, 5)?, basis(a, 6)?);
        if salvage >= cost || bought > first_end || basis == Basis::Actual360 {
            return Err(CellError::Num);
        }
        Ok(French {
            cost,
            salvage,
            period,
            rate,
            life: round15(1.0 / rate).ceil(),
            first: first_part(bought, first_end, basis),
        })
    }

    /// What is written off in the first period at a rate a year. If it
    /// would last no time, it is a full one.
    fn first(&self, rate: f64) -> f64 {
        let whole = self.cost * rate;
        let part = whole * self.first;
        let first = if part == 0.0 { whole } else { part };
        first.min(self.cost - self.salvage)
    }
}

/// The part of a year from the purchase to the end of the first period.
fn first_part(bought: Day, end: Day, basis: Basis) -> f64 {
    let (from, to) = match basis {
        Basis::Actual | Basis::Actual365 => (bought.without_leap_day(), end.without_leap_day()),
        _ => (bought, end),
    };
    let year = match basis {
        Basis::Actual if is_leap(bought.year()) => 366.0,
        Basis::Actual | Basis::Actual365 => 365.0,
        _ => 360.0,
    };
    basis.days(from, to) / year
}

pub(super) fn amor_linc(a: &Args) -> Res<Value> {
    let asset = French::new(a)?;
    if asset.period > asset.life {
        return Ok(0.0.into());
    }
    let first = asset.first(asset.rate);
    if asset.period == 0.0 {
        return Ok(first.into());
    }
    let each = asset.cost * asset.rate;
    // Excel lets the first part of period 1 count as nothing before it.
    let full = asset.period.floor();
    if full == 0.0 {
        return Ok(each.into());
    }
    let left = asset.cost - asset.salvage - first - (full - 1.0) * each;
    Ok(left.clamp(0.0, each).into())
}

pub(super) fn amor_degrc(a: &Args) -> Res<Value> {
    let asset = French::new(a)?;
    // The rate is raised by a factor that goes by the asset's life: French
    // law has one for 3 or 4 years, one for 5 or 6, and one for more.
    let factor = match (round15(1.0 / asset.rate), asset.life) {
        (years, life) if years < life && life <= 3.0 || years < life && life == 5.0 => {
            return Err(CellError::Num);
        }
        (_, life) if life <= 2.0 => 1.0,
        (_, life) if life <= 4.0 => 1.5,
        (_, life) if life <= 6.0 => 2.0,
        _ => 2.5,
    };
    let rate = asset.rate * factor;
    if asset.period > asset.life {
        return Ok(0.0.into());
    }
    let first = round_half_away(asset.first(rate), 0);
    if asset.period == 0.0 {
        return Ok(first.into());
    }
    let period = asset.period.floor();
    if period == 0.0 {
        return Ok(0.0.into());
    }
    // In the last period but one half of what is left is written off, and
    // in the last all of it.
    let half = asset.life - if asset.first == 0.0 { 3.0 } else { 2.0 };
    let ordinary = (period.min(half) - 1.0).max(0.0);
    let mut left = (asset.cost - first) * growth(-rate, ordinary);
    let mut lost = 0.0;
    let mut at = ordinary;
    while at < period {
        at += 1.0;
        let share = if at < half {
            rate
        } else if at == half {
            0.5
        } else {
            1.0
        };
        // Once the salvage value is reached nothing more is written off,
        // but the step that goes past it is not cut short.
        lost = if left < asset.salvage {
            0.0
        } else {
            left * share
        };
        left -= lost;
        if left <= 0.0 && at > half + 1.0 {
            break;
        }
    }
    Ok(round_half_away(lost, 0).into())
}
