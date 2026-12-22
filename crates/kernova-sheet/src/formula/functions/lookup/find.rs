//! LOOKUP, VLOOKUP, HLOOKUP, MATCH, XLOOKUP and XMATCH.

use super::{choice, given, int, part, size, value};
use crate::formula::eval::Calc;
use crate::formula::functions::search::{
    Indexes, Line, Matching, Way, find_exact, find_new, find_sorted, find_sorted_down,
};
use crate::formula::functions::text::regex::fits;
use crate::formula::value::{Array, Res, Val, to_bool, to_number};
use crate::{CellError, Value};
use std::sync::Arc;

/// What to look for: an error is passed on.
fn needle(args: &[Val]) -> Res<Value> {
    match value(args, 0) {
        Value::Error(error) => Err(error),
        needle => Ok(needle),
    }
}

/// Text that may be looked for with wildcards has 255 characters at most.
fn short(needle: &Value) -> Res<&Value> {
    match needle {
        Value::Text(text) if text.encode_utf16().count() > 255 => Err(CellError::Value),
        needle => Ok(needle),
    }
}

/// VLOOKUP, or HLOOKUP if not `vertical`.
pub(super) fn look_up(calc: &mut Calc, args: &[Val], vertical: bool) -> Res<Value> {
    let needle = needle(args)?;
    let table = calc.array(&args[1])?;
    let index = int(args, 2)?;
    let near = match args.get(3) {
        None => true,
        Some(_) => to_bool(&value(args, 3))?,
    };
    if index < 1.0 {
        return Err(CellError::Value);
    }
    let width = if vertical { table.cols() } else { table.rows() };
    if index > width as f64 {
        return Err(CellError::Ref);
    }
    let keys = if vertical {
        Line::column(&table, 0)
    } else {
        Line::row(&table, 0)
    };
    let found = if near {
        find_sorted(&needle, keys)
    } else {
        find_exact(&mut calc.indexes, short(&needle)?, keys)
    }
    .ok_or(CellError::Na)?;
    let offset = index as usize - 1;
    Ok(if vertical {
        table.get(found, offset)
    } else {
        table.get(offset, found)
    }
    .clone())
}

pub(super) fn match_(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let needle = needle(args)?;
    let kind = match args.get(2) {
        None => 1.0,
        Some(_) => to_number(&value(args, 2))?,
    };
    let array = calc.array(&args[1])?;
    let line = Line::of(&array).ok_or(CellError::Na)?;
    let found = if kind == 0.0 {
        find_exact(&mut calc.indexes, short(&needle)?, line)
    } else if kind > 0.0 {
        find_sorted(&needle, line)
    } else {
        find_sorted_down(&needle, line)
    };
    place(found)
}

/// A place counted from 1.
fn place(found: Option<usize>) -> Res<Value> {
    found
        .map(|at| Value::Number((at + 1) as f64))
        .ok_or(CellError::Na)
}

pub(super) fn lookup(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let needle = needle(args)?;
    let array = calc.array(&args[1])?;
    if args.len() == 2 {
        // The longer side is looked along, and the last line across from
        // it gives the answer.
        let wide = array.cols() > array.rows();
        let line = if wide {
            Line::row(&array, 0)
        } else {
            Line::column(&array, 0)
        };
        let found = find_sorted(&needle, line).ok_or(CellError::Na)?;
        return Ok(if wide {
            array.get(array.rows() - 1, found)
        } else {
            array.get(found, array.cols() - 1)
        }
        .clone());
    }
    let line = Line::of(&array).ok_or(CellError::Na)?;
    let found = find_sorted(&needle, line).ok_or(CellError::Na)?;
    let results = calc.array(&args[2])?;
    let results = Line::of(&results).ok_or(CellError::Na)?;
    if found >= results.len() {
        return Err(CellError::Na);
    }
    Ok(results.get(found).clone())
}

/// Where XLOOKUP and XMATCH find a value, their modes being the arguments
/// from `modes` on.
fn find_place(
    indexes: &mut Indexes,
    needle: &Value,
    lookup: &Arc<Array>,
    args: &[Val],
    modes: usize,
) -> Res<Option<usize>> {
    let matching = match choice(args, modes, 0, (-1, 3))? {
        -1 => Matching::Smaller,
        1 => Matching::Larger,
        2 => Matching::Wildcard,
        3 => Matching::Regex,
        _ => Matching::Exact,
    };
    let way = match choice(args, modes + 1, 1, (-2, 2))? {
        1 => Way::Forwards,
        -1 => Way::Backwards,
        2 => Way::Halving { down: false },
        -2 => Way::Halving { down: true },
        _ => return Err(CellError::Value),
    };
    let halving = matches!(way, Way::Halving { .. });
    if halving && matches!(matching, Matching::Wildcard | Matching::Regex) {
        return Err(CellError::Value);
    }
    let line = Line::of(lookup).ok_or(CellError::Value)?;
    if matching != Matching::Regex {
        return Ok(find_new(indexes, needle, line, matching, way, &|_| false));
    }
    let Value::Text(pattern) = needle else {
        return Ok(None);
    };
    let fits = fits(pattern)?;
    Ok(find_new(indexes, needle, line, matching, way, &*fits))
}

pub(super) fn x_match(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let needle = needle(args)?;
    let lookup = calc.array(&args[1])?;
    place(find_place(&mut calc.indexes, &needle, &lookup, args, 2)?)
}

/// XLOOKUP: the row of the return array across from the value found in a
/// column, or the column below one found in a row.
pub(super) fn x_lookup(calc: &mut Calc, args: &[Val]) -> Res<Val> {
    let needle = needle(args)?;
    let lookup = calc.array(&args[1])?;
    let (rows, cols) = size(calc, &args[2])?;
    let down = lookup.cols() == 1 && lookup.rows() == rows;
    let across = lookup.rows() == 1 && lookup.cols() == cols;
    if !down && !across {
        return Err(CellError::Value);
    }
    match find_place(&mut calc.indexes, &needle, &lookup, args, 4)? {
        Some(at) if down => part(calc, &args[2], (at, 0), (1, cols)),
        Some(at) => part(calc, &args[2], (0, at), (rows, 1)),
        None if given(args, 3) => Ok(args[3].clone()),
        None => Err(CellError::Na),
    }
}
