//! Putting many values into one text.

use super::{MAX_TEXT, length, text};
use crate::cell::CellContent;
use crate::formula::eval::{Calc, Item};
use crate::formula::value::{Res, Val, to_bool, to_number, to_text};
use crate::{CellError, CellRange, CellRef, Value};

pub(super) fn concat(calc: &mut Calc, args: &[Val]) -> Val {
    let mut out = String::new();
    let result = calc.go_through(args, &mut |item| {
        let (Item::Held(value) | Item::Given(value)) = item;
        out.push_str(&to_text(value)?);
        // Whole columns need not be read to their end.
        if out.len() > MAX_TEXT && length(&out) > MAX_TEXT {
            return Err(CellError::Value);
        }
        Ok(())
    });
    Val::from(result.map(|()| Value::Text(out)))
}

pub(super) fn text_join(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let [delimiter, ignore_empty, texts @ ..] = args else {
        return Err(CellError::Value);
    };
    // The delimiters may be several, used in turn.
    let array = calc.array(delimiter)?;
    let mut delimiters = Vec::new();
    for value in array.values().take(MAX_TEXT + 1) {
        delimiters.push(to_text(value)?);
    }
    let ignore_empty = match ignore_empty {
        Val::Missing => true,
        other => to_bool(&calc.single(other.clone()))?,
    };
    let mut out = String::new();
    let mut count = 0;
    let mut add = |part: &str| {
        if ignore_empty && part.is_empty() {
            return Ok(());
        }
        if count > 0 && !delimiters.is_empty() {
            out.push_str(&delimiters[(count - 1) % delimiters.len()]);
        }
        out.push_str(part);
        count += 1;
        if out.len() > MAX_TEXT && length(&out) > MAX_TEXT {
            return Err(CellError::Value);
        }
        Ok(())
    };
    for arg in texts {
        if arg.is_many() && !matches!(arg, Val::Areas(_)) {
            let array = calc.array(arg)?;
            if ignore_empty {
                for value in array.held_values() {
                    add(&to_text(value)?)?;
                }
            } else {
                // Empty cells count too. With a delimiter a whole column
                // of them is soon too long; without one they add nothing.
                let nothing = delimiters.iter().all(String::is_empty);
                let values = array.values().take(if nothing {
                    usize::MAX
                } else {
                    array.len().min(2 * MAX_TEXT)
                });
                for value in values {
                    add(&to_text(value)?)?;
                }
            }
        } else {
            add(&to_text(&calc.single(arg.clone()))?)?;
        }
    }
    text(out)
}

/// Whether text is to be written as in a formula: 0 or 1.
fn is_strict(format: f64) -> Res<bool> {
    match format.trunc() {
        0.0 => Ok(false),
        1.0 => Ok(true),
        _ => Err(CellError::Value),
    }
}

/// A value written out, an error by its name.
fn written(value: &Value, strict: bool) -> String {
    match value {
        Value::Text(text) if strict => format!("\"{}\"", text.replace('"', "\"\"")),
        Value::Error(error) => error.as_str().into(),
        other => to_text(other).unwrap_or_default(),
    }
}

pub(super) fn value_to_text(value: &Value, format: f64) -> Res<Value> {
    text(written(value, is_strict(format)?))
}

pub(super) fn array_to_text(calc: &mut Calc, args: &[Val]) -> Val {
    let build = |calc: &mut Calc| {
        let strict = match args.get(1) {
            Some(Val::V(value)) => is_strict(to_number(value)?)?,
            _ => false,
        };
        let array = match &args[0] {
            // An error is written out too.
            Val::V(value) => crate::formula::value::Array::single(value.clone()).into(),
            other => calc.array(other)?,
        };
        // Even empty places take a separator.
        if array.len() > MAX_TEXT {
            return Err(CellError::Value);
        }
        let mut out = String::new();
        for row in 0..array.rows() {
            for col in 0..array.cols() {
                out.push_str(match (row, col) {
                    (0, 0) => "",
                    (_, 0) if strict => ";",
                    _ if strict => ",",
                    _ => ", ",
                });
                out.push_str(&written(array.get(row, col), strict));
            }
        }
        text(if strict { format!("{{{out}}}") } else { out })
    };
    Val::from(build(calc))
}

/// PHONETIC. Kernova keeps no readings with text, and without one Excel
/// gives the text itself, of several cells all in one. Only text that was
/// typed can have a reading, so results of formulas are passed over.
pub(super) fn phonetic(calc: &mut Calc, args: &[Val]) -> Val {
    let one;
    let areas: &[(usize, CellRange)] = match args.first() {
        Some(Val::Area(sheet, range)) => {
            one = [(*sheet, *range)];
            &one
        }
        Some(Val::Areas(areas)) => areas,
        Some(Val::V(Value::Text(text))) => return Val::V(Value::Text(text.clone())),
        Some(Val::V(Value::Error(error))) => return Val::err(*error),
        _ => return Val::err(CellError::Value),
    };
    let mut out = String::new();
    for (sheet, range) in areas {
        let mut texts: Vec<(CellRef, String)> = Vec::new();
        calc.read(*sheet, *range, &mut |at, value| {
            if let Value::Text(text) = value {
                texts.push((at, text.clone()));
            }
        });
        for (at, part) in texts {
            let cell = calc.sheets.get(*sheet).and_then(|sheet| sheet.cell(at));
            if cell.is_some_and(|cell| matches!(cell.content, CellContent::Value(_))) {
                out.push_str(&part);
            }
            if out.len() > MAX_TEXT && length(&out) > MAX_TEXT {
                return Val::err(CellError::Value);
            }
        }
    }
    Val::V(Value::Text(out))
}

/// T: text as it is, and nothing for other values. Of a range Excel looks
/// at the first cell alone.
pub(super) fn text_only(calc: &mut Calc, args: &[Val]) -> Val {
    let only = |value: &Value| match value {
        Value::Text(_) | Value::Error(_) => value.clone(),
        _ => Value::Text(String::new()),
    };
    match args.first() {
        Some(Val::Array(array)) => Val::from(array.map(only)),
        Some(other) => {
            let value = calc.single(other.clone());
            Val::V(only(&value))
        }
        None => Val::err(CellError::Value),
    }
}
