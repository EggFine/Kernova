//! Taking arrays apart and putting them together: TAKE, DROP, HSTACK,
//! TOCOL, WRAPROWS and the like.

use super::{Lines, by_lines, choice, given, int, opt_int, part, size, truth, value};
use crate::formula::eval::Calc;
use crate::formula::value::{Array, MAX_ARRAY, Res, Stack, Val, to_number};
use crate::{CellError, Value};
use std::sync::Arc;

/// CHOOSEROWS, or CHOOSECOLS if not of `rows`.
pub(super) fn choose_lines(calc: &mut Calc, args: &[Val], rows: bool) -> Res<Array> {
    let array = calc.array(&args[0])?;
    let count = if rows { array.rows() } else { array.cols() } as f64;
    let mut chosen = Vec::new();
    for arg in &args[1..] {
        let numbers = calc.array(arg)?;
        if numbers.len() as u64 > MAX_ARRAY {
            return Err(CellError::Num);
        }
        for number in numbers.values() {
            let n = to_number(number)?.trunc();
            if n == 0.0 || n.abs() > count {
                return Err(CellError::Value);
            }
            chosen.push(if n > 0.0 { n - 1.0 } else { count + n } as usize);
        }
    }
    by_lines(&array, rows, |_| Ok(Lines::all(chosen)))
}

/// TAKE, or DROP. What is left of a reference stays one.
pub(super) fn take(calc: &mut Calc, args: &[Val], drop: bool) -> Res<Val> {
    let (rows, cols) = size(calc, &args[0])?;
    // Where the lines to keep start, and how many they are.
    let span = |all: usize, n: Option<f64>| -> Res<(usize, usize)> {
        let Some(n) = n else {
            return Ok((0, all));
        };
        let count = (n.abs() as usize).min(all);
        let (from, count) = match (drop, n < 0.0) {
            (false, false) => (0, count),
            (false, true) => (all - count, count),
            (true, false) => (count, all - count),
            (true, true) => (0, all - count),
        };
        if count == 0 {
            return Err(CellError::Calc);
        }
        Ok((from, count))
    };
    let by = (opt_int(args, 1)?, opt_int(args, 2)?);
    let (top, height) = span(rows, by.0)?;
    let (left, width) = span(cols, by.1)?;
    part(calc, &args[0], (top, left), (height, width))
}

pub(super) fn expand(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    let array = calc.array(&args[0])?;
    let side = |i: usize, now: usize| -> Res<usize> {
        match opt_int(args, i)? {
            None => Ok(now),
            Some(n) if n < now as f64 => Err(CellError::Value),
            Some(n) if n * now as f64 > MAX_ARRAY as f64 => Err(CellError::Num),
            Some(n) => Ok(n as usize),
        }
    };
    let (rows, cols) = (side(1, array.rows())?, side(2, array.cols())?);
    let pad = padding(args, 3);
    Array::build(rows, cols, |r, c| {
        if r < array.rows() && c < array.cols() {
            array.get(r, c).clone()
        } else {
            pad.clone()
        }
    })
}

/// What to fill up with: `#N/A` unless told.
fn padding(args: &[Val], i: usize) -> Value {
    if i < args.len() {
        value(args, i)
    } else {
        Value::Error(CellError::Na)
    }
}

/// VSTACK, or HSTACK if not `down`.
pub(super) fn stack(calc: &mut Calc, args: &[Val], down: bool) -> Res<Val> {
    let has_functions = |val: &Val| match val {
        Val::Stack(stack) => !stack.has_references(),
        other => matches!(other, Val::Lambda(_)),
    };
    if args.iter().any(has_functions) {
        return stack_functions(calc, args, down);
    }
    let mut parts = Vec::with_capacity(args.len());
    for arg in args {
        let array = match arg {
            // An error is a value among the others here.
            Val::V(value) => Arc::new(Array::single(value.clone())),
            other => calc.array(other)?,
        };
        parts.push(if down {
            Arc::new(array.transposed())
        } else {
            array
        });
    }
    let side_by_side = beside(&parts)?;
    Ok(if down {
        side_by_side.transposed()
    } else {
        side_by_side
    }
    .into())
}

/// Arrays from left to right.
fn beside(parts: &[Arc<Array>]) -> Res<Array> {
    let rows = parts.iter().map(|part| part.rows()).max().unwrap_or(0);
    let cols = parts.iter().map(|part| part.cols()).sum();
    let rest = parts[0].rest();
    // The rows no part holds are alike only if every part goes on to the
    // end with the same.
    let alike = parts
        .iter()
        .all(|part| part.rows() == rows && part.rest() == rest);
    let held = if alike {
        parts.iter().map(|part| part.held().0).max().unwrap_or(0)
    } else {
        rows
    };
    if held as u64 * cols as u64 > MAX_ARRAY {
        return Err(CellError::Num);
    }
    let mut data = Vec::with_capacity(held * cols);
    for r in 0..held {
        for part in parts {
            for c in 0..part.cols() {
                data.push(if r < part.rows() {
                    part.get(r, c).clone()
                } else {
                    Value::Error(CellError::Na)
                });
            }
        }
    }
    Ok(Array::with_rest(
        (rows, cols),
        (held, cols),
        data,
        rest.clone(),
    ))
}

/// The same for functions, as GROUPBY takes them.
fn stack_functions(calc: &mut Calc, args: &[Val], down: bool) -> Res<Val> {
    let mut parts: Vec<Arc<Stack>> = Vec::with_capacity(args.len());
    for arg in args {
        parts.push(match arg {
            Val::Stack(stack) => stack.clone(),
            Val::Lambda(_) | Val::V(_) => Arc::new(Stack {
                rows: 1,
                cols: 1,
                vals: vec![arg.clone()],
            }),
            other => {
                let array = calc.array(other)?;
                if array.len() > 0x1_0000 {
                    return Err(CellError::Value);
                }
                Arc::new(Stack {
                    rows: array.rows(),
                    cols: array.cols(),
                    vals: array.values().cloned().map(Val::V).collect(),
                })
            }
        });
    }
    let missing = Val::err(CellError::Na);
    let (tallest, widest) = (
        parts.iter().map(|part| part.rows).max().unwrap_or(0),
        parts.iter().map(|part| part.cols).max().unwrap_or(0),
    );
    let mut vals = Vec::new();
    let at = |part: &Stack, r: usize, c: usize| {
        if r < part.rows && c < part.cols {
            part.get(r, c).clone()
        } else {
            missing.clone()
        }
    };
    let (rows, cols) = if down {
        for part in &parts {
            for r in 0..part.rows {
                vals.extend((0..widest).map(|c| at(part, r, c)));
            }
        }
        (parts.iter().map(|part| part.rows).sum(), widest)
    } else {
        for r in 0..tallest {
            for part in &parts {
                vals.extend((0..part.cols).map(|c| at(part, r, c)));
            }
        }
        (tallest, parts.iter().map(|part| part.cols).sum())
    };
    Ok(Val::Stack(Arc::new(Stack { rows, cols, vals })))
}

/// TOCOL, or TOROW if not `down`.
pub(super) fn in_line(calc: &mut Calc, args: &[Val], down: bool) -> Res<Array> {
    let ignore = choice(args, 1, 0, (0, 3))?;
    let by_column = truth(args, 2)?;
    let array = calc.array(&args[0])?;
    let kept = |value: &Value| {
        !(ignore & 1 != 0 && value.is_empty()
            || ignore & 2 != 0 && matches!(value, Value::Error(_)))
    };
    // Read row by row, from the array turned round if by column.
    let array = if by_column {
        Arc::new(array.transposed())
    } else {
        array
    };
    let (held_rows, held_cols) = array.held();
    let rest = kept(array.rest());
    // What is not held one by one comes last if every row is, or if there
    // is one column; or it is left out.
    let in_order = !rest || held_cols == array.cols() || array.cols() == 1;
    let line = if in_order {
        let mut values = Vec::new();
        for r in 0..held_rows {
            for c in 0..held_cols {
                let value = array.get(r, c);
                if kept(value) {
                    values.push(value.clone());
                }
            }
        }
        let tail = if rest { array.rest_count() } else { 0 };
        let count = values.len() + tail;
        if count == 0 {
            return Err(CellError::Calc);
        }
        Array::with_rest((count, 1), (values.len(), 1), values, array.rest().clone())
    } else if array.len() as u64 > MAX_ARRAY {
        return Err(CellError::Num);
    } else {
        Array::column(
            array
                .values()
                .filter(|value| kept(value))
                .cloned()
                .collect(),
        )?
    };
    Ok(if down { line } else { line.transposed() })
}

pub(super) fn trim_range(calc: &mut Calc, args: &[Val]) -> Res<Val> {
    let rows_from = choice(args, 1, 3, (0, 3))?;
    let cols_from = choice(args, 2, 3, (0, 3))?;
    let array = calc.array(&args[0])?;
    // The first and the last row and column that hold something.
    let mut used: Option<[usize; 4]> = None;
    let (held_rows, held_cols) = array.held();
    for r in 0..held_rows {
        for c in 0..held_cols {
            if !array.get(r, c).is_empty() {
                let [top, bottom, left, right] = used.unwrap_or([r, r, c, c]);
                used = Some([top.min(r), bottom.max(r), left.min(c), right.max(c)]);
            }
        }
    }
    let last = (array.rows() - 1, array.cols() - 1);
    if array.rest_count() > 0 && !array.rest().is_empty() {
        used = Some([0, last.0, 0, last.1]);
    }
    let Some([top, bottom, left, right]) = used else {
        // Nothing is left, unless nothing was to go.
        if rows_from == 0 && cols_from == 0 {
            return Ok(args[0].clone());
        }
        return Err(CellError::Ref);
    };
    let cut = |from: i8, first: usize, end: usize, last: usize| {
        let start = if from & 1 != 0 { first } else { 0 };
        let end = if from & 2 != 0 { end } else { last };
        (start, end + 1 - start)
    };
    let (row, rows) = cut(rows_from, top, bottom, last.0);
    let (col, cols) = cut(cols_from, left, right, last.1);
    part(calc, &args[0], (row, col), (rows, cols))
}

/// WRAPROWS, or WRAPCOLS if not into `rows`.
pub(super) fn wrap(calc: &mut Calc, args: &[Val], rows: bool) -> Res<Array> {
    let vector = calc.array(&args[0])?;
    if vector.rows() != 1 && vector.cols() != 1 {
        return Err(CellError::Value);
    }
    let count = if given(args, 1) { int(args, 1)? } else { 0.0 };
    if count < 1.0 {
        return Err(CellError::Num);
    }
    let length = vector.len();
    let pad = padding(args, 2);
    let wrapped = if count >= length as f64 {
        // A single line is not filled up.
        Array::build(1, length, |_, i| vector.nth(i).clone())?
    } else {
        let count = count as usize;
        Array::build(length.div_ceil(count), count, |r, c| {
            let i = r * count + c;
            if i < length {
                vector.nth(i).clone()
            } else {
                pad.clone()
            }
        })?
    };
    Ok(if rows { wrapped } else { wrapped.transposed() })
}
