//! The time between two dates, counted in several ways.

use super::plain_day;
use crate::format::{days_in_month, month_start, serial_to_date};
use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};

/// A day of the calendar in its parts.
#[derive(Clone, Copy)]
struct Day {
    serial: f64,
    year: i64,
    month: u32,
    day: u32,
}

impl Day {
    fn new(serial: f64) -> Res<Day> {
        let (year, month, day) = serial_to_date(serial).ok_or(CellError::Num)?;
        Ok(Day {
            serial,
            year,
            month,
            day,
        })
    }

    /// Whether it ends its month, which 1900-02-29 does in Excel and
    /// 1900-02-28 does not.
    fn ends_month(self) -> bool {
        match self.serial {
            59.0 => false,
            60.0 => true,
            _ => self.day == days_in_month(self.year, self.month),
        }
    }
}

/// The serial of a day counted on from the first of a month, which it may
/// go past.
fn serial(year: i64, month: u32, day: u32) -> f64 {
    month_start(year, month) + f64::from(day) - 1.0
}

pub(super) fn datedif(a: &Args) -> Res<Value> {
    let (start, end) = (Day::new(a.day(0)?)?, Day::new(a.day(1)?)?);
    let unit = a.text(2)?.to_ascii_uppercase();
    if start.serial > end.serial {
        return Err(CellError::Num);
    }
    let years = end.year - start.year;
    let months = i64::from(end.month) - i64::from(start.month);
    // A month is not complete before its day has come.
    let short = i64::from(end.day < start.day);
    let count = match unit.as_str() {
        "Y" => years - i64::from(months - short < 0),
        "M" => years * 12 + months - short,
        "D" => return Ok((end.serial - start.serial).into()),
        "YM" => (months - short).rem_euclid(12),
        "YD" => return Ok(without_years(start, end).into()),
        "MD" if short == 0 => i64::from(end.day - start.day),
        "MD" => {
            // From the start's day in the month before the end's. Where
            // that month has no such day it runs over into the end's, and
            // the result may even be negative: Excel's own known fault.
            let (year, month) = match end.month {
                1 => (end.year - 1, 12),
                month => (end.year, month - 1),
            };
            return Ok((end.serial - serial(year, month, start.day)).into());
        }
        _ => return Err(CellError::Num),
    };
    Ok((count as f64).into())
}

/// DATEDIF's "YD": the days to the end's month and day in the start's
/// year, or in the next if they came before it.
fn without_years(start: Day, end: Day) -> f64 {
    let next = (end.month, end.day) < (start.month, start.day);
    let days = serial(start.year + i64::from(next), end.month, end.day) - start.serial;
    // Excel is one short here in the weeks around the day that never was.
    if start.serial <= 60.0 && end.year > 1900 && end.month == 3 && end.day < start.day {
        days - 1.0
    } else {
        days
    }
}

/// The days between two dates in a year of 360, by their days of the
/// month as a convention has changed them.
fn by_360(start: Day, end: Day, (from, to): (u32, u32)) -> f64 {
    let months = (end.year - start.year) * 12 + i64::from(end.month) - i64::from(start.month);
    (months * 30 + i64::from(to) - i64::from(from)) as f64
}

fn european(start: Day, end: Day) -> f64 {
    by_360(start, end, (start.day.min(30), end.day.min(30)))
}

pub(super) fn days360(a: &Args) -> Res<Value> {
    let (start, end) = (Day::new(a.day(0)?)?, Day::new(a.day(1)?)?);
    if a.truth_or(2, false)? {
        return Ok(european(start, end).into());
    }
    let from = if start.ends_month() { 30 } else { start.day };
    let to = if from == 30 { end.day.min(30) } else { end.day };
    Ok(by_360(start, end, (from, to)).into())
}

pub(super) fn yearfrac(a: &Args) -> Res<Value> {
    let (one, other) = (plain_day(a.value(0))?, plain_day(a.value(1))?);
    let basis = a.int_or(2, 0.0)?;
    let (start, end) = (Day::new(one.min(other))?, Day::new(one.max(other))?);
    let days = end.serial - start.serial;
    let part = match basis {
        _ if !(0.0..5.0).contains(&basis) => return Err(CellError::Num),
        0.0 => american(start, end) / 360.0,
        1.0 => days / year_length(start, end),
        2.0 => days / 360.0,
        3.0 => days / 365.0,
        _ => european(start, end) / 360.0,
    };
    Ok(part.into())
}

/// YEARFRAC's own American rule, which is not DAYS360's: the end of
/// February counts as a 30th, but does not then bring a 31st to 30.
fn american(start: Day, end: Day) -> f64 {
    if start.serial == end.serial {
        return 0.0;
    }
    let february = |day: Day| day.month == 2 && day.ends_month();
    let to = match end.day {
        31 if start.day >= 30 => 30,
        _ if february(start) && february(end) => 30,
        day => day,
    };
    let from = if february(start) {
        30
    } else {
        start.day.min(30)
    };
    by_360(start, end, (from, to))
}

/// How long YEARFRAC takes the year to be for basis 1. Worked out from
/// Excel's results by David A. Wheeler for OpenFormula.
fn year_length(start: Day, end: Day) -> f64 {
    let is_leap = |year: i64| days_in_month(year, 2) == 29;
    let within_a_year = start.year == end.year
        || (start.year + 1 == end.year && (end.month, end.day) <= (start.month, start.day));
    if !within_a_year {
        // As long as the years they touch are on average.
        let leap = (start.year..=end.year)
            .filter(|year| is_leap(*year))
            .count();
        return 365.0 + leap as f64 / (end.year - start.year + 1) as f64;
    }
    let has_leap_day = if start.year == end.year {
        is_leap(start.year)
    } else {
        (is_leap(start.year) && start.month <= 2)
            || (is_leap(end.year) && (end.month, end.day) >= (2, 29))
    };
    if has_leap_day { 366.0 } else { 365.0 }
}
