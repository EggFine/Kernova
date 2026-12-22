//! Dates and the five ways securities count the days between them.

use crate::CellError;
use crate::format::{date_to_serial, serial_to_date};
use crate::formula::value::Res;

/// A date, with the serial number Excel gives it. Later dates are greater.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Day {
    serial: i64,
    year: i64,
    month: i64,
    day: i64,
}

impl Day {
    /// The date of a serial number, its time of day dropped.
    pub fn new(serial: f64) -> Res<Day> {
        let serial = serial.trunc();
        let (year, month, day) = serial_to_date(serial).ok_or(CellError::Num)?;
        Ok(Day {
            serial: serial as i64,
            year,
            month: month.into(),
            day: day.into(),
        })
    }

    fn of(year: i64, month: i64, day: i64) -> Res<Day> {
        // Counted on from the first of the month, so that 1900-02-29, which
        // only Excel has, comes out right.
        let first = date_to_serial(year, month, 1).ok_or(CellError::Num)?;
        Ok(Day {
            serial: first as i64 + day - 1,
            year,
            month,
            day,
        })
    }

    pub fn serial(self) -> f64 {
        self.serial as f64
    }

    pub fn year(self) -> i64 {
        self.year
    }

    /// Months since year 0.
    pub fn months(self) -> i64 {
        self.year * 12 + self.month - 1
    }

    /// Whether it is the last day of its month.
    pub fn ends_month(self) -> bool {
        self.day == days_in_month(self.year, self.month)
    }

    pub fn is_30th_of_31(self) -> bool {
        self.day == 30 && days_in_month(self.year, self.month) == 31
    }

    fn ends_february(self) -> bool {
        self.month == 2 && self.ends_month()
    }

    /// The same day `months` later, or the last day of a month too short
    /// for it, or in any case the last day if `at_end`.
    pub fn after_months(self, months: i64, at_end: bool) -> Res<Day> {
        let months = self.months() + months;
        let (year, month) = (months.div_euclid(12), months.rem_euclid(12) + 1);
        let last = days_in_month(year, month);
        Day::of(year, month, if at_end { last } else { self.day.min(last) })
    }

    /// The day before a February 29.
    pub fn without_leap_day(self) -> Day {
        if self.month == 2 && self.day == 29 {
            Day {
                serial: self.serial - 1,
                day: 28,
                ..self
            }
        } else {
            self
        }
    }

    /// The days from this date to another.
    pub fn until(self, end: Day) -> f64 {
        (end.serial - self.serial) as f64
    }
}

pub(super) fn is_leap(year: i64) -> bool {
    // Excel takes 1900 for a leap year, as Lotus 1-2-3 did.
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) || year == 1900
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// How days are counted: the `basis` argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Basis {
    /// 0: every month has 30 days, the United States' way.
    Us30,
    /// 1: the days there are, and years as long as they are.
    Actual,
    /// 2: the days there are, and years of 360.
    Actual360,
    /// 3: the days there are, and years of 365.
    Actual365,
    /// 4: every month has 30 days, the European way.
    Euro30,
}

impl Basis {
    pub fn new(number: f64) -> Res<Basis> {
        match number.trunc() {
            0.0 => Ok(Basis::Us30),
            1.0 => Ok(Basis::Actual),
            2.0 => Ok(Basis::Actual360),
            3.0 => Ok(Basis::Actual365),
            4.0 => Ok(Basis::Euro30),
            _ => Err(CellError::Num),
        }
    }

    /// The days from `start` to `end`.
    pub fn days(self, start: Day, end: Day) -> f64 {
        match self {
            Basis::Us30 => us_days(start, end, false),
            Basis::Euro30 => {
                let day = |day: Day| Day {
                    day: day.day.min(30),
                    ..day
                };
                days_360(day(start), day(end))
            }
            _ => start.until(end),
        }
    }

    /// The length of the year that the days from `start` to `end` are a
    /// part of.
    pub fn year(self, start: Day, end: Day) -> f64 {
        match self {
            Basis::Us30 | Basis::Actual360 | Basis::Euro30 => 360.0,
            Basis::Actual365 => 365.0,
            Basis::Actual => actual_year(start, end),
        }
    }

    /// The length a period between coupons has by definition, if it does
    /// not depend on the period.
    pub fn period(self, frequency: f64) -> Option<f64> {
        match self {
            Basis::Us30 | Basis::Actual360 | Basis::Euro30 => Some(360.0 / frequency),
            Basis::Actual365 => Some(365.0 / frequency),
            Basis::Actual => None,
        }
    }
}

fn days_360(start: Day, end: Day) -> f64 {
    ((end.months() - start.months()) * 30 + end.day - start.day) as f64
}

/// The days of the US 30/360 count as Excel has it: the 31st is the 30th
/// at the end only if the start is on the 30th or later, and the end of
/// February is the 30th at the end only if it is so at the start. Where a
/// whole period between coupons is measured (`whole`), both ends are taken
/// for the 30th in any case.
pub(super) fn us_days(start: Day, end: Day, whole: bool) -> f64 {
    let (mut from, mut to) = (start, end);
    if end.ends_february() && (start.ends_february() || whole) {
        to.day = 30;
    }
    if to.day == 31 && (start.day >= 30 || whole) {
        to.day = 30;
    }
    if start.day == 31 || start.ends_february() {
        from.day = 30;
    }
    days_360(from, to)
}

/// The length of a year for the actual/actual count: 365 or 366 within a
/// year, and beyond that the mean of all calendar years touched.
fn actual_year(start: Day, end: Day) -> f64 {
    let (from, to) = (start.year, end.year);
    let within_year =
        from == to || to == from + 1 && (start.month, start.day) >= (end.month, end.day);
    if !within_year {
        let leaps = (from..=to).filter(|year| is_leap(*year)).count() as f64;
        return 365.0 + leaps / (to - from + 1) as f64;
    }
    let leap_day_between = if from == to {
        is_leap(from)
    } else {
        is_leap(from) && start.month <= 2 || is_leap(to) && end.month > 2
    };
    let leap = leap_day_between || (end.month, end.day) == (2, 29);
    if leap { 366.0 } else { 365.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(year: i64, month: i64, day: i64) -> Day {
        Day::of(year, month, day).unwrap()
    }

    #[test]
    fn the_day_only_excel_has() {
        let leap = day(1900, 2, 29);
        assert_eq!(leap.serial(), 60.0);
        assert_eq!(Day::new(60.9).unwrap(), leap);
        assert_eq!(day(1900, 1, 31).after_months(1, false).unwrap(), leap);
        assert_eq!(leap.until(day(1900, 3, 1)), 1.0);
        assert!(day(1900, 1, 1).after_months(-1, false).is_err());
        assert!(day(9999, 12, 31).after_months(1, true).is_err());
    }

    #[test]
    fn months_later() {
        let end = day(2008, 8, 31);
        assert_eq!(end.after_months(-6, false).unwrap(), day(2008, 2, 29));
        assert_eq!(end.after_months(-3, false).unwrap(), day(2008, 5, 31));
        let end = day(2008, 2, 29);
        assert_eq!(end.after_months(-6, false).unwrap(), day(2007, 8, 29));
        assert_eq!(end.after_months(-6, true).unwrap(), day(2007, 8, 31));
    }

    #[test]
    fn thirty_day_months() {
        let count = |a, b| Basis::Us30.days(a, b);
        assert_eq!(count(day(2023, 1, 15), day(2023, 3, 31)), 76.0);
        assert_eq!(count(day(2023, 1, 30), day(2023, 3, 31)), 60.0);
        assert_eq!(count(day(2023, 2, 28), day(2023, 3, 31)), 31.0);
        assert_eq!(count(day(2023, 2, 28), day(2024, 2, 29)), 360.0);
        assert_eq!(count(day(2024, 2, 28), day(2024, 2, 29)), 1.0);
        let count = |a, b| Basis::Euro30.days(a, b);
        assert_eq!(count(day(2023, 1, 15), day(2023, 3, 31)), 75.0);
        assert_eq!(count(day(2023, 2, 28), day(2023, 3, 31)), 32.0);
    }

    #[test]
    fn years_of_the_actual_count() {
        let year = |a, b| Basis::Actual.year(a, b);
        assert_eq!(year(day(2008, 3, 1), day(2008, 4, 1)), 366.0);
        assert_eq!(year(day(2007, 3, 1), day(2008, 2, 28)), 365.0);
        assert_eq!(year(day(2007, 3, 1), day(2008, 2, 29)), 366.0);
        assert_eq!(year(day(2008, 3, 1), day(2009, 3, 1)), 365.0);
        assert_eq!(year(day(2008, 1, 1), day(2009, 1, 2)), 365.5);
        assert_eq!(year(day(2007, 1, 1), day(2010, 1, 2)), 365.25);
    }
}
