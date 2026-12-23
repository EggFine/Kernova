//! Reading what a person types into a cell, as Excel does.

use crate::format::{DateKind, TEXT, date_kind, format_number, is_general, is_percent, round15};
use crate::formula::text_value;
use crate::formula::value::number_to_text;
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

/// Reads text typed into a cell of the usual number format: `=…` is a
/// formula, a leading `'` keeps the rest as text, `TRUE` and `FALSE` are
/// logical values, what [`parse_number`] reads is a number, error literals
/// are errors, and anything else is text. Empty text clears the cell.
///
/// Digits alone of which a number would lose some, as an ID card's or a bank
/// card's, are text: Excel makes zeros of those past the fifteenth, and
/// nobody notices.
pub fn parse_input(text: &str) -> Input {
    match long_digits(text) {
        Some(digits) => Input::Value(Value::Text(digits.to_owned())),
        None => read_typed(text),
    }
}

/// Digits and nothing else, of which a number would not keep all.
pub fn long_digits(text: &str) -> Option<&str> {
    let digits = text.trim();
    let whole = digits.bytes().all(|b| b.is_ascii_digit());
    (whole && text_value::cut(digits) != digits).then_some(digits)
}

fn read_typed(text: &str) -> Input {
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
    match parse_number(text) {
        Some((n, Some(format))) => Input::Formatted(Value::Number(n), format),
        Some((n, None)) => Input::Value(Value::Number(n)),
        None => Input::Value(Value::Text(text.to_owned())),
    }
}

/// Reads text typed into a cell of this number format, as
/// [`parse_input`] does but for others than the usual one: in 文本
/// everything is text as it is typed, so that `001` stays whole, in those of
/// numbers digits are a number however many they are, and in a percentage
/// `15` is 15% (and `0.15` too).
pub fn parse_input_in(text: &str, code: &str) -> Input {
    if code == TEXT {
        return Input::Value(match text {
            "" => Value::Empty,
            text => Value::Text(text.strip_prefix('\'').unwrap_or(text).to_owned()),
        });
    }
    if is_general(code) {
        return parse_input(text);
    }
    match read_typed(text) {
        Input::Value(Value::Number(n)) if n.abs() >= 1.0 && is_percent(code) => {
            Input::Value(Value::Number(round15(n / 100.0)))
        }
        other => other,
    }
}

/// What editing a cell of this number format that holds a value starts
/// from, as Excel's formula bar shows it: a number with all its digits, a
/// date as a date, a percentage with its `%`. Typed there again it gives
/// the same value; text that would be read as something else, such as the
/// text `001`, has a `'` before it.
pub fn typed_text(value: &Value, code: &str) -> String {
    match value {
        Value::Number(n) => typed_number(*n, code),
        Value::Text(text) if text.is_empty() => String::new(),
        Value::Text(text) => {
            let same = matches!(
                parse_input_in(text, code),
                Input::Value(Value::Text(read)) if read == *text
            );
            if same {
                text.clone()
            } else {
                format!("'{text}")
            }
        }
        other => other.display(),
    }
}

fn typed_number(n: f64, code: &str) -> String {
    /// Half a second: what the text of a time leaves out.
    const HALF: f64 = 0.500_001 / 86_400.0;
    if is_percent(code) {
        return number_to_text(round15(n * 100.0)) + "%";
    }
    let Some(kind) = date_kind(code) else {
        return number_to_text(n);
    };
    let code = match kind {
        DateKind::Time if (0.0..1.0).contains(&n) => "h:mm:ss",
        _ if n == n.trunc() => "yyyy/m/d",
        _ => "yyyy/m/d h:mm:ss",
    };
    // Numbers that are no date, and a time that rounds up to midnight, are
    // left numbers.
    let text = format_number(n, code);
    match parse_number(&text) {
        Some((read, _)) if (read - n).abs() <= HALF => text,
        _ => number_to_text(n),
    }
}

/// Reads a field of a file of plain text. It is read as if typed, but a
/// formula is only text there, and so is what a number or a date would
/// lose something of: a date without a year, for what such files hold as
/// `1-2` or `MARCH1` is more often a number of something or the name of a
/// gene, and [codes](is_code) such as `007`.
pub(crate) fn read_field(text: &str) -> Input {
    match parse_input(text) {
        Input::Formula(_) => Input::Value(Value::Text(text.to_owned())),
        Input::Formatted(..) if text_value::read(text).is_some_and(|reading| reading.no_year) => {
            Input::Value(Value::Text(text.to_owned()))
        }
        Input::Value(Value::Number(_)) | Input::Formatted(..) if is_code(text) => {
            Input::Value(Value::Text(text.to_owned()))
        }
        other => other,
    }
}

/// Whether digits in a file of plain text are a code and not a number: with
/// zeros before them (`007`, a post code), with more of them than a number
/// keeps (an ID card, a bank card), or with an `E` among them where no
/// program writes one (`2310009E13`; numbers have `1.5E+3` or `1e-05`).
fn is_code(text: &str) -> bool {
    let digits = text.trim();
    let digits = digits.strip_prefix(['-', '+']).unwrap_or(digits);
    let whole = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if whole(digits) {
        return digits.len() > 1 && digits.starts_with('0') || text_value::cut(digits) != digits;
    }
    digits
        .split_once(['e', 'E'])
        .is_some_and(|(before, power)| whole(before) && whole(power))
}

/// Reads a number, a date or a time the way Excel for China reads typed
/// text and text in arithmetic: `1234.5`, `-1,234.5`, `1e3`, `50%`, `¥5`,
/// `2024-01-15`, `1月15日`, `8:30 PM`. Gives the number format typing it
/// would set, if any.
pub fn parse_number(text: &str) -> Option<(f64, Option<&'static str>)> {
    text_value::read(text).map(|reading| (reading.value, reading.format))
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
        assert_eq!(
            parse_input("1e3"),
            Input::Formatted(Value::Number(1000.0), "0.00E+00")
        );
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

    #[test]
    fn typed_text_sets_the_format() {
        crate::formula::fix_clock(Some(46378.645833333336));
        for (text, value, format) in [
            ("¥1234", 1234.0, "\"¥\"#,##0;[Red]\"¥\"\\-#,##0"),
            ("￥1,234.5", 1234.5, "\"¥\"#,##0.00;[Red]\"¥\"\\-#,##0.00"),
            ("$5", 5.0, "[$$-409]#,##0;[Red]\\-[$$-409]#,##0"),
            ("1 1/2", 1.5, "# ?/?"),
            ("2 3/16", 2.1875, "# ??/??"),
            ("2024年1月15日", 45306.0, "yyyy\"年\"m\"月\"d\"日\""),
            ("2024年1月", 45292.0, "yyyy\"年\"m\"月\""),
            ("1/15", 46037.0, "m\"月\"d\"日\""),
            ("2024/1", 45292.0, "mmm-yy"),
            ("15-Jan-2024", 45306.0, "d-mmm-yy"),
            ("2024/1/15 8:30", 45306.354166666664, "yyyy/m/d h:mm"),
            ("8:30:15", 30615.0 / 86400.0, "h:mm:ss"),
            ("8:30 PM", 73800.0 / 86400.0, "h:mm AM/PM"),
            ("下午8:30", 73800.0 / 86400.0, "上午/下午h:mm"),
            ("8时30分", 30600.0 / 86400.0, "h\"时\"mm\"分\""),
            ("30:00", 1.25, "[h]:mm:ss"),
        ] {
            assert_eq!(
                parse_input(text),
                Input::Formatted(Value::Number(value), format),
                "{text}"
            );
        }
        assert_eq!(parse_input("(12)"), Input::Value(Value::Number(-12.0)));
    }

    #[test]
    fn text_cells_keep_what_is_typed_and_percentages_take_whole_percents() {
        let text = |text: &str| Input::Value(Value::Text(text.into()));
        assert_eq!(parse_input_in("001", "@"), text("001"));
        assert_eq!(
            parse_input_in("110101199003070012", "@"),
            text("110101199003070012")
        );
        assert_eq!(parse_input_in("=A1", "@"), text("=A1"));
        assert_eq!(parse_input_in("'=A1", "@"), text("=A1"));
        assert_eq!(parse_input_in("", "@"), Input::Value(Value::Empty));
        let number = |n: f64| Input::Value(Value::Number(n));
        assert_eq!(parse_input_in("15", "0.0%"), number(0.15));
        assert_eq!(parse_input_in("-7", "0%"), number(-0.07));
        assert_eq!(parse_input_in("0.15", "0%"), number(0.15));
        assert_eq!(
            parse_input_in("15%", "0%"),
            Input::Formatted(Value::Number(0.15), "0%")
        );
        assert_eq!(parse_input_in("15", "\"%\"0"), number(15.0));
        assert_eq!(parse_input_in("=15", "0%"), Input::Formula("15".to_owned()));
    }

    #[test]
    fn digits_that_a_number_would_lose_are_text() {
        let text = |text: &str| Input::Value(Value::Text(text.into()));
        for id in [
            "110101199003070012",
            "6222021234567890123",
            "0012345678901234567",
        ] {
            assert_eq!(parse_input(id), text(id));
            assert_eq!(parse_input_in(&format!(" {id} "), "General"), text(id));
            // It is edited as it is.
            let value = Value::Text(id.into());
            assert_eq!(typed_text(&value, "General"), id);
        }
        let number = |n: f64| Input::Value(Value::Number(n));
        assert_eq!(parse_input("123456789012345"), number(123456789012345.0));
        assert_eq!(parse_input("000123456789012345"), number(123456789012345.0));
        assert_eq!(parse_input("20000000000000000"), number(2e16));
        // Whoever says that they are a number gets one.
        let cut = number(110101199003070000.0);
        assert_eq!(parse_input_in("110101199003070012", "0"), cut);
        assert_eq!(parse_input_in("110101199003070012", "#,##0.00"), cut);
        assert!(!matches!(
            parse_input("1101011990030700.12"),
            Input::Value(Value::Text(_))
        ));
        assert!(!matches!(
            parse_input("-110101199003070012"),
            Input::Value(Value::Text(_))
        ));
    }

    #[test]
    fn a_cell_is_edited_from_what_gives_its_value_again() {
        let number = |n: f64, code: &str| typed_text(&Value::Number(n), code);
        assert_eq!(number(1.23456789012345, "General"), "1.23456789012345");
        assert_eq!(number(1.23456789012345, "0.00"), "1.23456789012345");
        assert_eq!(number(123456789012.0, "General"), "123456789012");
        assert_eq!(number(6.02e23, "General"), "6.02E+23");
        assert_eq!(number(1.2e17, "General"), "120000000000000000");
        assert_eq!(number(0.0000012, "General"), "0.0000012");
        assert_eq!(number(0.123, "0%"), "12.3%");
        assert_eq!(number(0.07, "0%"), "7%");
        assert_eq!(number(46378.0, "m\"月\"d\"日\""), "2026/12/22");
        assert_eq!(number(46378.0, "h:mm"), "2026/12/22");
        assert_eq!(number(46378.75, "yyyy/m/d"), "2026/12/22 18:00:00");
        assert_eq!(number(0.75, "h:mm"), "18:00:00");
        assert_eq!(number(1.25, "[h]:mm:ss"), "1900/1/1 6:00:00");
        assert_eq!(number(-5.0, "yyyy/m/d"), "-5");
        assert_eq!(number(0.9999999, "h:mm"), "0.9999999");
        let text = |text: &str, code: &str| typed_text(&Value::Text(text.into()), code);
        assert_eq!(text("苹果", "General"), "苹果");
        assert_eq!(text("001", "General"), "'001");
        assert_eq!(text("001", "@"), "001");
        assert_eq!(text("=A1", "General"), "'=A1");
        assert_eq!(text("'tis", "General"), "''tis");
        assert_eq!(text("'tis", "@"), "''tis");
        assert_eq!(text("1-2", "General"), "'1-2");
        assert_eq!(text("", "General"), "");
    }

    /// Whatever the value and the format, Enter on what editing starts from
    /// leaves the value as it was.
    #[test]
    fn typing_what_is_there_changes_nothing() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let codes = [
            "General",
            "0",
            "0.00",
            "#,##0",
            "0%",
            "0.00%",
            "0.00E+00",
            "yyyy/m/d",
            "h:mm",
            "yyyy/m/d h:mm",
            "[h]:mm:ss",
            "mm:ss.0",
            "# ?/?",
            "@",
        ];
        for _ in 0..40_000 {
            let digits = random() % 10u64.pow((random() % 15 + 1) as u32);
            let mut n = digits as f64 / 10f64.powi((random() % 18) as i32);
            if random() % 3 == 0 {
                n = (random() % 60_000) as f64 + (random() % 86_400) as f64 / 86_400.0;
            }
            if random() % 4 == 0 {
                n = -n;
            }
            let n = round15(n);
            let code = codes[(random() % codes.len() as u64) as usize];
            let text = typed_text(&Value::Number(n), code);
            let read = match parse_input_in(&text, code) {
                Input::Value(Value::Number(read)) | Input::Formatted(Value::Number(read), _) => {
                    read
                }
                // A number in a text cell becomes text, as in Excel.
                Input::Value(Value::Text(read)) if code == "@" => read.parse().unwrap(),
                other => panic!("{n} in {code}: {text} gives {other:?}"),
            };
            let far = if text.contains(':') {
                0.51 / 86_400.0
            } else {
                n.abs() * 1e-14
            };
            assert!(
                (read - n).abs() <= far,
                "{n} in {code}: {text} gives {read}"
            );
        }
    }

    #[test]
    fn fields_of_text_files_keep_codes_whole() {
        for code in [
            "007",
            "010020",
            "-007",
            "110101199003070012",
            "6222021234567890123",
            "2310009E13",
            "1e5",
        ] {
            let kept = Input::Value(Value::Text(code.into()));
            assert_eq!(read_field(code), kept, "{code}");
        }
        for (text, number) in [
            ("0", 0.0),
            ("-0", 0.0),
            ("0.5", 0.5),
            ("123456789012345", 123456789012345.0),
            ("12345678901234500000", 12345678901234500000.0),
            ("0.30000000000000004", 0.3),
            ("13800138000", 13800138000.0),
            ("1.5E+3", 1500.0),
            ("1e-05", 0.00001),
            ("1.0E10", 1e10),
        ] {
            match read_field(text) {
                Input::Value(Value::Number(n)) | Input::Formatted(Value::Number(n), _) => {
                    assert_eq!(n, number, "{text}")
                }
                other => panic!("{text}: {other:?}"),
            }
        }
    }

    #[test]
    fn fields_of_text_files_keep_what_has_no_year() {
        let text = |text: &str| Input::Value(Value::Text(text.into()));
        for field in [
            "1-2",
            "1/2",
            "MARCH1",
            "SEPT2",
            "1月15日",
            "Jan-15",
            "Jan-50",
            "1-2 8:30",
            "=1+1",
        ] {
            assert_eq!(read_field(field), text(field), "{field}");
        }
        for (field, serial) in [
            ("2024-1-15", 45306.0),
            ("2024年1月15日", 45306.0),
            ("1/15/2024", 45306.0),
            ("15-Jan-24", 45306.0),
            ("2024/1", 45292.0),
            ("Jan 2024", 45292.0),
            ("8:30", 8.5 / 24.0),
            ("50%", 0.5),
            ("1 1/2", 1.5),
        ] {
            let Input::Formatted(value, _) = read_field(field) else {
                panic!("{field}: {:?}", read_field(field));
            };
            assert_eq!(value, Value::Number(serial), "{field}");
        }
    }
}
