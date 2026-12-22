//! FILTER, SORT, SORTBY and UNIQUE.

use super::{Lines, by_lines, given, rows_apart, truth};
use crate::formula::eval::Calc;
use crate::formula::functions::search::Key;
use crate::formula::value::{Array, Res, Val, sort_order, to_number};
use crate::{CellError, Value};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

/// Values in the order of a sort, up or down; empty cells come last either
/// way.
pub(super) fn in_order(a: &Value, b: &Value, down: bool) -> Ordering {
    let order = sort_order(a, b);
    if down && !a.is_empty() && !b.is_empty() {
        order.reverse()
    } else {
        order
    }
}

/// Whether FILTER keeps a line, by a value of its second argument.
pub(super) fn is_wanted(value: &Value) -> Res<bool> {
    match value {
        Value::Bool(b) => Ok(*b),
        Value::Number(n) => Ok(*n != 0.0),
        Value::Empty => Ok(false),
        Value::Text(_) => Err(CellError::Value),
        Value::Error(error) => Err(*error),
    }
}

pub(super) fn filter(calc: &mut Calc, args: &[Val]) -> Res<Val> {
    let array = calc.array(&args[0])?;
    let include = calc.array(&args[1])?;
    let rows = include.cols() == 1 && include.rows() == array.rows();
    if !rows && !(include.rows() == 1 && include.cols() == array.cols()) {
        return Err(CellError::Value);
    }
    let include = if rows {
        include
    } else {
        Arc::new(include.transposed())
    };
    let kept = by_lines(&array, rows, |lines| {
        let held = lines.held().0.max(include.held().0);
        let mut at = Vec::new();
        for i in 0..held {
            if is_wanted(include.get(i, 0))? {
                at.push(i);
            }
        }
        let rest = lines.rows() - held;
        let tail = rest > 0 && is_wanted(include.get(held, 0))?;
        Ok(Lines {
            at,
            tail: if tail { rest } else { 0 },
        })
    });
    match kept {
        Err(CellError::Calc) if given(args, 2) => Ok(args[2].clone()),
        other => other.map(Val::from),
    }
}

/// The numbers of an argument that may be one or an array of them; `one`
/// where it was left out.
fn numbers(calc: &mut Calc, val: Option<&Val>, one: f64) -> Res<Vec<f64>> {
    match val {
        None | Some(Val::Missing) => Ok(vec![one]),
        Some(val) => {
            let array = calc.array(val)?;
            if array.len() > 16_384 {
                return Err(CellError::Value);
            }
            array
                .values()
                .map(|value| to_number(value).map(f64::trunc))
                .collect()
        }
    }
}

/// Whether an order is downwards: -1, and not 1.
fn is_down(order: f64) -> Res<bool> {
    if order == 1.0 {
        Ok(false)
    } else if order == -1.0 {
        Ok(true)
    } else {
        Err(CellError::Value)
    }
}

/// The rows of an array in the order `compare` puts them in, rows alike
/// staying as they were. Those it does not hold one by one stay together.
fn sorted(array: &Array, compare: impl Fn(usize, usize) -> Ordering) -> Lines {
    let (held, one_past) = rows_apart(array);
    let mut at: Vec<usize> = (0..held).chain(one_past).collect();
    at.sort_by(|&a, &b| compare(a, b));
    let Some(past) = one_past else {
        return Lines::all(at);
    };
    let count = array.rows() - held;
    if at.last() == Some(&past) {
        at.pop();
        return Lines { at, tail: count };
    }
    let place = at.iter().position(|&i| i == past).unwrap_or(0);
    at.splice(place..=place, past..past + count);
    Lines::all(at)
}

pub(super) fn sort(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    let array = calc.array(&args[0])?;
    let indexes = numbers(calc, args.get(1), 1.0)?;
    let orders = numbers(calc, args.get(2), 1.0)?;
    let rows = !truth(args, 3)?;
    let width = if rows { array.cols() } else { array.rows() };
    if orders.len() != 1 && orders.len() != indexes.len() {
        return Err(CellError::Value);
    }
    let keys = indexes
        .iter()
        .enumerate()
        .map(|(i, index)| {
            if *index < 1.0 || *index > width as f64 {
                return Err(CellError::Value);
            }
            let order = orders.get(i).unwrap_or(&orders[0]);
            Ok((*index as usize - 1, is_down(*order)?))
        })
        .collect::<Res<Vec<_>>>()?;
    by_lines(&array, rows, |lines| {
        Ok(sorted(lines, |a, b| {
            keys.iter()
                .map(|(key, down)| in_order(lines.get(a, *key), lines.get(b, *key), *down))
                .find(|order| order.is_ne())
                .unwrap_or(Ordering::Equal)
        }))
    })
}

pub(super) fn sort_by(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    let array = calc.array(&args[0])?;
    let mut keys = Vec::new();
    // Whether the rows are to be sorted, as the first key has it.
    let mut rows = None;
    for pair in args[1..].chunks(2) {
        let key = calc.array(&pair[0])?;
        let down = match pair.get(1) {
            None | Some(Val::Missing) => false,
            Some(order) => match calc.single(order.clone()) {
                Value::Error(error) => return Err(error),
                order => is_down(to_number(&order)?.trunc())?,
            },
        };
        let of_rows = key.cols() == 1 && key.rows() == array.rows();
        let of_cols = key.rows() == 1 && key.cols() == array.cols();
        let rows = *rows.get_or_insert(of_rows);
        if !(if rows { of_rows } else { of_cols }) {
            return Err(CellError::Value);
        }
        keys.push(if rows {
            (key, down)
        } else {
            (Arc::new(key.transposed()), down)
        });
    }
    // The rows any of them holds are looked at one by one.
    let held = keys.iter().map(|(key, _)| key.held().0).max().unwrap_or(0);
    by_lines(&array, rows.unwrap_or(true), |lines| {
        let compare = |a: usize, b: usize| {
            keys.iter()
                .map(|(key, down)| in_order(key.get(a, 0), key.get(b, 0), *down))
                .find(|order| order.is_ne())
                .unwrap_or(Ordering::Equal)
        };
        if held <= lines.held().0 {
            return Ok(sorted(lines, compare));
        }
        // More keys than rows held: what is past them is moved about too.
        let mut at: Vec<usize> = (0..lines.rows()).collect();
        at.sort_by(|&a, &b| compare(a, b));
        Ok(Lines::all(at))
    })
}

pub(super) fn unique(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    let array = calc.array(&args[0])?;
    let rows = !truth(args, 1)?;
    let once = truth(args, 2)?;
    by_lines(&array, rows, |lines| {
        let (held, one_past) = rows_apart(lines);
        // The columns past those held are the same in every row.
        let key = |r: usize| -> Vec<Key> {
            (0..lines.held().1)
                .map(|c| Key::new(lines.get(r, c)))
                .collect()
        };
        let mut seen: HashMap<Vec<Key>, usize> = HashMap::new();
        let mut found: Vec<(usize, usize)> = Vec::new();
        for r in (0..held).chain(one_past) {
            let count = if r < held { 1 } else { lines.rows() - held };
            let at = *seen.entry(key(r)).or_insert_with(|| {
                found.push((r, 0));
                found.len() - 1
            });
            found[at].1 += count;
        }
        Ok(Lines::all(
            found
                .into_iter()
                .filter(|(_, count)| !once || *count == 1)
                .map(|(r, _)| r)
                .collect(),
        ))
    })
}
