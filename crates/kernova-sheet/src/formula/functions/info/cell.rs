//! CELL, and what it says of number formats.

use crate::formula::ast::needs_quotes;
use crate::formula::eval::Calc;
use crate::formula::functions::lookup::one_area;
use crate::formula::value::{Array, Res, Val, to_text};
use crate::{CellError, CellRef, DEFAULT_COLUMN_WIDTH, HAlign, Value, column_name};

pub(super) fn cell(calc: &mut Calc, args: &[Val]) -> Res<Val> {
    let kind = match &args[0] {
        Val::V(kind) => to_text(kind)?.to_lowercase(),
        _ => return Err(CellError::Value),
    };
    let (index, at) = match args.get(1) {
        None | Some(Val::Missing) => (calc.sheet, calc.own),
        Some(reference) => {
            let (sheet, range) = one_area(reference)?;
            (sheet, range.start)
        }
    };
    let sheet = calc.sheets.get(index).ok_or(CellError::Ref)?;
    let style = sheet
        .cell(at)
        .and_then(|cell| calc.book.styles.get(cell.style.0 as usize));
    let looks = || Looks::of(style.and_then(|style| style.number_format.as_deref()));
    let flag = |on: bool| Value::Number(f64::from(u8::from(on)));
    let value = match kind.trim() {
        "address" => Value::Text(address(calc, index, at)),
        "col" => Value::Number(f64::from(at.col + 1)),
        "row" => Value::Number(f64::from(at.row + 1)),
        "color" => flag(looks().coloured),
        "parentheses" => flag(looks().bracketed),
        "format" => Value::Text(looks().code()),
        "contents" => calc.cell(index, at),
        // The place of the file is not known here, but what follows the
        // brackets is the sheet's name, which is what this is used for.
        "filename" => Value::Text(format!("[工作簿]{}", sheet.name())),
        // Kernova has no locked cells to unlock yet; Excel's are locked
        // unless they say otherwise.
        "protect" => flag(true),
        "prefix" => {
            let align = style.map(|style| style.h_align).unwrap_or_default();
            let text = matches!(calc.cell(index, at), Value::Text(_));
            Value::Text(prefix(align, text).to_owned())
        }
        "type" => Value::Text(
            match calc.cell(index, at) {
                Value::Empty => "b",
                Value::Text(_) => "l",
                _ => "v",
            }
            .to_owned(),
        ),
        "width" => {
            let width = sheet.column_width(at.col);
            let default = width == DEFAULT_COLUMN_WIDTH;
            return Array::row(vec![Value::Number(width.round()), Value::Bool(default)])
                .map(Val::from);
        }
        _ => return Err(CellError::Value),
    };
    Ok(Val::V(value))
}

/// A cell's address, with its sheet if that is not the formula's own.
fn address(calc: &Calc, sheet: usize, at: CellRef) -> String {
    let cell = format!("${}${}", column_name(at.col), at.row + 1);
    match calc.sheets.get(sheet) {
        Some(other) if sheet != calc.sheet => {
            let name = other.name();
            if needs_quotes(name) {
                format!("'{}'!{cell}", name.replace('\'', "''"))
            } else {
                format!("{name}!{cell}")
            }
        }
        _ => cell,
    }
}

/// The sign Lotus 1-2-3 put before text to say how it is aligned.
fn prefix(align: HAlign, text: bool) -> &'static str {
    match align {
        _ if !text => "",
        HAlign::General | HAlign::Left => "'",
        HAlign::Right => "\"",
        HAlign::Center => "^",
        HAlign::Fill => "\\",
        HAlign::Justify | HAlign::CenterAcross => "",
    }
}

/// What CELL tells of a number format.
#[derive(Debug, Default)]
struct Looks {
    /// The first part of the format, without what it writes as it stands.
    marks: String,
    currency: bool,
    /// Whether it has a colour for negative numbers.
    coloured: bool,
    /// Whether it puts all or positive numbers in parentheses.
    bracketed: bool,
}

impl Looks {
    fn of(format: Option<&str>) -> Looks {
        let mut looks = Looks::default();
        let mut section = 0;
        let mut chars = format.unwrap_or_default().chars();
        while let Some(c) = chars.next() {
            let first = section == 0;
            // What is written as it stands: parentheses and signs of money
            // tell something there too.
            let mut written = |c: char| {
                looks.bracketed |= first && c == '(';
                looks.currency |= first && is_currency(c);
            };
            match c {
                ';' => section += 1,
                '"' => chars.by_ref().take_while(|c| *c != '"').for_each(written),
                '\\' => chars.next().into_iter().for_each(written),
                '_' | '*' => {
                    chars.next();
                }
                '[' => {
                    let inside: String = chars.by_ref().take_while(|c| *c != ']').collect();
                    if let Some(money) = inside.strip_prefix('$') {
                        looks.currency |= first && !money.starts_with('-') && !money.is_empty();
                    } else if inside.chars().all(|c| "hmsHMS".contains(c)) {
                        if first {
                            looks.marks.push_str(&inside.to_lowercase());
                        }
                    } else {
                        looks.coloured |= section == 1 && is_colour(&inside);
                    }
                }
                _ => {
                    written(c);
                    if first {
                        looks.marks.extend(c.to_lowercase());
                    }
                }
            }
        }
        looks
    }

    /// The code for the format, such as `F2` or `D1`.
    fn code(&self) -> String {
        let mut code = self.date().map_or_else(|| self.number(), str::to_owned);
        if self.coloured {
            code.push('-');
        }
        if self.bracketed {
            code.push_str("()");
        }
        code
    }

    /// The code of a date or a time.
    fn date(&self) -> Option<&'static str> {
        let marks = self.marks.as_str();
        if marks.contains("general") || marks.contains(['0', '#', '?', '@']) && !has_time(marks) {
            return None;
        }
        let half_days =
            marks.contains("am/pm") || marks.contains("a/p") || marks.contains("上午/下午");
        let marks = marks.replace("am/pm", "").replace("a/p", "");
        let has = |c: char| marks.contains(c);
        let (year, day) = (has('y') || has('e'), has('d'));
        let time = has('h') || has('s');
        if !year && !day && time {
            return Some(match (half_days, has('s')) {
                (true, true) => "D6",
                (true, false) => "D7",
                (false, true) => "D8",
                (false, false) => "D9",
            });
        }
        if !year && !day && !has('m') {
            return None;
        }
        // Three letters or more are the month's name.
        let named = marks.contains("mmm");
        Some(match (named, year, day) {
            (true, true, true) => "D1",
            (true, false, true) => "D2",
            (_, _, false) => "D3",
            (false, false, true) => "D5",
            (false, true, true) => "D4",
        })
    }

    /// The code of a number.
    fn number(&self) -> String {
        let marks = self.marks.as_str();
        let digits = |c: char| matches!(c, '0' | '#' | '?');
        if !marks.contains(digits) || marks.contains('/') || marks.contains('@') {
            return "G".to_owned();
        }
        let (mantissa, scientific) = match marks.find("e+").or_else(|| marks.find("e-")) {
            Some(at) => (&marks[..at], true),
            None => (marks, false),
        };
        let decimals = mantissa
            .split_once('.')
            .map_or(0, |(_, after)| after.chars().filter(|c| digits(*c)).count());
        // A comma after the last digit divides by a thousand instead.
        let grouped = mantissa
            .split(',')
            .skip(1)
            .any(|after| after.contains(digits));
        let kind = if marks.contains('%') {
            'P'
        } else if scientific {
            'S'
        } else if self.currency {
            'C'
        } else if grouped {
            ','
        } else {
            'F'
        };
        format!("{kind}{decimals}")
    }
}

/// Whether a format with digits in it still is one of a time, such as
/// `mm:ss.0`.
fn has_time(marks: &str) -> bool {
    marks.contains("ss") || marks.contains('h')
}

fn is_currency(c: char) -> bool {
    matches!(c, '$' | '¥' | '￥' | '€' | '£' | '₩' | '₹' | '฿')
}

fn is_colour(name: &str) -> bool {
    let name = name.to_lowercase();
    const NAMES: [&str; 16] = [
        "black",
        "blue",
        "cyan",
        "green",
        "magenta",
        "red",
        "white",
        "yellow",
        "黑色",
        "蓝色",
        "青色",
        "绿色",
        "洋红色",
        "红色",
        "白色",
        "黄色",
    ];
    NAMES.contains(&name.as_str()) || name.starts_with("color") || name.starts_with("颜色")
}

#[cfg(test)]
mod tests {
    use super::Looks;

    #[test]
    fn number_formats_have_their_codes() {
        // The table on Microsoft's page of CELL.
        let table = [
            ("General", "G"),
            ("0", "F0"),
            ("#,##0", ",0"),
            ("0.00", "F2"),
            ("#,##0.00", ",2"),
            ("$#,##0_);($#,##0)", "C0"),
            ("$#,##0_);[Red]($#,##0)", "C0-"),
            ("$#,##0.00_);($#,##0.00)", "C2"),
            ("$#,##0.00_);[Red]($#,##0.00)", "C2-"),
            ("0%", "P0"),
            ("0.00%", "P2"),
            ("0.00E+00", "S2"),
            ("# ?/?", "G"),
            ("# ??/??", "G"),
            ("m/d/yy", "D4"),
            ("m/d/yy h:mm", "D4"),
            ("mm/dd/yy", "D4"),
            ("d-mmm-yy", "D1"),
            ("dd-mmm-yy", "D1"),
            ("d-mmm", "D2"),
            ("dd-mmm", "D2"),
            ("mmm-yy", "D3"),
            ("mm/dd", "D5"),
            ("h:mm AM/PM", "D7"),
            ("h:mm:ss AM/PM", "D6"),
            ("h:mm", "D9"),
            ("h:mm:ss", "D8"),
            // And others written the same ways.
            ("@", "G"),
            ("0.0,", "F1"),
            ("(0.0)", "F1()"),
            ("\"¥\"#,##0.00;[红色]\"¥\"-#,##0.00", "C2-"),
            ("[$€-407]#,##0.0", "C1"),
            ("[$-409]d-mmm-yy", "D1"),
            ("_ ¥* #,##0.00_ ;_ ¥* -#,##0.00_ ", "C2"),
            ("yyyy\"年\"m\"月\"d\"日\"", "D4"),
            ("yyyy-mm-dd", "D4"),
        ];
        for (format, code) in table {
            assert_eq!(Looks::of(Some(format)).code(), code, "{format}");
        }
        assert_eq!(Looks::of(None).code(), "G");
    }
}
