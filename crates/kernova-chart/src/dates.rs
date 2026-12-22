//! Dates as numbers, as spreadsheets count them.

use crate::model::TimeUnit;

/// Days between the two ways of counting.
const FROM_1904: i64 = 1462;

/// The year, month and day of a serial number.
pub fn civil(serial: f64, date1904: bool) -> (i64, u32, u32) {
    let mut days = serial.floor() as i64 + if date1904 { FROM_1904 } else { 0 };
    // 1900 had no February 29th, though the count has one.
    if days < 60 {
        days += 1;
    }
    // Days from 0000-03-01, by Howard Hinnant's algorithm.
    let z = days - 25_569 + 719_468;
    let era = z.div_euclid(146_097);
    let day = z.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let date = (of_year - (153 * month + 2) / 5 + 1) as u32;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + i64::from(month <= 2), month as u32, date)
}

/// The serial number of a day.
pub fn serial(year: i64, month: u32, day: u32, date1904: bool) -> f64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let month = i64::from(month);
    let from_march = if month > 2 { month - 3 } else { month + 9 };
    let of_year = (153 * from_march + 2) / 5 + i64::from(day) - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let mut serial = days - 719_468 + 25_569;
    if serial <= 60 {
        serial -= 1;
    }
    (serial - if date1904 { FROM_1904 } else { 0 }) as f64
}

/// How many whole units a date is after year 0: what places it on a date
/// axis.
pub fn step(serial: f64, unit: TimeUnit, date1904: bool) -> i64 {
    match unit {
        TimeUnit::Days => serial.floor() as i64,
        TimeUnit::Months => {
            let (year, month, _) = civil(serial, date1904);
            year * 12 + i64::from(month) - 1
        }
        TimeUnit::Years => civil(serial, date1904).0,
    }
}

/// The serial number of the first day of a step.
pub fn of_step(step: i64, unit: TimeUnit, date1904: bool) -> f64 {
    match unit {
        TimeUnit::Days => step as f64,
        TimeUnit::Months => serial(
            step.div_euclid(12),
            step.rem_euclid(12) as u32 + 1,
            1,
            date1904,
        ),
        TimeUnit::Years => serial(step, 1, 1, date1904),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_numbers_go_both_ways() {
        assert_eq!(civil(1.0, false), (1900, 1, 1));
        assert_eq!(civil(61.0, false), (1900, 3, 1));
        assert_eq!(civil(46_378.0, false), (2026, 12, 22));
        assert_eq!(serial(2026, 12, 22, false), 46_378.0);
        assert_eq!(civil(0.0, true), (1904, 1, 1));
        for day in [1.0, 59.0, 61.0, 36_585.0, 50_000.0] {
            let (year, month, date) = civil(day, false);
            assert_eq!(serial(year, month, date, false), day);
        }
    }

    #[test]
    fn months_are_steps() {
        let january = step(serial(2026, 1, 31, false), TimeUnit::Months, false);
        let march = step(serial(2026, 3, 1, false), TimeUnit::Months, false);
        assert_eq!(march - january, 2);
        let first = of_step(march, TimeUnit::Months, false);
        assert_eq!(civil(first, false), (2026, 3, 1));
    }
}
