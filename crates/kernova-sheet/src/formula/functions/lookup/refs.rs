//! Functions about references: where they are, and making others of them.

use super::super::logical::{chosen, pick_each};
use super::super::web::is_web_address;
use super::{int, opt_int, part, size, truth, value};
use crate::cell::{MAX_COLS, MAX_ROWS, column_name};
use crate::formula::ast::needs_quotes;
use crate::formula::eval::Calc;
use crate::formula::functions::Args;
use crate::formula::node::{Node, SheetRef};
use crate::formula::value::{Array, Res, Val, to_number, to_text};
use crate::{CellError, CellRange, CellRef, Value};
use std::fmt::Write;

pub(super) fn address(a: &Args) -> Res<Value> {
    let (row, col) = (a.int(0)?, a.int(1)?);
    // Left out between commas they are as if not there at all.
    let kind = a.opt_num(2)?.map_or(1.0, f64::trunc);
    let a1 = !a.given(3) || a.truth(3)?;
    if !(1.0..=f64::from(MAX_ROWS)).contains(&row)
        || !(1.0..=f64::from(MAX_COLS)).contains(&col)
        || !(1.0..=4.0).contains(&kind)
    {
        return Err(CellError::Value);
    }
    let (row_abs, col_abs) = (kind <= 2.0, kind == 1.0 || kind == 3.0);
    let mut out = String::new();
    if a.given(4) {
        let sheet = a.text(4)?;
        if !sheet.is_empty() && needs_quotes(&sheet) {
            let _ = write!(out, "'{}'", sheet.replace('\'', "''"));
        } else {
            out.push_str(&sheet);
        }
        out.push('!');
    }
    if a1 {
        let sign = |absolute| if absolute { "$" } else { "" };
        let letters = column_name(col as u32 - 1);
        let _ = write!(out, "{}{letters}{}{row}", sign(col_abs), sign(row_abs));
    } else {
        let mut side = |letter, n, absolute| {
            let _ = if absolute {
                write!(out, "{letter}{n}")
            } else {
                write!(out, "{letter}[{n}]")
            };
        };
        side('R', row, row_abs);
        side('C', col, col_abs);
    }
    Ok(out.into())
}

pub(super) fn areas(args: &[Val]) -> Res<Value> {
    match &args[0] {
        Val::V(Value::Error(error)) => Err(*error),
        Val::Area(..) => Ok(Value::Number(1.0)),
        Val::Areas(areas) => Ok(Value::Number(areas.len() as f64)),
        _ => Err(CellError::Value),
    }
}

pub(super) fn choose(calc: &mut Calc, args: &[Node]) -> Val {
    let index = calc.eval(&args[0]);
    let choices = &args[1..];
    let place = |value: &Value| -> Res<usize> {
        let index = to_number(value)?.trunc();
        if index < 1.0 || index > choices.len() as f64 {
            return Err(CellError::Value);
        }
        Ok(index as usize - 1)
    };
    match calc.settled(index) {
        Val::Array(array) => {
            let choices: Vec<&Node> = choices.iter().collect();
            pick_each(calc, &[array], &choices, |index| {
                place(index[0]).map_err(Value::Error)
            })
        }
        Val::V(value) => match place(&value) {
            Ok(at) => chosen(calc, &choices[at]),
            Err(error) => Val::err(error),
        },
        _ => Val::err(CellError::Value),
    }
}

/// The one range a reference is to; `#VALUE!` for what is no reference.
pub(in crate::formula::functions) fn one_area(val: &Val) -> Res<(usize, CellRange)> {
    match val {
        Val::Area(sheet, range) => Ok((*sheet, *range)),
        Val::V(Value::Error(error)) => Err(*error),
        // Kept apart from what is no reference at all.
        Val::Areas(_) => Err(CellError::Ref),
        _ => Err(CellError::Value),
    }
}

/// ROW, or COLUMN if not of `rows`.
pub(super) fn places(calc: &mut Calc, args: &[Val], rows: bool) -> Res<Val> {
    let range = match args.first() {
        None => CellRange::cell(calc.own),
        Some(val) => one_area(val)?.1,
    };
    let (first, last) = if rows {
        (range.start.row, range.end.row)
    } else {
        (range.start.col, range.end.col)
    };
    let place = |i: u32| Value::Number(f64::from(i) + 1.0);
    if first == last {
        return Ok(Val::V(place(first)));
    }
    let places = (first..=last).map(place).collect();
    if rows {
        Array::column(places)
    } else {
        Array::row(places)
    }
    .map(Val::from)
}

/// ROWS, or COLUMNS if not of `rows`.
pub(super) fn count_lines(calc: &mut Calc, args: &[Val], rows: bool) -> Res<Value> {
    if matches!(args[0], Val::Areas(_)) {
        return Err(CellError::Ref);
    }
    let (r, c) = size(calc, &args[0])?;
    Ok(Value::Number(if rows { r } else { c } as f64))
}

pub(super) fn index(calc: &mut Calc, args: &[Val]) -> Res<Val> {
    let area = opt_int(args, 3)?.unwrap_or(1.0);
    let source = match &args[0] {
        Val::Areas(areas) => {
            if area < 1.0 {
                return Err(CellError::Value);
            }
            let (sheet, range) = *areas.get(area as usize - 1).ok_or(CellError::Ref)?;
            Val::Area(sheet, range)
        }
        other if area == 1.0 => other.clone(),
        _ if area < 1.0 => return Err(CellError::Value),
        _ => return Err(CellError::Ref),
    };
    let (rows, cols) = size(calc, &source)?;
    let row = int(args, 1)?;
    let col = args.get(2).map(|_| int(args, 2)).transpose()?;
    if row < 0.0 || col.is_some_and(|col| col < 0.0) {
        return Err(CellError::Value);
    }
    // A single row takes its one index along it.
    let (row, col) = match col {
        None if rows == 1 && cols > 1 => (1.0, row),
        None => (row, if cols == 1 { 1.0 } else { 0.0 }),
        Some(col) => (row, col),
    };
    if row > rows as f64 || col > cols as f64 {
        return Err(CellError::Ref);
    }
    let (row, col) = (row as usize, col as usize);
    let from = (row.saturating_sub(1), col.saturating_sub(1));
    let size = (
        if row == 0 { rows } else { 1 },
        if col == 0 { cols } else { 1 },
    );
    part(calc, &source, from, size)
}

pub(super) fn offset(args: &[Val]) -> Res<Val> {
    let (sheet, range) = match &args[0] {
        Val::Areas(_) => return Err(CellError::Value),
        other => one_area(other)?,
    };
    let (rows, cols) = (int(args, 1)?, int(args, 2)?);
    let height = opt_int(args, 3)?.unwrap_or(f64::from(range.rows()));
    let width = opt_int(args, 4)?.unwrap_or(f64::from(range.cols()));
    // A negative height goes up from the row it starts at.
    let span = |start: u32, by: f64, length: f64, most: u32| -> Res<(u32, u32)> {
        let first = f64::from(start) + by;
        let last = first + length - length.signum();
        let (low, high) = (first.min(last), first.max(last));
        if length == 0.0 || low < 0.0 || high >= f64::from(most) {
            return Err(CellError::Ref);
        }
        Ok((low as u32, high as u32))
    };
    let (top, bottom) = span(range.start.row, rows, height, MAX_ROWS)?;
    let (left, right) = span(range.start.col, cols, width, MAX_COLS)?;
    Ok(Val::Area(
        sheet,
        CellRange {
            start: CellRef::new(top, left),
            end: CellRef::new(bottom, right),
        },
    ))
}

pub(super) fn indirect(calc: &mut Calc, args: &[Val]) -> Res<Val> {
    let text = to_text(&value(args, 0))?;
    let a1 = args.len() < 2 || truth(args, 1)?;
    if !a1 {
        return r1c1(calc, text.trim());
    }
    if text.trim_start().starts_with('=') {
        return Err(CellError::Ref);
    }
    let node = calc
        .book
        .compile(&text, calc.own, calc.sheet)
        .ok_or(CellError::Ref)?;
    let is_reference = match &node {
        Node::Ref(area) => !matches!(area.sheet, SheetRef::Span(..)),
        Node::Spilled(_) => true,
        // A name will do if it stands for cells, but not one that works
        // them out, as with OFFSET.
        Node::Defined(name) => matches!(
            calc.book.defined.get(name),
            Some(Some(node)) if matches!(**node, Node::Ref(_))
        ),
        _ => false,
    };
    if !is_reference {
        return Err(CellError::Ref);
    }
    match calc.eval(&node) {
        val if val.is_reference() => Ok(val),
        Val::V(Value::Error(error)) => Err(error),
        _ => Err(CellError::Ref),
    }
}

/// One corner of a reference in R1C1 style: a row, a column or both.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Corner {
    row: Option<u32>,
    col: Option<u32>,
}

/// `R3` or `C3` at the start of `text`, or with `[…]` or nothing after the
/// letter so far from `own`, and what follows. The outer `None` is for a
/// letter that is not there, the inner for a number that is wrong.
fn side(text: &str, letter: char, own: u32, most: u32) -> Option<Option<(u32, &str)>> {
    let rest = text.strip_prefix([letter, letter.to_ascii_lowercase()])?;
    let digits = |text: &str| {
        let end = text
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(text.len());
        (text[..end].to_owned(), end)
    };
    if let Some(inside) = rest.strip_prefix('[') {
        let end = inside.find(']');
        return Some(end.and_then(|end| {
            let by: i64 = inside[..end].trim().parse().ok()?;
            // Past the edge it comes in again on the other side, but not
            // from further away than the sheet is long.
            if by.unsigned_abs() >= u64::from(most) {
                return None;
            }
            let at = (i64::from(own) + by).rem_euclid(i64::from(most));
            Some((at as u32, &inside[end + 1..]))
        }));
    }
    let (number, end) = digits(rest);
    if number.is_empty() {
        return Some(Some((own, rest)));
    }
    let at = number
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=most).contains(n));
    Some(at.map(|n| (n - 1, &rest[end..])))
}

fn corner(text: &str, own: CellRef) -> Option<Corner> {
    let mut corner = Corner {
        row: None,
        col: None,
    };
    let mut rest = text;
    if let Some(row) = side(rest, 'R', own.row, MAX_ROWS) {
        let (row, after) = row?;
        corner.row = Some(row);
        rest = after;
    }
    if let Some(col) = side(rest, 'C', own.col, MAX_COLS) {
        let (col, after) = col?;
        corner.col = Some(col);
        rest = after;
    }
    (rest.is_empty() && !text.is_empty()).then_some(corner)
}

/// Splits `'表 1'!R1C1` into the sheet's name and the rest.
fn sheet_and_rest(text: &str) -> Option<(Option<String>, &str)> {
    if let Some(quoted) = text.strip_prefix('\'') {
        let mut from = 0;
        while let Some(at) = quoted[from..].find('\'').map(|at| at + from) {
            if quoted[at + 1..].starts_with('\'') {
                from = at + 2;
                continue;
            }
            let rest = quoted[at + 1..].strip_prefix('!')?;
            return Some((Some(quoted[..at].replace("''", "'")), rest));
        }
        return None;
    }
    Some(match text.split_once('!') {
        Some((sheet, rest)) => (Some(sheet.to_owned()), rest),
        None => (None, text),
    })
}

fn r1c1(calc: &Calc, text: &str) -> Res<Val> {
    let wrong = CellError::Ref;
    let (sheet, rest) = sheet_and_rest(text).ok_or(wrong)?;
    let sheet = match sheet {
        None => calc.sheet,
        Some(name) => *calc.book.sheets.get(&name.to_lowercase()).ok_or(wrong)?,
    };
    let (first, last) = rest.split_once(':').unwrap_or((rest, rest));
    let a = corner(first, calc.own).ok_or(wrong)?;
    let b = corner(last, calc.own).ok_or(wrong)?;
    let (a, b) = match (a.row, a.col, b.row, b.col) {
        (Some(r), Some(c), Some(r2), Some(c2)) => (CellRef::new(r, c), CellRef::new(r2, c2)),
        (Some(r), None, Some(r2), None) => (CellRef::new(r, 0), CellRef::new(r2, MAX_COLS - 1)),
        (None, Some(c), None, Some(c2)) => (CellRef::new(0, c), CellRef::new(MAX_ROWS - 1, c2)),
        _ => return Err(wrong),
    };
    Ok(Val::Area(sheet, CellRange::new(a, b)))
}

/// Excel gives no formula longer than this.
const LONGEST_FORMULA: usize = 8192;

pub(super) fn formula_text(calc: &mut Calc, args: &[Val]) -> Res<Val> {
    let (sheet, range) = one_area(&args[0])?;
    let text = |at: CellRef| {
        calc.sheets
            .get(sheet)
            .and_then(|sheet| sheet.cell(at)?.formula_text())
            .filter(|text| text.chars().count() < LONGEST_FORMULA)
            .map_or(Value::Error(CellError::Na), |text| {
                Value::Text(format!("={text}"))
            })
    };
    each_cell(calc, sheet, range, text, Value::Error(CellError::Na))
}

/// What `f` says of each cell of a range; `rest` is what it says of cells
/// that hold nothing.
pub(in crate::formula::functions) fn each_cell(
    calc: &Calc,
    sheet: usize,
    range: CellRange,
    f: impl Fn(CellRef) -> Value,
    rest: Value,
) -> Res<Val> {
    if range.start == range.end {
        return Ok(Val::V(f(range.start)));
    }
    let size = (range.rows() as usize, range.cols() as usize);
    let Some(used) = calc.clip(sheet, range) else {
        return Ok(Array::with_rest(size, (0, 0), Vec::new(), rest).into());
    };
    if used.len() > crate::formula::value::MAX_ARRAY {
        return Err(CellError::Num);
    }
    let held = (used.rows() as usize, used.cols() as usize);
    let data = used.iter().map(f).collect();
    Ok(Array::with_rest(size, held, data, rest).into())
}

/// Kernova has no pivot tables yet, so no reference is to one.
pub(super) fn get_pivot_data(args: &[Val]) -> Res<Value> {
    if let Some(error) = args.iter().find_map(Val::error) {
        return Err(error);
    }
    Err(CellError::Ref)
}

pub(super) fn hyperlink(a: &Args) -> Res<Value> {
    let address = a.text(0)?;
    if a.len() < 2 {
        return Ok(address.into());
    }
    match a.value(1) {
        Value::Error(error) => Err(*error),
        shown => Ok(shown.clone()),
    }
}

/// Checks the arguments as Excel does; the picture itself is not fetched.
pub(super) fn image(a: &Args) -> Res<Value> {
    let is_text = |i: usize| match a.value(i) {
        Value::Error(error) => Err(*error),
        Value::Text(_) => Ok(true),
        value => Ok(value.is_empty() && i > 0),
    };
    let texts = is_text(0)? && is_text(1)?;
    let sizing = a.int(2)?;
    let sides = [a.opt_num(3)?, a.opt_num(4)?];
    let own_size = sizing == 3.0;
    let sizes_fit = if own_size {
        sides.iter().any(Option::is_some) && sides.iter().flatten().all(|side| *side >= 1.0)
    } else {
        sides.iter().all(Option::is_none)
    };
    if !texts || !(0.0..=3.0).contains(&sizing) || !sizes_fit || !is_web_address(&a.text(0)?, true)
    {
        return Err(CellError::Value);
    }
    Err(CellError::Blocked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r1c1_corners() {
        let own = CellRef::new(4, 2);
        let is = |text: &str, row: Option<u32>, col: Option<u32>| {
            assert_eq!(corner(text, own), Some(Corner { row, col }), "{text}");
        };
        is("R1C1", Some(0), Some(0));
        is("r2c", Some(1), Some(2));
        is("R[-1]C[3]", Some(3), Some(5));
        is("R[-5]C", Some(MAX_ROWS - 1), Some(2));
        is("C4", None, Some(3));
        is("R", Some(4), None);
        for text in [
            "", "B2", "R0C1", "R1C1x", "R[1", "R[x]C", "R1C16385", "C1R1",
        ] {
            assert_eq!(corner(text, own), None, "{text}");
        }
        assert_eq!(
            sheet_and_rest("'a''b!'!R1"),
            Some((Some("a'b!".to_owned()), "R1"))
        );
        assert_eq!(sheet_and_rest("'a"), None);
    }
}
