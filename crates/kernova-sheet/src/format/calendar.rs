//! Excel's date serial numbers. A workbook counts its days from 1900 or,
//! as Excel on the Mac once did, from 1904; [`Dates`] says which while its
//! dates are read and written.

use std::cell::Cell;

thread_local! {
    static FROM_1904: Cell<bool> = const { Cell::new(false) };
}

/// How many days later 1904 begins.
const LATER: i64 = 1462;

/// Until it is dropped, dates on this thread are those of a workbook that
/// counts from 1904, or from 1900.
#[must_use = "only holds while it is kept"]
pub struct Dates {
    before: bool,
}

impl Dates {
    pub fn from_1904(from_1904: bool) -> Dates {
        Dates {
            before: FROM_1904.replace(from_1904),
        }
    }
}

impl Drop for Dates {
    fn drop(&mut self) {
        FROM_1904.set(self.before);
    }
}

/// What a day's number is short of the one it has counted from 1900.
fn short() -> i64 {
    if FROM_1904.get() { LATER } else { 0 }
}

/// Whether days before the first are written with a minus, as Excel does
/// only when it counts from 1904.
pub(super) fn takes_negatives() -> bool {
    FROM_1904.get()
}

/// The number of the last day there is.
pub(crate) fn last_day() -> f64 {
    LAST_DAY - short() as f64
}

/// The last day of Excel's calendar, 9999-12-31.
const LAST_DAY: f64 = 2_958_465.0;

/// Excel's day 0: 1899-12-31, counted so that 1900-02-29, a day that never
/// was, is serial 60.
pub fn date_to_serial(year: i64, month: i64, day: i64) -> Option<f64> {
    // Days from 1899-12-31 by the proleptic Gregorian calendar.
    let days = days_from_civil(year, month, day) - days_from_civil(1899, 12, 31);
    // Excel counts 1900-02-29.
    let serial = if days >= 60 { days + 1 } else { days } - short();
    (0..=2_958_465 - short())
        .contains(&serial)
        .then_some(serial as f64)
}

/// The serial of the first day of a month, `month` from 1 to 12. It goes on
/// below 0 for the months before Excel's calendar, from which days may be
/// counted into it.
pub(crate) fn month_start(year: i64, month: u32) -> f64 {
    let days = days_from_civil(year, i64::from(month), 1) - days_from_civil(1899, 12, 31);
    (if days >= 60 { days + 1 } else { days } - short()) as f64
}

/// The date of a serial: `(year, month, day)`. Serial 0 is 1900-01-00 and
/// 60 is 1900-02-29, as in Excel.
pub fn serial_to_date(serial: f64) -> Option<(i64, u32, u32)> {
    if !serial.is_finite() || serial < 0.0 || serial >= last_day() + 1.0 {
        return None;
    }
    let days = serial.floor() as i64 + short();
    match days {
        0 => return Some((1900, 1, 0)),
        60 => return Some((1900, 2, 29)),
        _ => {}
    }
    let days = if days > 60 { days - 1 } else { days };
    Some(civil_from_days(days_from_civil(1899, 12, 31) + days))
}

/// The time of day of a serial: `(hour, minute, second, fraction)`.
pub fn serial_to_time(serial: f64) -> (u32, u32, u32, f64) {
    let fraction = serial - serial.floor();
    let total = fraction * 86_400.0;
    let seconds = (total + 1e-6).floor();
    let rest = (total - seconds).max(0.0);
    let s = seconds as u64;
    (
        ((s / 3600) % 24) as u32,
        ((s / 60) % 60) as u32,
        (s % 60) as u32,
        rest,
    )
}

/// A serial's day and its time of day in parts of a second, `10^places` of
/// them, rounded to the nearest: what Excel's time formats and HOUR, MINUTE
/// and SECOND go by. A time that rounds up to midnight is the next day's.
pub(crate) fn clock(serial: f64, places: u32) -> (f64, u64) {
    let day = serial.floor();
    let whole = 86_400 * 10u64.pow(places);
    let parts = ((serial - day) * whole as f64).round() as u64;
    // The calendar ends with its last day.
    if parts >= whole && day < last_day() {
        (day + 1.0, 0)
    } else {
        (day, parts.min(whole - 1))
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Days in a month of the proleptic Gregorian calendar.
pub fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        _ => 28,
    }
}

/// The day of the week of a serial, 0 for Sunday to 6 for Saturday. Excel
/// counts the weeks on through the day that never was, so its days before
/// March 1900 are each called what the day before them was.
pub fn weekday(serial: f64) -> Option<u32> {
    serial_to_date(serial)?;
    Some((serial.floor() as i64 + short() + 6).rem_euclid(7) as u32)
}

/// How many days after a Monday a day is.
pub(crate) fn from_monday(serial: f64) -> f64 {
    (serial + short() as f64 + 5.0).rem_euclid(7.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serials_count_the_day_that_never_was() {
        assert_eq!(date_to_serial(1900, 1, 1), Some(1.0));
        assert_eq!(date_to_serial(1900, 2, 28), Some(59.0));
        assert_eq!(date_to_serial(1900, 3, 1), Some(61.0));
        assert_eq!(date_to_serial(2024, 1, 15), Some(45306.0));
        assert_eq!(serial_to_date(45306.0), Some((2024, 1, 15)));
        assert_eq!(serial_to_date(60.0), Some((1900, 2, 29)));
        assert_eq!(serial_to_date(61.0), Some((1900, 3, 1)));
        assert_eq!(serial_to_date(LAST_DAY + 0.5), Some((9999, 12, 31)));
        assert_eq!(serial_to_date(LAST_DAY + 1.0), None);
        assert_eq!(serial_to_date(-0.1), None);
    }

    #[test]
    fn weeks_run_on_through_it() {
        assert_eq!(weekday(0.0), Some(6));
        assert_eq!(weekday(1.0), Some(0));
        assert_eq!(weekday(60.0), Some(3));
        assert_eq!(weekday(45306.0), Some(1));
    }

    #[test]
    fn days_may_be_counted_from_1904() {
        let from_1904 = Dates::from_1904(true);
        assert_eq!(serial_to_date(0.0), Some((1904, 1, 1)));
        assert_eq!(date_to_serial(1904, 1, 1), Some(0.0));
        assert_eq!(date_to_serial(1903, 12, 31), None);
        assert_eq!(date_to_serial(2024, 1, 15), Some(45306.0 - 1462.0));
        assert_eq!(serial_to_date(last_day()), Some((9999, 12, 31)));
        assert_eq!(serial_to_date(last_day() + 1.0), None);
        // A Friday.
        assert_eq!((weekday(0.0), from_monday(0.0)), (Some(5), 4.0));
        {
            let _from_1900 = Dates::from_1904(false);
            assert_eq!(date_to_serial(1900, 1, 1), Some(1.0));
        }
        assert_eq!(month_start(1904, 2), 31.0);
        drop(from_1904);
        assert_eq!(date_to_serial(1904, 1, 1), Some(1462.0));
    }

    #[test]
    fn times_round_to_the_part_shown() {
        assert_eq!(clock(1.5, 0), (1.0, 43_200));
        // 23:59:59.7
        assert_eq!(clock(1.0 - 0.3 / 86_400.0, 0), (1.0, 0));
        assert_eq!(clock(1.0 - 0.3 / 86_400.0, 1), (0.0, 863_997));
        assert_eq!(clock(LAST_DAY + 0.999_999_9, 0), (LAST_DAY, 86_399));
    }
}
