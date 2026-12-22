//! Weeks and working days.

use super::plain_day;
use crate::format::{LAST_DAY, month_start, serial_to_date};
use crate::formula::eval::{Calc, Item};
use crate::formula::functions::Args;
use crate::formula::value::{Res, Val, to_number};
use crate::{CellError, Value};

/// The day of the week, 0 for Monday to 6 for Sunday, as Excel's calendar
/// has them.
fn from_monday(serial: f64) -> f64 {
    (serial + 5.0).rem_euclid(7.0)
}

/// The day a week starts with by the codes 11 to 17, 0 for Monday.
fn week_start(code: f64) -> Option<f64> {
    (11.0..=17.0).contains(&code).then_some(code - 11.0)
}

pub(super) fn weekday(a: &Args) -> Res<Value> {
    let serial = a.day(0)?;
    let (start, first) = match a.int_or(1, 1.0)? {
        1.0 => (6.0, 1.0),
        2.0 => (0.0, 1.0),
        3.0 => (0.0, 0.0),
        code => (week_start(code).ok_or(CellError::Num)?, 1.0),
    };
    Ok(((from_monday(serial) - start).rem_euclid(7.0) + first).into())
}

pub(super) fn weeknum(a: &Args) -> Res<Value> {
    let serial = plain_day(a.value(0))?;
    let start = match a.int_or(1, 1.0)? {
        1.0 => 6.0,
        2.0 => 0.0,
        21.0 => return Ok(iso_week(serial).into()),
        code => week_start(code).ok_or(CellError::Num)?,
    };
    let (year, ..) = serial_to_date(serial).ok_or(CellError::Num)?;
    let new_year = month_start(year, 1);
    let first_week = new_year - (from_monday(new_year) - start).rem_euclid(7.0);
    Ok((((serial - first_week) / 7.0).floor() + 1.0).into())
}

/// The ISO week of a day: that of its week's Thursday, counted from the
/// start of the Thursday's year.
pub(super) fn iso_week(serial: f64) -> f64 {
    let thursday = serial - from_monday(serial) + 3.0;
    let year = match serial_to_date(thursday) {
        Some((year, ..)) => year,
        // The first days of 1900 end a week of the year before.
        None => 1899,
    };
    ((thursday - month_start(year, 1)) / 7.0).floor() + 1.0
}

/// Which days are not worked, Monday first.
type Weekend = [bool; 7];

const SATURDAY_SUNDAY: Weekend = [false, false, false, false, false, true, true];

/// The weekend of an argument, which may be left out: a code, or seven
/// characters of 0 and 1.
fn weekend(val: Option<&Val>) -> Res<Weekend> {
    let value = match val {
        None | Some(Val::Missing) => return Ok(SATURDAY_SUNDAY),
        Some(Val::V(value)) => value,
        Some(_) => return Err(CellError::Value),
    };
    match value {
        Value::Text(text) => {
            let mut days = [false; 7];
            if text.len() != 7 || !text.bytes().all(|b| matches!(b, b'0' | b'1')) {
                return Err(CellError::Value);
            }
            for (day, mark) in days.iter_mut().zip(text.bytes()) {
                *day = mark == b'1';
            }
            Ok(days)
        }
        _ => {
            let code = to_number(value)?.trunc();
            let mut days = [false; 7];
            match code {
                // Saturday and Sunday, then each a day later.
                1.0..=7.0 => {
                    let first = code as usize + 4;
                    days[first % 7] = true;
                    days[(first + 1) % 7] = true;
                }
                // Sunday alone, then Monday alone.
                11.0..=17.0 => days[(code as usize - 11 + 6) % 7] = true,
                _ => return Err(CellError::Num),
            }
            Ok(days)
        }
    }
}

/// The days that are worked: all but the weekends and the holidays.
struct Workdays {
    weekend: Weekend,
    /// In order, each once, and none of them on a weekend.
    holidays: Vec<f64>,
}

impl Workdays {
    fn new(calc: &mut Calc, weekend: Weekend, holidays: Option<&Val>) -> Res<Workdays> {
        let mut days = Vec::new();
        if let Some(val) = holidays {
            calc.go_through(std::slice::from_ref(val), &mut |item| {
                let (Item::Held(value) | Item::Given(value)) = item;
                if !value.is_empty() {
                    let day = plain_day(value)?;
                    if !weekend[from_monday(day) as usize] {
                        days.push(day);
                    }
                }
                Ok(())
            })?;
        }
        days.sort_unstable_by(f64::total_cmp);
        days.dedup();
        Ok(Workdays {
            weekend,
            holidays: days,
        })
    }

    /// How many there are from day 0 up to and with a day.
    fn up_to(&self, day: f64) -> f64 {
        let weeks = ((day + 1.0) / 7.0).floor();
        let a_week = self.weekend.iter().filter(|free| !**free).count() as f64;
        let mut count = weeks * a_week;
        let mut rest = weeks * 7.0;
        while rest <= day {
            count += f64::from(u8::from(!self.weekend[from_monday(rest) as usize]));
            rest += 1.0;
        }
        count - self.holidays.partition_point(|holiday| *holiday <= day) as f64
    }

    /// How many there are from one day to another, both counted; negative
    /// if they are the wrong way round.
    fn between(&self, start: f64, end: f64) -> f64 {
        let (low, high) = (start.min(end), start.max(end));
        let count = self.up_to(high) - self.up_to(low - 1.0);
        if start > end { -count } else { count }
    }

    /// The day some working days after another, or before it.
    fn after(&self, start: f64, days: f64) -> Res<f64> {
        if days == 0.0 {
            return Ok(start);
        }
        // The first day by whose end enough are done; going back, the last
        // before whose start few enough are.
        let wanted = if days > 0.0 {
            self.up_to(start) + days
        } else {
            self.up_to(start - 1.0) + days + 1.0
        };
        if wanted <= 0.0 || wanted > self.up_to(LAST_DAY) {
            return Err(CellError::Num);
        }
        let (mut low, mut high) = (0.0, LAST_DAY);
        while low < high {
            let middle = ((low + high) / 2.0f64).floor();
            if self.up_to(middle) >= wanted {
                high = middle;
            } else {
                low = middle + 1.0;
            }
        }
        Ok(low)
    }
}

/// A day given as one value.
fn day(vals: &[Val], i: usize) -> Res<f64> {
    match vals.get(i) {
        Some(Val::V(value)) => plain_day(value),
        _ => Ok(0.0),
    }
}

fn count(calc: &mut Calc, vals: &[Val], free: Res<Weekend>, holidays: usize) -> Res<Value> {
    let (start, end) = (day(vals, 0)?, day(vals, 1)?);
    let workdays = Workdays::new(calc, free?, vals.get(holidays))?;
    Ok(workdays.between(start, end).into())
}

pub(super) fn networkdays(calc: &mut Calc, vals: &[Val]) -> Val {
    Val::from(count(calc, vals, Ok(SATURDAY_SUNDAY), 2))
}

pub(super) fn networkdays_intl(calc: &mut Calc, vals: &[Val]) -> Val {
    Val::from(count(calc, vals, weekend(vals.get(2)), 3))
}

fn step(calc: &mut Calc, vals: &[Val], free: Res<Weekend>, holidays: usize) -> Res<Value> {
    let start = day(vals, 0)?;
    let days = match vals.get(1) {
        Some(Val::V(value)) => to_number(value)?.trunc(),
        _ => 0.0,
    };
    let free = free?;
    if free.iter().all(|free| *free) {
        return Err(CellError::Value);
    }
    let workdays = Workdays::new(calc, free, vals.get(holidays))?;
    Ok(workdays.after(start, days)?.into())
}

pub(super) fn workday(calc: &mut Calc, vals: &[Val]) -> Val {
    Val::from(step(calc, vals, Ok(SATURDAY_SUNDAY), 2))
}

pub(super) fn workday_intl(calc: &mut Calc, vals: &[Val]) -> Val {
    Val::from(step(calc, vals, weekend(vals.get(2)), 3))
}
