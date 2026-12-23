//! Reading dates and times.

use super::{Reading, Scan};
use crate::format::{date_to_serial, days_in_month, serial_to_date};
use crate::formula::clock;

/// A date, a time or both, in either order.
pub(super) fn moment(chars: &[char]) -> Option<Reading> {
    let mut scan = Scan::new(chars);
    let reading = |day: Option<&Day>, time: f64, format| {
        Some(Reading {
            value: day.map_or(0.0, |day| day.serial) + time,
            time: Some(time.fract()),
            format: Some(format),
            no_year: day.is_some_and(|day| day.no_year),
        })
    };
    if let Some(day) = scan.attempt(day) {
        if scan.done() {
            return reading(Some(&day), 0.0, day.format);
        }
        let parted = scan.spaces() || scan.eat('T') || scan.eat('t');
        // 2024年1月15日8时30分
        if !parted && !matches!(chars.get(scan.at - 1), Some('日' | '号')) {
            return None;
        }
        let time = time(&mut scan)?;
        if !scan.done() {
            return None;
        }
        // 24:00 is the next day's midnight.
        return reading(Some(&day), time.days, day.with_time);
    }
    let time = time(&mut scan)?;
    if scan.done() {
        return reading(None, time.days, time.format);
    }
    if !scan.spaces() {
        return None;
    }
    let day = day(&mut scan)?;
    if !scan.done() {
        return None;
    }
    reading(Some(&day), time.days, day.with_time)
}

struct Day {
    serial: f64,
    format: &'static str,
    /// The format if a time comes with it.
    with_time: &'static str,
    /// Whether nothing in it is sure to be a year.
    no_year: bool,
}

const WITH_SLASHES: &str = "yyyy/m/d h:mm";
const WITH_DASHES: &str = "yyyy-mm-dd h:mm";

fn day(scan: &mut Scan) -> Option<Day> {
    if scan.peek().is_some_and(|c| c.is_ascii_digit()) {
        scan.attempt(chinese_day)
            .or_else(|| scan.attempt(numbered_day))
            .or_else(|| scan.attempt(named_day))
    } else {
        named_day(scan)
    }
}

/// `2024年1月15日`, `2024年1月` and `1月15日`.
fn chinese_day(scan: &mut Scan) -> Option<Day> {
    let (first, length) = scan.small()?;
    scan.spaces();
    let (year, month) = if scan.eat('年') {
        scan.spaces();
        let (month, _) = scan.small()?;
        scan.spaces();
        if !scan.eat('月') {
            return None;
        }
        (Some(full_year(first, length)?), month)
    } else if scan.eat('月') {
        (None, first)
    } else {
        return None;
    };
    let date = scan.attempt(|scan| {
        scan.spaces();
        let (date, _) = scan.small()?;
        scan.spaces();
        (scan.eat('日') || scan.eat('号')).then_some(date)
    });
    let format = match (year, date) {
        (Some(_), Some(_)) => "yyyy\"年\"m\"月\"d\"日\"",
        (Some(_), None) => "yyyy\"年\"m\"月\"",
        (None, Some(_)) => "m\"月\"d\"日\"",
        (None, None) => return None,
    };
    Some(Day {
        serial: serial(year, month, date.unwrap_or(1))?,
        format,
        with_time: WITH_SLASHES,
        no_year: year.is_none(),
    })
}

/// `2024/1/15`, `24-1-15`, `1/15/2024`, `1/15` and `2024/1`.
fn numbered_day(scan: &mut Scan) -> Option<Day> {
    let (first, first_length) = scan.small()?;
    scan.spaces();
    let separator = scan.peek().filter(|c| matches!(c, '-' | '/'))?;
    scan.at += 1;
    scan.spaces();
    let (second, second_length) = scan.small()?;
    let third = scan.attempt(|scan| {
        scan.spaces();
        if !scan.eat(separator) {
            return None;
        }
        scan.spaces();
        scan.small()
    });
    let no_year = third.is_none() && first_length != 4 && second_length != 4;
    let (serial, format) = match third {
        Some((year, 4)) if first_length <= 2 => (
            serial(Some(full_year(year, 4)?), first, second)?,
            whole_format(separator),
        ),
        // Years come first in China, also those of two digits.
        Some((date, _)) => (
            serial(Some(full_year(first, first_length)?), second, date)?,
            whole_format(separator),
        ),
        None if first_length == 4 => (serial(Some(full_year(first, 4)?), second, 1)?, "mmm-yy"),
        None if second_length == 4 => (serial(Some(full_year(second, 4)?), first, 1)?, "mmm-yy"),
        None => (serial(None, first, second)?, "m\"月\"d\"日\""),
    };
    Some(Day {
        serial,
        format,
        with_time: if separator == '-' {
            WITH_DASHES
        } else {
            WITH_SLASHES
        },
        no_year,
    })
}

fn whole_format(separator: char) -> &'static str {
    if separator == '-' {
        "yyyy-mm-dd"
    } else {
        "yyyy/m/d"
    }
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// A month's English name, in full or its first three letters.
fn month_name(scan: &mut Scan) -> Option<u32> {
    let month = MONTHS.iter().position(|name| {
        scan.eat_word(name)
            || (*name == "september" && scan.eat_word("sept"))
            || scan.eat_word(&name[..3])
    })?;
    if scan.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    Some(month as u32 + 1)
}

/// `15-Jan-2024`, `Jan 15, 2024`, `15 Jan`, `Jan 2024`. Excel needs
/// nothing between the parts, which is how it takes `MARCH1` for a date.
fn named_day(scan: &mut Scan) -> Option<Day> {
    // A number after what may part it from the last, unless it is a time.
    let next = |scan: &mut Scan| {
        scan.attempt(|scan| {
            scan.spaces();
            if matches!(scan.peek(), Some('-' | '/' | ',')) {
                scan.at += 1;
                scan.spaces();
            }
            let number = scan.small()?;
            let mut after = *scan;
            after.spaces();
            (after.peek() != Some(':')).then_some(number)
        })
    };
    let before = scan.small();
    if before.is_some() {
        scan.spaces();
        if matches!(scan.peek(), Some('-' | '/')) {
            scan.at += 1;
            scan.spaces();
        }
    }
    let month = month_name(scan)?;
    let after = next(scan);
    let (year, date, format) = match (before, after) {
        (Some((year, 4)), Some((date, 1 | 2))) => (Some((year, 4)), date, "d-mmm-yy"),
        (Some((year, 4)), None) => (Some((year, 4)), 1, "mmm-yy"),
        (Some((date, _)), Some(year)) => (Some(year), date, "d-mmm-yy"),
        (Some((date, _)), None) => (None, date, "d-mmm"),
        (None, Some((year, 4))) => (Some((year, 4)), 1, "mmm-yy"),
        (None, Some((date, length))) => match next(scan) {
            Some(year) => (Some(year), date, "d-mmm-yy"),
            // Jan-15 is a day, but Jan-50 the first of 1950.
            None if date > 31 => (Some((date, length)), 1, "mmm-yy"),
            None => (None, date, "d-mmm"),
        },
        (None, None) => return None,
    };
    let no_year =
        format == "d-mmm" || matches!(year, Some((_, length)) if length < 4 && format == "mmm-yy");
    let year = match year {
        Some((year, length)) => Some(full_year(year, length)?),
        None => None,
    };
    Some(Day {
        serial: serial(year, month, date)?,
        format,
        with_time: WITH_SLASHES,
        no_year,
    })
}

/// A year in full: those of one or two digits are 1930 to 2029.
fn full_year(year: u32, length: usize) -> Option<i64> {
    match length {
        1 | 2 if year < 30 => Some(i64::from(year) + 2000),
        1 | 2 => Some(i64::from(year) + 1900),
        4 if year >= 1900 => Some(i64::from(year)),
        _ => None,
    }
}

/// A date's serial number, in this year if none is given; `None` for a
/// date that is not in the calendar.
fn serial(year: Option<i64>, month: u32, date: u32) -> Option<f64> {
    let year = match year {
        Some(year) => year,
        None => serial_to_date(clock::now())?.0,
    };
    // The day that never was can be read like any other.
    if (year, month, date) == (1900, 2, 29) {
        return Some(60.0);
    }
    if !(1..=12).contains(&month) || !(1..=days_in_month(year, month)).contains(&date) {
        return None;
    }
    date_to_serial(year, i64::from(month), i64::from(date))
}

struct Time {
    /// In parts of a day.
    days: f64,
    format: &'static str,
}

/// `8:30`, `8:30:15.5`, `8:30 PM`, `下午8:30`, `8时30分`.
fn time(scan: &mut Scan) -> Option<Time> {
    let chinese_half = if scan.eat_word("上午") {
        Some(0)
    } else if scan.eat_word("下午") {
        Some(12)
    } else {
        None
    };
    scan.spaces();
    let clock = clock_time(scan)?;
    let half = match chinese_half {
        Some(half) => Some(half),
        None => scan.attempt(half_after),
    };
    let Clock {
        mut hours,
        minutes,
        seconds,
        millis,
        style,
    } = clock;
    // Of the parts only one may be more than a clock shows, so that 25:30
    // and 0:90 are times.
    let over = [hours > 23, minutes > 59, seconds > 59];
    if over.iter().filter(|over| **over).count() > 1 {
        return None;
    }
    if let Some(half) = half {
        if hours > 12 || over[1] || over[2] {
            return None;
        }
        hours = hours % 12 + half;
    } else if style == Style::Hour {
        // `8` alone is a number.
        return None;
    }
    let total = (u64::from(hours) * 3600 + u64::from(minutes) * 60 + u64::from(seconds)) * 1000
        + u64::from(millis);
    let days = total as f64 / 86_400_000.0;
    let format = match (style, chinese_half, half) {
        _ if days >= 1.0 => "[h]:mm:ss",
        (Style::Chinese(false), None, _) => "h\"时\"mm\"分\"",
        (Style::Chinese(true), None, _) => "h\"时\"mm\"分\"ss\"秒\"",
        (Style::Chinese(false), ..) => "上午/下午h\"时\"mm\"分\"",
        (Style::Chinese(true), ..) => "上午/下午h\"时\"mm\"分\"ss\"秒\"",
        (Style::Seconds, Some(_), _) => "上午/下午h:mm:ss",
        (_, Some(_), _) => "上午/下午h:mm",
        (Style::Seconds, _, Some(_)) => "h:mm:ss AM/PM",
        (_, _, Some(_)) => "h:mm AM/PM",
        (Style::Parts, ..) => "mm:ss.0",
        (Style::Seconds, ..) => "h:mm:ss",
        _ => "h:mm",
    };
    Some(Time { days, format })
}

/// ` AM`, ` pm`, ` p`: the hours it adds. Excel wants the space.
fn half_after(scan: &mut Scan) -> Option<u32> {
    if !scan.spaces() {
        return None;
    }
    let half = if scan.eat_word("a") {
        0
    } else if scan.eat_word("p") {
        12
    } else {
        return None;
    };
    scan.eat_word("m");
    (scan.done() || scan.peek() == Some(' ')).then_some(half)
}

/// How a time is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    /// `8`, a time only with a half of the day.
    Hour,
    Minutes,
    Seconds,
    /// With parts of a second.
    Parts,
    /// `8时30分`, with seconds or not.
    Chinese(bool),
}

struct Clock {
    hours: u32,
    minutes: u32,
    seconds: u32,
    millis: u32,
    style: Style,
}

fn clock_time(scan: &mut Scan) -> Option<Clock> {
    // 0008 is no hour, as in Excel.
    let part = |scan: &mut Scan| {
        scan.small()
            .filter(|(n, length)| *length <= 2 || *n >= 10u32.pow(*length as u32 - 1))
            .map(|(n, _)| n)
    };
    let first = part(scan)?;
    let mut clock = Clock {
        hours: first,
        minutes: 0,
        seconds: 0,
        millis: 0,
        style: Style::Hour,
    };
    if scan.eat('时') {
        clock.style = Style::Chinese(false);
        let unit = |scan: &mut Scan, unit: char| {
            scan.attempt(|scan| {
                let n = part(scan)?;
                scan.eat(unit).then_some(n)
            })
        };
        if let Some(minutes) = unit(scan, '分') {
            clock.minutes = minutes;
            if let Some(seconds) = unit(scan, '秒') {
                clock.seconds = seconds;
                clock.style = Style::Chinese(true);
            }
        }
        return Some(clock);
    }
    let colon = |scan: &mut Scan| {
        scan.attempt(|scan| {
            scan.spaces();
            scan.eat(':').then(|| scan.spaces())
        })
        .is_some()
    };
    if !colon(scan) {
        return Some(clock);
    }
    clock.style = Style::Minutes;
    // `8:` is eight o'clock.
    let Some(second) = scan.attempt(part) else {
        return Some(clock);
    };
    clock.minutes = second;
    if let Some(millis) = scan.attempt(millis) {
        // 10:20.5 is minutes and seconds.
        clock.hours = 0;
        (clock.minutes, clock.seconds) = (first, second);
        clock.millis = millis;
        clock.style = Style::Parts;
        return Some(clock);
    }
    if colon(scan)
        && let Some(third) = scan.attempt(part)
    {
        clock.seconds = third;
        clock.style = Style::Seconds;
        if let Some(millis) = scan.attempt(millis) {
            clock.millis = millis;
            clock.style = Style::Parts;
        }
    }
    Some(clock)
}

/// `.5` after seconds, in thousandths.
fn millis(scan: &mut Scan) -> Option<u32> {
    scan.spaces();
    if !scan.eat('.') {
        return None;
    }
    scan.spaces();
    let digits = scan.digits();
    let digit = |at: usize| digits.get(at).and_then(|c| c.to_digit(10)).unwrap_or(0);
    let millis = digit(0) * 100 + digit(1) * 10 + digit(2);
    Some(millis + u32::from(digit(3) >= 5))
}
