//! Showing values: Excel's General format, a renderer for common number
//! format codes, and Excel's date serial numbers.

use crate::Value;

/// A number rounded to 15 significant digits, as Excel keeps them.
pub fn round15(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    format!("{x:.14e}").parse().unwrap_or(x)
}

/// A number as Excel's General format shows it in a standard column: at
/// most 11 characters of digits and point, switching to scientific
/// notation for very large and very small numbers.
pub fn general(x: f64) -> String {
    if x.is_nan() {
        return "#NUM!".into();
    }
    if x.is_infinite() {
        return "#NUM!".into();
    }
    let x = round15(x);
    if x == 0.0 {
        return "0".into();
    }
    let abs = x.abs();
    let exponent = abs.log10().floor() as i32;
    if !(-9..11).contains(&exponent) || (exponent < -4 && significant_lost(abs, exponent)) {
        return scientific(x, 5);
    }
    let decimals = (9 - exponent.max(0)).max(0) as usize;
    let text = format!("{:.*}", decimals, round_half_away(abs, decimals as i32));
    let text = trim_decimals(&text);
    if text == "0" {
        return scientific(x, 5);
    }
    if x < 0.0 { format!("-{text}") } else { text }
}

/// Whether showing a small number in nine decimals would drop more than
/// half its digits, in which case Excel shows it in scientific notation.
fn significant_lost(abs: f64, exponent: i32) -> bool {
    let kept = 9 + exponent + 1;
    let digits = significant_digits(abs);
    kept < 3 && digits > kept as usize
}

fn significant_digits(x: f64) -> usize {
    let text = format!("{:.14e}", round15(x));
    let mantissa = text.split('e').next().unwrap_or("");
    mantissa
        .trim_end_matches('0')
        .trim_end_matches('.')
        .replace('.', "")
        .len()
}

/// `1.23457E+11`, with at most `decimals` digits after the point.
pub fn scientific(x: f64, decimals: usize) -> String {
    let text = format!("{:.*e}", decimals, x);
    let (mantissa, exp) = text.split_once('e').unwrap_or((&text, "0"));
    let mantissa = trim_decimals(mantissa);
    let exp: i32 = exp.parse().unwrap_or(0);
    let sign = if exp < 0 { '-' } else { '+' };
    format!("{mantissa}E{sign}{:02}", exp.abs())
}

fn trim_decimals(text: &str) -> String {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text.to_owned()
    }
}

/// Rounds half away from zero at `decimals` places, as Excel's ROUND does,
/// after taking the number to 15 significant digits.
pub fn round_half_away(x: f64, decimals: i32) -> f64 {
    let x = round15(x);
    if decimals > 15 {
        return x;
    }
    if decimals < -15 {
        return 0.0;
    }
    let factor = 10f64.powi(decimals.abs());
    let scaled = if decimals >= 0 {
        x * factor
    } else {
        x / factor
    };
    let rounded = round15(scaled).abs().round().copysign(x);
    if decimals >= 0 {
        rounded / factor
    } else {
        rounded * factor
    }
}

/// Excel's day 0: 1899-12-31, counted so that 1900-02-29, a day that never
/// was, is serial 60.
pub fn date_to_serial(year: i64, month: i64, day: i64) -> Option<f64> {
    // Days from 1899-12-31 by the proleptic Gregorian calendar.
    let days = days_from_civil(year, month, day) - days_from_civil(1899, 12, 31);
    // Excel counts 1900-02-29.
    let serial = if days >= 60 { days + 1 } else { days };
    (0..=2_958_465).contains(&serial).then_some(serial as f64)
}

/// The date of a serial: `(year, month, day)`. Serial 0 is 1900-01-00 and
/// 60 is 1900-02-29, as in Excel.
pub fn serial_to_date(serial: f64) -> Option<(i64, u32, u32)> {
    if !serial.is_finite() || serial < 0.0 || serial >= 2_958_466.0 {
        return None;
    }
    let days = serial.floor() as i64;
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

/// A value as a number format code shows it. Codes Kernova does not
/// understand show as General.
pub fn format_value(value: &Value, code: &str) -> String {
    match value {
        Value::Number(n) => format_number(*n, code),
        Value::Text(text) => {
            let sections = split_sections(code);
            match sections
                .get(3)
                .or_else(|| sections.first().filter(|s| s.contains('@')))
            {
                Some(section) if section.contains('@') => {
                    let (before, after) = section.split_once('@').unwrap_or((section, ""));
                    format!("{}{text}{}", literal_text(before), literal_text(after))
                }
                _ => text.clone(),
            }
        }
        other => other.display(),
    }
}

/// A number as a format code shows it.
pub fn format_number(x: f64, code: &str) -> String {
    let code = code.trim();
    if code.is_empty() || code.eq_ignore_ascii_case("general") || code == "@" {
        return general(x);
    }
    let sections = split_sections(code);
    let (section, x, signed) = match sections.len() {
        1 => (sections[0].as_str(), x, true),
        2 => {
            if x < 0.0 {
                (sections[1].as_str(), -x, false)
            } else {
                (sections[0].as_str(), x, true)
            }
        }
        _ => {
            if x > 0.0 {
                (sections[0].as_str(), x, true)
            } else if x < 0.0 {
                (sections[1].as_str(), -x, false)
            } else {
                (sections[2].as_str(), x, true)
            }
        }
    };
    let section = strip_brackets(section);
    if section.trim().eq_ignore_ascii_case("general") {
        return general(x);
    }
    if is_date_format(&section) {
        return format_date(x, &section).unwrap_or_else(|| "#".repeat(8));
    }
    format_numeric(x, &section, signed).unwrap_or_else(|| general(x))
}

/// Splits a code at `;` outside quotes and escapes.
fn split_sections(code: &str) -> Vec<String> {
    let mut sections = vec![String::new()];
    let mut chars = code.chars();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        let current = sections.last_mut().expect("at least one section");
        match c {
            '"' => {
                quoted = !quoted;
                current.push(c);
            }
            '\\' if !quoted => {
                current.push(c);
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            ';' if !quoted => sections.push(String::new()),
            _ => current.push(c),
        }
    }
    sections
}

/// Removes `[Red]`, `[$-409]` and the like, keeping `[h]`, `[mm]` and
/// `[ss]`, which are elapsed time, as plain `h`, `mm` and `ss`.
fn strip_brackets(section: &str) -> String {
    let mut out = String::new();
    let mut rest = section;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find(']') else {
            rest = "";
            break;
        };
        let inner = &rest[open + 1..open + close];
        if !inner.is_empty()
            && inner
                .chars()
                .all(|c| matches!(c, 'h' | 'H' | 'm' | 'M' | 's' | 'S'))
        {
            out.push_str(inner);
        } else if let Some(currency) = inner.strip_prefix('$') {
            // `[$€-407]`: the symbol before the dash is shown.
            let symbol = currency.split('-').next().unwrap_or("");
            out.push('"');
            out.push_str(symbol);
            out.push('"');
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

/// The text a piece of a code shows as-is: quoted text, escaped
/// characters and plain punctuation, without `_x` spaces and `*x` fills.
fn literal_text(piece: &str) -> String {
    let mut out = String::new();
    let mut chars = piece.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                for inner in chars.by_ref() {
                    if inner == '"' {
                        break;
                    }
                    out.push(inner);
                }
            }
            '\\' => {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            '_' => {
                chars.next();
                out.push(' ');
            }
            '*' => {
                chars.next();
            }
            _ => out.push(c),
        }
    }
    out
}

/// What a number in this format shows: a date (with or without a time),
/// a time of day only, or neither. Excel's fill handle steps a date by
/// days and a time by hours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateKind {
    Date,
    Time,
}

pub fn date_kind(code: &str) -> Option<DateKind> {
    let section = strip_brackets(split_sections(code).first()?);
    if !is_date_format(&section) {
        return None;
    }
    let mut quoted = false;
    let mut chars = section.chars();
    let mut time = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' | '_' | '*' if !quoted => {
                chars.next();
            }
            'y' | 'Y' | 'd' | 'D' if !quoted => return Some(DateKind::Date),
            'h' | 'H' | 's' | 'S' if !quoted => time = true,
            _ => {}
        }
    }
    Some(if time { DateKind::Time } else { DateKind::Date })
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

/// The day of the week of a serial, 0 for Sunday to 6 for Saturday.
pub fn weekday(serial: f64) -> Option<u32> {
    let (y, m, d) = serial_to_date(serial)?;
    Some((days_from_civil(y, i64::from(m), i64::from(d)) + 4).rem_euclid(7) as u32)
}

fn is_date_format(section: &str) -> bool {
    let mut quoted = false;
    let mut chars = section.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' | '_' | '*' if !quoted => {
                chars.next();
            }
            'y' | 'Y' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' | 'm' | 'M' if !quoted => return true,
            _ => {}
        }
    }
    false
}

/// A number in a format of digit placeholders `0` and `#`, with `,` for
/// thousands, `.`, `%` and `E+00`, and literal text before and after.
fn format_numeric(x: f64, section: &str, signed: bool) -> Option<String> {
    // Split into the text before the first placeholder, the number's own
    // pattern and the text after the last placeholder.
    let is_placeholder = |c: char| matches!(c, '0' | '#' | '?');
    let mut prefix = String::new();
    let mut pattern = String::new();
    let mut suffix = String::new();
    let mut percent = 0;
    let mut chars = section.chars().peekable();
    let mut seen_placeholder = false;
    let mut quoted = false;
    let mut pending = String::new();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                quoted = false;
            }
            pending.push(c);
            continue;
        }
        match c {
            '"' => {
                quoted = true;
                pending.push(c);
            }
            '\\' | '_' | '*' => {
                pending.push(c);
                if let Some(next) = chars.next() {
                    pending.push(next);
                }
            }
            '%' => {
                percent += 1;
                pending.push(c);
            }
            c if is_placeholder(c)
                || (seen_placeholder && matches!(c, ',' | '.'))
                || (c == '.' && chars.peek().is_some_and(|n| is_placeholder(*n))) =>
            {
                if seen_placeholder {
                    // Literal text in the middle is kept in the pattern's
                    // place: rare, and shown after the number.
                    suffix.push_str(&literal_text(&pending));
                } else {
                    prefix.push_str(&literal_text(&pending));
                }
                pending.clear();
                seen_placeholder = true;
                pattern.push(c);
            }
            'E' | 'e' if seen_placeholder && matches!(chars.peek(), Some('+') | Some('-')) => {
                pattern.push('E');
                pattern.push(chars.next().unwrap_or('+'));
            }
            _ => pending.push(c),
        }
    }
    if !seen_placeholder {
        // No digits at all: the literal text, such as `"Total"`.
        let text = literal_text(&pending);
        return Some(text);
    }
    suffix.push_str(&literal_text(&pending));
    let x = x * 100f64.powi(percent);
    let (mantissa_pattern, exponent_pattern) = match pattern.find('E') {
        Some(at) => (&pattern[..at], Some(&pattern[at + 1..])),
        None => (pattern.as_str(), None),
    };
    // Trailing commas scale by a thousand each.
    let trimmed = mantissa_pattern.trim_end_matches(',');
    let scale_commas = mantissa_pattern.len() - trimmed.len();
    let x = x / 1000f64.powi(scale_commas as i32);
    let (int_pattern, frac_pattern) = trimmed.split_once('.').unwrap_or((trimmed, ""));
    let thousands = int_pattern.contains(',');
    let int_min = int_pattern.chars().filter(|c| *c == '0').count();
    let frac_required = frac_pattern.chars().filter(|c| *c == '0').count();
    let frac_total = frac_pattern.chars().filter(|c| is_placeholder(*c)).count();
    let negative = x < 0.0;
    let abs = x.abs();
    let (abs, exponent) = match exponent_pattern {
        Some(_) if abs != 0.0 => {
            let e = abs.log10().floor() as i32;
            (abs / 10f64.powi(e), Some(e))
        }
        Some(_) => (0.0, Some(0)),
        None => (abs, None),
    };
    let rounded = round_half_away(abs, frac_total as i32);
    let text = format!("{:.*}", frac_total, rounded);
    let (int_digits, frac_digits) = text.split_once('.').unwrap_or((&text, ""));
    let mut int_digits = int_digits.trim_start_matches('0').to_owned();
    while int_digits.len() < int_min {
        int_digits.insert(0, '0');
    }
    if thousands {
        int_digits = group_thousands(&int_digits);
    }
    let mut frac = frac_digits.to_owned();
    while frac.len() > frac_required && frac.ends_with('0') {
        frac.pop();
    }
    let mut number = int_digits;
    if frac_total > 0 && (!frac.is_empty() || frac_pattern.contains('0')) {
        number.push('.');
        number.push_str(&frac);
    } else if frac_pattern.is_empty() && trimmed.contains('.') {
        number.push('.');
    }
    if let (Some(e), Some(exp_pattern)) = (exponent, exponent_pattern) {
        let sign = if e < 0 {
            "-"
        } else if exp_pattern.starts_with('+') {
            "+"
        } else {
            ""
        };
        let width = exp_pattern.chars().filter(|c| is_placeholder(*c)).count();
        number.push_str(&format!("E{sign}{:0width$}", e.abs()));
    }
    let is_zero = rounded == 0.0;
    let sign = if signed && negative && !is_zero {
        "-"
    } else {
        ""
    };
    Some(format!("{sign}{prefix}{number}{suffix}"))
}

fn group_thousands(digits: &str) -> String {
    let mut out = String::new();
    let len = digits.len();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// A serial date and time in a format of `y`, `m`, `d`, `h`, `m`, `s` and
/// `AM/PM`.
fn format_date(serial: f64, section: &str) -> Option<String> {
    // Round to the second, as Excel shows times.
    let serial = (serial * 86_400.0).round() / 86_400.0;
    let (year, month, day) = serial_to_date(serial)?;
    let (hour, minute, second, _) = serial_to_time(serial);
    // Tokens: runs of the same letter, or literal text.
    #[derive(PartialEq)]
    enum Token {
        Year(usize),
        MonthOrMinute(usize),
        Day(usize),
        Hour(usize),
        Second(usize),
        AmPm,
        Literal(String),
    }
    let mut tokens = Vec::new();
    let chars: Vec<char> = section.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let lower = c.to_ascii_lowercase();
        if matches!(lower, 'y' | 'm' | 'd' | 'h' | 's') {
            let mut n = 1;
            while i + n < chars.len() && chars[i + n].to_ascii_lowercase() == lower {
                n += 1;
            }
            tokens.push(match lower {
                'y' => Token::Year(n),
                'm' => Token::MonthOrMinute(n),
                'd' => Token::Day(n),
                'h' => Token::Hour(n),
                _ => Token::Second(n),
            });
            i += n;
            // Fractions of a second, `ss.0`, are dropped.
            if lower == 's' && chars.get(i) == Some(&'.') {
                i += 1;
                while chars.get(i) == Some(&'0') {
                    i += 1;
                }
            }
            continue;
        }
        let rest: String = chars[i..].iter().collect();
        if rest
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("am/pm"))
        {
            tokens.push(Token::AmPm);
            i += 5;
            continue;
        }
        if rest.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("a/p")) {
            tokens.push(Token::AmPm);
            i += 3;
            continue;
        }
        let mut literal = String::new();
        match c {
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    literal.push(chars[i]);
                    i += 1;
                }
                i += 1;
            }
            '\\' => {
                if let Some(next) = chars.get(i + 1) {
                    literal.push(*next);
                }
                i += 2;
            }
            '_' => {
                literal.push(' ');
                i += 2;
            }
            '*' => i += 2,
            _ => {
                literal.push(c);
                i += 1;
            }
        }
        tokens.push(Token::Literal(literal));
    }
    let twelve_hour = tokens.contains(&Token::AmPm);
    let mut out = String::new();
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::Year(n) => {
                if *n <= 2 {
                    out.push_str(&format!("{:02}", year.rem_euclid(100)));
                } else {
                    out.push_str(&format!("{year:04}"));
                }
            }
            Token::MonthOrMinute(n) => {
                // Minutes right after hours or right before seconds.
                let prev = tokens[..index]
                    .iter()
                    .rev()
                    .find(|t| !matches!(t, Token::Literal(_)));
                let next = tokens[index + 1..]
                    .iter()
                    .find(|t| !matches!(t, Token::Literal(_)));
                let is_minute = *n <= 2
                    && (matches!(prev, Some(Token::Hour(_)))
                        || matches!(next, Some(Token::Second(_))));
                if is_minute {
                    out.push_str(&if *n == 1 {
                        minute.to_string()
                    } else {
                        format!("{minute:02}")
                    });
                } else {
                    let name = MONTHS[(month.max(1) - 1) as usize];
                    out.push_str(&match n {
                        1 => month.to_string(),
                        2 => format!("{month:02}"),
                        3 => name[..3].to_owned(),
                        5 => name[..1].to_owned(),
                        _ => name.to_owned(),
                    });
                }
            }
            Token::Day(n) => {
                let weekday = (serial.floor() as i64 + 6).rem_euclid(7) as usize;
                out.push_str(&match n {
                    1 => day.to_string(),
                    2 => format!("{day:02}"),
                    3 => DAYS[weekday][..3].to_owned(),
                    _ => DAYS[weekday].to_owned(),
                });
            }
            Token::Hour(n) => {
                let h = if twelve_hour {
                    match hour % 12 {
                        0 => 12,
                        h => h,
                    }
                } else {
                    hour
                };
                out.push_str(&if *n == 1 {
                    h.to_string()
                } else {
                    format!("{h:02}")
                });
            }
            Token::Second(n) => out.push_str(&if *n == 1 {
                second.to_string()
            } else {
                format!("{second:02}")
            }),
            Token::AmPm => out.push_str(if hour < 12 { "AM" } else { "PM" }),
            Token::Literal(text) => out.push_str(text),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_matches_excel() {
        assert_eq!(general(0.0), "0");
        assert_eq!(general(1.0), "1");
        assert_eq!(general(-2.5), "-2.5");
        assert_eq!(general(1.0 / 3.0), "0.333333333");
        assert_eq!(general(2.0 / 3.0), "0.666666667");
        assert_eq!(general(0.1 + 0.2), "0.3");
        assert_eq!(general(1234.5678901234), "1234.56789");
        assert_eq!(general(12345678901.0), "12345678901");
        assert_eq!(general(123456789012.0), "1.23457E+11");
        assert_eq!(general(1e-10), "1E-10");
        assert_eq!(general(0.000123456789), "0.000123457");
    }

    #[test]
    fn number_formats() {
        assert_eq!(format_number(1234.567, "0"), "1235");
        assert_eq!(format_number(1234.567, "0.00"), "1234.57");
        assert_eq!(format_number(1234567.891, "#,##0"), "1,234,568");
        assert_eq!(format_number(1234567.891, "#,##0.00"), "1,234,567.89");
        assert_eq!(format_number(0.5, "0%"), "50%");
        assert_eq!(format_number(0.1234, "0.00%"), "12.34%");
        assert_eq!(format_number(-5.0, "0.00"), "-5.00");
        assert_eq!(format_number(-5.0, "0.00;(0.00)"), "(5.00)");
        assert_eq!(format_number(2.675, "0.00"), "2.68");
        assert_eq!(format_number(0.0, "#,##0"), "0");
        assert_eq!(format_number(12345.0, "0.00E+00"), "1.23E+04");
        assert_eq!(format_number(5.0, "\"¥\"#,##0.00"), "¥5.00");
        assert_eq!(format_number(5.0, "[Red]0.0"), "5.0");
        assert_eq!(format_number(5.0, "\"N/A\""), "N/A");
    }

    #[test]
    fn dates_and_times() {
        assert_eq!(date_to_serial(1900, 1, 1), Some(1.0));
        assert_eq!(date_to_serial(1900, 2, 28), Some(59.0));
        assert_eq!(date_to_serial(1900, 3, 1), Some(61.0));
        assert_eq!(date_to_serial(2024, 1, 15), Some(45306.0));
        assert_eq!(serial_to_date(45306.0), Some((2024, 1, 15)));
        assert_eq!(serial_to_date(60.0), Some((1900, 2, 29)));
        assert_eq!(serial_to_date(61.0), Some((1900, 3, 1)));
        assert_eq!(format_number(45306.0, "yyyy-mm-dd"), "2024-01-15");
        assert_eq!(format_number(45306.0, "yyyy/m/d"), "2024/1/15");
        assert_eq!(format_number(45306.75, "h:mm"), "18:00");
        assert_eq!(format_number(45306.75, "h:mm AM/PM"), "6:00 PM");
        assert_eq!(
            format_number(45306.5, "yyyy-mm-dd hh:mm:ss"),
            "2024-01-15 12:00:00"
        );
        assert_eq!(format_number(45306.0, "d-mmm-yy"), "15-Jan-24");
        assert_eq!(
            format_number(45306.0, "yyyy\"年\"m\"月\"d\"日\""),
            "2024年1月15日"
        );
    }

    #[test]
    fn text_formats() {
        assert_eq!(format_value(&Value::Text("abc".into()), "@"), "abc");
        assert_eq!(format_value(&Value::Text("abc".into()), "0.00"), "abc");
        assert_eq!(format_value(&Value::Number(3.0), "@"), "3");
    }
}
