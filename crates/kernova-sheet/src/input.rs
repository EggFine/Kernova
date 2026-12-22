//! Reading what a person types into a cell, as Excel does.

use crate::formula::text_value;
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
/// text, `TRUE` and `FALSE` are logical values, what [`parse_number`] reads
/// is a number, error literals are errors, and anything else is text.
/// Empty text clears the cell.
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
    match parse_number(text) {
        Some((n, Some(format))) => Input::Formatted(Value::Number(n), format),
        Some((n, None)) => Input::Value(Value::Number(n)),
        None => Input::Value(Value::Text(text.to_owned())),
    }
}

/// Reads a field of a file of plain text. It is read as if typed, but a
/// formula is only text there, and so is a date without a year: what such
/// files hold as `1-2` or `MARCH1` is more often a number of something or
/// the name of a gene.
pub(crate) fn read_field(text: &str) -> Input {
    match parse_input(text) {
        Input::Formula(_) => Input::Value(Value::Text(text.to_owned())),
        Input::Formatted(..) if text_value::read(text).is_some_and(|reading| reading.no_year) => {
            Input::Value(Value::Text(text.to_owned()))
        }
        other => other,
    }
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
