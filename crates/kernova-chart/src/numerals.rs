//! Writing numbers by their format codes.

use crate::dates;

/// Writes numbers as a spreadsheet does. Kernova's workbooks lend charts
/// theirs, which knows every format code; [`PlainNumerals`] knows the
/// commonest.
pub trait Numerals {
    /// `value` as the number format `code` writes it; an empty code is
    /// General.
    fn format(&self, value: f64, code: &str) -> String;
}

/// General, decimals, thousands, percent and dates.
pub struct PlainNumerals;

impl Numerals for PlainNumerals {
    fn format(&self, value: f64, code: &str) -> String {
        let code = code.split(';').next().unwrap_or("");
        if code.is_empty() || code.eq_ignore_ascii_case("general") {
            return general(value);
        }
        if code.contains(['y', 'd']) {
            return date(value, code);
        }
        if !code.contains(['0', '#']) {
            return general(value);
        }
        let percent = code.contains('%');
        let value = if percent { value * 100.0 } else { value };
        let decimals = code.split_once('.').map_or(0, |(_, after)| {
            after.chars().take_while(|c| matches!(c, '0' | '#')).count()
        });
        let mut digits = format!("{:.*}", decimals, value.abs());
        if code.contains(",") {
            let whole = digits.find('.').unwrap_or(digits.len());
            for at in (1..whole).rev().filter(|at| (whole - at) % 3 == 0) {
                digits.insert(at, ',');
            }
        }
        let digit = |c: char| matches!(c, '0' | '#');
        let before: String = code.chars().take_while(|c| !digit(*c)).collect();
        let sign = if value < 0.0 && digits.contains(|c: char| c.is_ascii_digit() && c != '0') {
            "-"
        } else {
            ""
        };
        let before = before.replace(['"', '\\'], "");
        format!("{sign}{before}{digits}{}", if percent { "%" } else { "" })
    }
}

/// A number with up to ten digits, and no more than it needs.
pub(crate) fn general(value: f64) -> String {
    if value == 0.0 || !value.is_finite() {
        return "0".into();
    }
    let size = value.abs().log10().floor() as i32;
    if !(-5..=10).contains(&size) {
        let text = format!("{value:.5e}");
        let (digits, power) = text.split_once('e').unwrap_or((&text, "0"));
        let digits = digits.trim_end_matches('0').trim_end_matches('.');
        let power: i32 = power.parse().unwrap_or(0);
        let sign = if power < 0 { '-' } else { '+' };
        return format!("{digits}E{sign}{:02}", power.abs());
    }
    let text = format!("{:.*}", (9 - size).clamp(0, 15) as usize, value);
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

fn date(value: f64, code: &str) -> String {
    let (year, month, day) = dates::civil(value, false);
    let mut out = String::new();
    let mut rest = code;
    while let Some(first) = rest.chars().next() {
        let run = rest.chars().take_while(|c| *c == first).count();
        let length = run * first.len_utf8();
        match first {
            'y' if run > 2 => out.push_str(&format!("{year:04}")),
            'y' => out.push_str(&format!("{:02}", year.rem_euclid(100))),
            'm' if run > 1 => out.push_str(&format!("{month:02}")),
            'm' => out.push_str(&month.to_string()),
            'd' if run > 1 => out.push_str(&format!("{day:02}")),
            'd' => out.push_str(&day.to_string()),
            '"' | '\\' => {}
            _ => out.push_str(&rest[..length]),
        }
        rest = &rest[length..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_codes_are_known() {
        let write = |value, code| PlainNumerals.format(value, code);
        assert_eq!(write(0.1 + 0.2, ""), "0.3");
        assert_eq!(write(1234.5, "General"), "1234.5");
        assert_eq!(write(1.5e12, ""), "1.5E+12");
        assert_eq!(write(0.256, "0%"), "26%");
        assert_eq!(write(-1_234_567.891, "#,##0.00"), "-1,234,567.89");
        assert_eq!(write(1200.0, "¥#,##0"), "¥1,200");
        assert_eq!(write(-0.2, "0"), "0");
        assert_eq!(write(46_378.0, "yyyy/m/d"), "2026/12/22");
        assert_eq!(write(46_378.0, "m月d日"), "12月22日");
    }
}
