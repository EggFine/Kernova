//! Reading what a person types into a cell, as Excel does.

use crate::format::date_to_serial;
use crate::{CellError, Value};

/// What typed text becomes.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Value(Value),
    /// A value with the number format Excel gives what was typed, such as
    /// `0%` for `50%`.
    Formatted(Value, &'static str),
    /// A formula, without its `=`.
    Formula(String),
}

/// Reads typed text: `=…` is a formula, a leading `'` keeps the rest as
/// text, `TRUE` and `FALSE` are logical values, numbers (with thousands
/// separators, percent signs, and dates such as `2024-01-15` or
/// `2024/1/15`) are numbers, error literals are errors, and anything else
/// is text. Empty text clears the cell.
pub fn parse_input(text: &str) -> Input {
    if let Some(rest) = text.strip_prefix('\'') {
        return Input::Value(Value::Text(rest.to_owned()));
    }
    if text.len() > 1 && text.starts_with('=') {
        return Input::Formula(text[1..].to_owned());
    }
    if text.is_empty() {
        return Input::Value(Value::Empty);
    }
    let trimmed = text.trim();
    if trimmed.eq_ignore_ascii_case("true") {
        return Input::Value(Value::Bool(true));
    }
    if trimmed.eq_ignore_ascii_case("false") {
        return Input::Value(Value::Bool(false));
    }
    if let Some(error) = CellError::parse(trimmed).filter(|e| *e != CellError::Circular) {
        return Input::Value(Value::Error(error));
    }
    match parse_number(trimmed) {
        Some((n, Some(format))) => Input::Formatted(Value::Number(n), format),
        Some((n, None)) => Input::Value(Value::Number(n)),
        None => Input::Value(Value::Text(text.to_owned())),
    }
}

/// Reads a number the way Excel reads typed text and text in arithmetic:
/// `1234.5`, `-1,234.5`, `1e3`, `50%`, `2024-01-15`, `2024/1/15`, `12:30`.
/// Gives the number format typing it would set, if any.
pub fn parse_number(text: &str) -> Option<(f64, Option<&'static str>)> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(date) = parse_date(t) {
        return Some(date);
    }
    let (body, percent) = match t.strip_suffix('%') {
        Some(body) => (body.trim_end(), true),
        None => (t, false),
    };
    let (negative, body) = match body.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, body.strip_prefix('+').unwrap_or(body)),
    };
    let mut grouped = false;
    let plain: String = if body.contains(',') {
        // Thousands separators must group three digits each.
        let (int, frac) = body.split_once('.').unwrap_or((body, ""));
        let groups: Vec<&str> = int.split(',').collect();
        if groups[0].is_empty()
            || groups[0].len() > 3
            || groups[1..].iter().any(|g| g.len() != 3)
            || frac.contains(',')
        {
            return None;
        }
        grouped = true;
        if frac.is_empty() && body.contains('.') {
            format!("{}.", groups.concat())
        } else if body.contains('.') {
            format!("{}.{frac}", groups.concat())
        } else {
            groups.concat()
        }
    } else {
        body.to_owned()
    };
    if plain.is_empty()
        || !plain
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
        || !plain
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '.')
    {
        return None;
    }
    let mut n: f64 = plain.parse().ok()?;
    if !n.is_finite() {
        return None;
    }
    if negative {
        n = -n;
    }
    if percent {
        let decimals = plain.split_once('.').is_some_and(|(_, f)| !f.is_empty());
        return Some((n / 100.0, Some(if decimals { "0.00%" } else { "0%" })));
    }
    if grouped {
        let decimals = plain.split_once('.').is_some_and(|(_, f)| !f.is_empty());
        return Some((n, Some(if decimals { "#,##0.00" } else { "#,##0" })));
    }
    Some((n, None))
}

fn parse_date(t: &str) -> Option<(f64, Option<&'static str>)> {
    // Times: h:mm or h:mm:ss.
    if t.contains(':') && !t.contains('-') && !t.contains('/') {
        let parts: Vec<&str> = t.split(':').collect();
        if !(2..=3).contains(&parts.len())
            || parts
                .iter()
                .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.len() > 2)
        {
            return None;
        }
        let h: u32 = parts[0].parse().ok()?;
        let m: u32 = parts[1].parse().ok()?;
        let s: u32 = parts.get(2).map_or(Some(0), |p| p.parse().ok())?;
        if h > 23 || m > 59 || s > 59 {
            return None;
        }
        let format = if parts.len() == 3 { "h:mm:ss" } else { "h:mm" };
        return Some((f64::from(h * 3600 + m * 60 + s) / 86_400.0, Some(format)));
    }
    let separator = if t.contains('-') {
        '-'
    } else if t.contains('/') {
        '/'
    } else {
        return None;
    };
    let parts: Vec<&str> = t.split(separator).collect();
    if parts.len() != 3
        || parts[0].len() != 4
        || parts
            .iter()
            .any(|p| p.is_empty() || p.len() > 4 || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let y: i64 = parts[0].parse().ok()?;
    let m: i64 = parts[1].parse().ok()?;
    let d: i64 = parts[2].parse().ok()?;
    if !(1900..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let serial = date_to_serial(y, m, d)?;
    // A day past the month's end, such as 2023-02-30, is not a date.
    let (yy, mm, dd) = crate::format::serial_to_date(serial)?;
    if (yy, i64::from(mm), i64::from(dd)) != (y, m, d) {
        return None;
    }
    Some((
        serial,
        Some(if separator == '-' {
            "yyyy-mm-dd"
        } else {
            "yyyy/m/d"
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_typed_text_like_excel() {
        assert_eq!(parse_input("12"), Input::Value(Value::Number(12.0)));
        assert_eq!(
            parse_input("-1,234.5"),
            Input::Formatted(Value::Number(-1234.5), "#,##0.00")
        );
        assert_eq!(
            parse_input("1,234"),
            Input::Formatted(Value::Number(1234.0), "#,##0")
        );
        assert_eq!(
            parse_input("12,34"),
            Input::Value(Value::Text("12,34".into()))
        );
        assert_eq!(
            parse_input("50%"),
            Input::Formatted(Value::Number(0.5), "0%")
        );
        assert_eq!(
            parse_input("12.5%"),
            Input::Formatted(Value::Number(0.125), "0.00%")
        );
        assert_eq!(parse_input("true"), Input::Value(Value::Bool(true)));
        assert_eq!(parse_input("'123"), Input::Value(Value::Text("123".into())));
        assert_eq!(parse_input("=1+2"), Input::Formula("1+2".into()));
        assert_eq!(parse_input("="), Input::Value(Value::Text("=".into())));
        assert_eq!(
            parse_input("#N/A"),
            Input::Value(Value::Error(CellError::Na))
        );
        assert_eq!(parse_input("1e3"), Input::Value(Value::Number(1000.0)));
        assert_eq!(
            parse_input("2024-01-15"),
            Input::Formatted(Value::Number(45306.0), "yyyy-mm-dd")
        );
        assert_eq!(
            parse_input("2024/1/15"),
            Input::Formatted(Value::Number(45306.0), "yyyy/m/d")
        );
        assert_eq!(
            parse_input("2023-02-30"),
            Input::Value(Value::Text("2023-02-30".into()))
        );
        assert_eq!(
            parse_input("12:30"),
            Input::Formatted(Value::Number(0.5208333333333334), "h:mm")
        );
        assert_eq!(parse_input("abc"), Input::Value(Value::Text("abc".into())));
        assert_eq!(
            parse_input("1.2.3"),
            Input::Value(Value::Text("1.2.3".into()))
        );
        assert_eq!(parse_input(""), Input::Value(Value::Empty));
        assert_eq!(
            parse_input("中文"),
            Input::Value(Value::Text("中文".into()))
        );
    }
}
