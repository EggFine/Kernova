//! Showing values as Excel does: its General format, its number format
//! codes and its calendar.
//!
//! A code such as `[Red]#,##0.00;(0.00)` is read once by [`read`] and kept;
//! numbers are then shown by [`number`] from their decimal digits, and
//! dates and times by [`date`].

mod calendar;
mod code;
mod date;
mod decimal;
mod number;
mod numerals;
mod read;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kernova_document::Color;

use crate::Value;
pub use calendar::Dates;
pub(crate) use calendar::{clock, from_monday, last_day, month_start};
pub use calendar::{date_to_serial, days_in_month, serial_to_date, serial_to_time, weekday};
use code::{Body, Code, Field, Part, Section};
use decimal::Decimal;
pub(crate) use decimal::fixed;
pub use decimal::{general, general_in, round_half_away, round15, scientific};
pub(crate) use numerals::{Numerals, digit_string, number_string};

/// What a cell shows for a date no calendar has.
const UNSHOWN: &str = "########";

/// How many codes are kept read. A workbook seldom has more than a few
/// dozen.
const KEPT: usize = 256;

thread_local! {
    static CODES: RefCell<HashMap<String, Rc<Option<Code>>>> = RefCell::default();
}

/// A code, read the first time it is met; `None` in it if Excel would
/// refuse the code.
fn kept(code: &str) -> Rc<Option<Code>> {
    CODES.with_borrow_mut(|codes| {
        if let Some(read) = codes.get(code) {
            return read.clone();
        }
        if codes.len() >= KEPT {
            codes.clear();
        }
        let read = Rc::new(Code::read(code));
        codes.insert(code.to_owned(), read.clone());
        read
    })
}

pub fn is_general(code: &str) -> bool {
    code.is_empty() || code.eq_ignore_ascii_case("general")
}

/// A value as a number format code shows it. Codes that Excel would not
/// take show as General.
pub fn format_value(value: &Value, code: &str) -> String {
    match value {
        Value::Number(n) => format_number(*n, code),
        Value::Text(_) | Value::Bool(_) if !is_general(code) => match &*kept(code) {
            Some(code) => code.text(&value.display()),
            None => value.display(),
        },
        other => other.display(),
    }
}

/// A number as a format code shows it.
pub fn format_number(x: f64, code: &str) -> String {
    if is_general(code) {
        return general(x);
    }
    match &*kept(code) {
        Some(code) => match code.number(x) {
            Shown::Text(text) => text,
            Shown::NoDate | Shown::NoSection => UNSHOWN.into(),
        },
        None => general(x),
    }
}

/// A value as TEXT gives it, or `None` for a code or a date Excel does not
/// take. Cells differ a little: they never fail.
pub(crate) fn text_of(value: &Value, code: &str) -> Option<String> {
    let read = kept(code);
    let code = read.as_ref().as_ref()?;
    match value {
        Value::Number(n) => match code.number(*n) {
            Shown::Text(text) => Some(text),
            Shown::NoDate => None,
            // As wide as a column can be.
            Shown::NoSection => Some("#".repeat(255)),
        },
        other => Some(code.text(&other.display())),
    }
}

/// The colour a code gives a value: `[Red]`, `[红色]`, `[Color10]`.
pub fn format_color(value: &Value, code: &str) -> Option<Color> {
    if is_general(code) {
        return None;
    }
    let read = kept(code);
    let code = read.as_ref().as_ref()?;
    let section = match value {
        Value::Number(n) => code.section(*n)?.0,
        Value::Text(_) => code.text.as_ref()?,
        _ => return None,
    };
    let hex = *COLORS.get(usize::from(section.colour?).checked_sub(1)?)?;
    let [_, r, g, b] = hex.to_be_bytes();
    Some(Color::rgb(r, g, b))
}

/// Excel's 56 numbered colours.
const COLORS: [u32; 56] = [
    0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0xff00ff, 0x00ffff, 0x800000,
    0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xc0c0c0, 0x808080, 0x9999ff, 0x993366,
    0xffffcc, 0xccffff, 0x660066, 0xff8080, 0x0066cc, 0xccccff, 0x000080, 0xff00ff, 0xffff00,
    0x00ffff, 0x800080, 0x800000, 0x008080, 0x0000ff, 0x00ccff, 0xccffff, 0xccffcc, 0xffff99,
    0x99ccff, 0xff99cc, 0xcc99ff, 0xffcc99, 0x3366ff, 0x33cccc, 0x99cc00, 0xffcc00, 0xff9900,
    0xff6600, 0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366,
    0x333399, 0x333333,
];

/// What a code makes of a number.
enum Shown {
    Text(String),
    /// Not a day of Excel's calendar.
    NoDate,
    /// A condition left no section for it.
    NoSection,
}

impl Code {
    /// The section for a number, and whether a minus is put before a
    /// negative one. A section only for negative numbers says so itself.
    /// `None` if no section is for it.
    fn section(&self, x: f64) -> Option<(&Section, bool)> {
        let holds = |section: &Section, without: bool| match section.condition {
            Some(condition) => condition.holds(x),
            None => without,
        };
        let is_negative = |section: &Section| section.condition.is_some_and(|c| c.is_negative());
        match self.numbers.as_slice() {
            [only] => holds(only, true).then_some((only, true)),
            [first, second] => {
                if holds(first, x >= 0.0) {
                    return Some((first, !is_negative(first)));
                }
                let rest_negative = match (first.condition, second.condition) {
                    (_, Some(second)) => second.is_negative(),
                    (Some(first), None) => first.leaves_negative(),
                    (None, None) => true,
                };
                holds(second, true).then_some((second, !rest_negative))
            }
            [first, second, third] => {
                if holds(first, x > 0.0) {
                    Some((first, !is_negative(first)))
                } else if holds(second, x < 0.0) {
                    let own = second.condition.is_none() || is_negative(second);
                    Some((second, !own))
                } else {
                    Some((third, true))
                }
            }
            _ => None,
        }
    }

    fn number(&self, x: f64) -> Shown {
        if !x.is_finite() || self.numbers.is_empty() {
            return Shown::Text(general(x));
        }
        let Some((section, signed)) = self.section(x) else {
            return if self.numbers.len() == 1 {
                Shown::Text(general(x))
            } else {
                Shown::NoSection
            };
        };
        let mut out = String::with_capacity(16);
        let is_zero = match &section.body {
            // Excel puts the minus before mere text too.
            Body::Literal(text) => {
                out.push_str(text);
                false
            }
            Body::Text(_) => return Shown::Text(general(x)),
            Body::General(before, after) => {
                out.push_str(before);
                read_out(x.abs(), section.numerals, &mut out);
                out.push_str(after);
                x == 0.0
            }
            Body::Number(number) => number.write(Decimal::new(x), section.numerals, &mut out),
            Body::Fraction(fraction) => fraction.write(x.abs(), section.numerals, &mut out),
            Body::Date(parts) => {
                let serial = if signed { x } else { x.abs() };
                return match date::write(parts, serial, section.language, section.numerals) {
                    Some(text) => Shown::Text(text),
                    None => Shown::NoDate,
                };
            }
        };
        if x < 0.0 && signed && !is_zero {
            out.insert(0, '-');
        }
        Shown::Text(out)
    }

    fn text(&self, text: &str) -> String {
        match self.text.as_ref().map(|section| &section.body) {
            None => text.to_owned(),
            Some(Body::Text(parts)) => parts
                .iter()
                .map(|part| part.as_deref().unwrap_or(text))
                .collect(),
            Some(Body::Literal(text)) => text.clone(),
            Some(Body::General(before, after)) => format!("{before}{text}{after}"),
            // A fourth section for numbers shows text as it is.
            Some(_) => text.to_owned(),
        }
    }
}

/// General in the numerals of a format. Those of China are read out in
/// full, where General would turn to powers of ten.
fn read_out(x: f64, numerals: Numerals, out: &mut String) {
    let mut digits = Decimal::new(x);
    if numerals == Numerals::Plain || digits.point < -8 {
        out.push_str(&general(x));
        return;
    }
    digits.round((10 - digits.point).clamp(0, 9));
    numerals.read_out(&digits, out);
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
    if is_general(code) {
        return None;
    }
    let read = kept(code);
    let Body::Date(parts) = &read.as_ref().as_ref()?.numbers.first()?.body else {
        return None;
    };
    let is_date = |part: &Part| {
        matches!(
            part,
            Part::Field(
                Field::Year(_)
                    | Field::EraYear(_)
                    | Field::Era(_)
                    | Field::Buddhist(_)
                    | Field::Month(_)
                    | Field::Day(_)
                    | Field::Weekday(_)
                    | Field::SystemDate
            )
        )
    };
    Some(if parts.iter().any(is_date) {
        DateKind::Date
    } else {
        DateKind::Time
    })
}

/// The code of 文本: what is typed stays text.
pub(crate) const TEXT: &str = "@";

/// Whether a format shows numbers in percent.
pub(crate) fn is_percent(code: &str) -> bool {
    if !code.contains('%') {
        return false;
    }
    match &*kept(code) {
        Some(code) => match code.numbers.first().map(|section| &section.body) {
            // A comma after the digits takes three off, a `%` puts two on.
            Some(Body::Number(number)) => number.shift.rem_euclid(3) != 0,
            Some(Body::Fraction(fraction)) => fraction.shift.rem_euclid(3) != 0,
            _ => false,
        },
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn sections_are_chosen_by_their_conditions() {
        let marks = "[>=90]优秀;[>=60]及格;不及格";
        assert_eq!(format_number(95.0, marks), "优秀");
        assert_eq!(format_number(60.0, marks), "及格");
        assert_eq!(format_number(3.0, marks), "不及格");
        assert_eq!(format_number(5.0, "[>9]0;[<0]0"), UNSHOWN);
        assert_eq!(
            text_of(&Value::Number(5.0), "[>9]0;[<0]0"),
            Some("#".repeat(255))
        );
        // A section only for negative numbers shows its own sign.
        assert_eq!(format_number(-30.0, "[<-25]0;[>25]0;0"), "30");
        assert_eq!(format_number(-3.0, "[<-25]0;[>25]0;0"), "-3");
        assert_eq!(format_number(-3.0, "\"甲\""), "-甲");
        assert_eq!(format_value(&Value::Bool(true), ";;;-@-"), "-TRUE-");
        assert_eq!(format_value(&Value::Text("甲".into()), ";;;"), "");
    }

    #[test]
    fn dates_outside_the_calendar_do_not_show() {
        assert_eq!(format_number(-1.0, "yyyy/m/d"), UNSHOWN);
        assert_eq!(format_number(2_958_466.0, "yyyy/m/d"), UNSHOWN);
        assert_eq!(text_of(&Value::Number(-1.0), "yyyy/m/d"), None);
    }

    #[test]
    fn colours_come_from_the_section() {
        let color = |x: f64, code| format_color(&Value::Number(x), code).map(Color::to_hex);
        let code = "[蓝色]0;[Red]-0;[颜色10]0";
        assert_eq!(color(1.0, code).as_deref(), Some("0000FF"));
        assert_eq!(color(-1.0, code).as_deref(), Some("FF0000"));
        assert_eq!(color(0.0, code).as_deref(), Some("008000"));
        assert_eq!(color(1.0, "0;[Red]-0"), None);
    }

    #[test]
    fn date_formats_are_told_from_the_rest() {
        assert_eq!(date_kind("yyyy/m/d h:mm"), Some(DateKind::Date));
        assert_eq!(date_kind("[$-F800]dddd"), Some(DateKind::Date));
        assert_eq!(date_kind("[h]:mm:ss"), Some(DateKind::Time));
        assert_eq!(date_kind("mm:ss.0"), Some(DateKind::Time));
        assert_eq!(date_kind("\"day\"0"), None);
        assert_eq!(date_kind("#,##0"), None);
    }
}
