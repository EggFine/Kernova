//! TEXTBEFORE, TEXTAFTER and TEXTSPLIT.

use super::places::{find_from, fold};
use super::{MAX_TEXT, length};
use crate::formula::eval::Calc;
use crate::formula::value::{Array, Res, Val, to_number, to_text};
use crate::{CellError, Value};

/// An argument that is one value and may be left out, at the end or
/// between commas.
fn given(args: &[Val], i: usize) -> Option<&Value> {
    match args.get(i) {
        Some(Val::V(value)) => Some(value),
        _ => None,
    }
}

/// A choice between 0 and 1, 0 if left out.
fn choice(args: &[Val], i: usize) -> Res<bool> {
    match given(args, i).map(to_number).transpose()?.map(f64::trunc) {
        None | Some(0.0) => Ok(false),
        Some(1.0) => Ok(true),
        Some(_) => Err(CellError::Value),
    }
}

/// The texts that part another, any of which will do.
struct Delimiters(Vec<Vec<char>>);

impl Delimiters {
    /// Those of an argument, one or an array of them.
    fn new(calc: &mut Calc, val: &Val, any_case: bool) -> Res<Delimiters> {
        let array = calc.array(val)?;
        let mut all = Vec::new();
        for value in array.values().take(MAX_TEXT) {
            all.push(folded(&to_text(value)?, any_case));
        }
        Ok(Delimiters(all))
    }

    /// Where the next stands from a place on, and where it ends.
    fn next(&self, text: &[char], from: usize) -> Option<(usize, usize)> {
        let mut best: Option<(usize, usize)> = None;
        for delimiter in self.0.iter().filter(|delimiter| !delimiter.is_empty()) {
            // Only what begins before the best so far is of interest.
            let end = best.map_or(text.len(), |(at, _)| {
                (at + delimiter.len() - 1).min(text.len())
            });
            if let Some(at) = find_from(&text[..end], delimiter, from) {
                best = Some((at, at + delimiter.len()));
            }
        }
        best
    }
}

/// A text's characters, in lower case if their case does not matter.
fn folded(text: &str, any_case: bool) -> Vec<char> {
    if any_case {
        text.chars().map(fold).collect()
    } else {
        text.chars().collect()
    }
}

/// TEXTBEFORE, or TEXTAFTER.
pub(super) fn part(calc: &mut Calc, args: &[Val], before: bool) -> Val {
    match part_of(calc, args, before) {
        Ok(Some(text)) => Val::V(Value::Text(text)),
        Ok(None) => match args.get(5) {
            Some(Val::V(value)) => Val::V(value.clone()),
            _ => Val::err(CellError::Na),
        },
        Err(error) => Val::err(error),
    }
}

/// The part asked for, or `None` if the delimiter is not there often
/// enough.
fn part_of(calc: &mut Calc, args: &[Val], before: bool) -> Res<Option<String>> {
    let text = to_text(given(args, 0).unwrap_or(&Value::Empty))?;
    let any_case = choice(args, 3)?;
    let delimiters = Delimiters::new(calc, args.get(1).unwrap_or(&Val::Missing), any_case)?;
    let instance = match given(args, 2) {
        Some(value) => to_number(value)?.trunc(),
        None => 1.0,
    };
    let match_end = choice(args, 4)?;
    if instance == 0.0 || (!text.is_empty() && instance.abs() > length(&text) as f64) {
        return Err(CellError::Value);
    }
    let from_end = instance < 0.0;
    let chars: Vec<char> = text.chars().collect();
    let part = |start: usize, end: usize| -> Option<String> {
        Some(if before {
            chars[..start].iter().collect()
        } else {
            chars[end..].iter().collect()
        })
    };
    // Nothing is found at once: at the start, or at the end if the search
    // begins there.
    if delimiters.0.iter().any(Vec::is_empty) {
        let at = if from_end { chars.len() } else { 0 };
        return Ok(part(at, at));
    }
    let within = folded(&text, any_case);
    let mut found = Vec::new();
    let mut at = 0;
    while let Some((start, end)) = delimiters.next(&within, at) {
        found.push((start, end));
        at = end;
    }
    if match_end {
        // The end of the text, or its start, is as good as a delimiter.
        if from_end {
            found.insert(0, (0, 0));
        } else {
            found.push((chars.len(), chars.len()));
        }
    }
    let at = instance.abs() as usize;
    let place = if from_end {
        found.len().checked_sub(at)
    } else {
        Some(at - 1)
    };
    Ok(place
        .and_then(|i| found.get(i))
        .and_then(|(start, end)| part(*start, *end)))
}

/// The pieces of a text, as places in it.
fn pieces(
    text: &[char],
    (from, to): (usize, usize),
    delimiters: Option<&Delimiters>,
    ignore_empty: bool,
) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = from;
    while let Some((start, end)) = delimiters.and_then(|d| d.next(&text[..to], at)) {
        out.push((at, start));
        at = end;
    }
    out.push((at, to));
    if ignore_empty {
        out.retain(|(start, end)| start < end);
    }
    out
}

pub(super) fn split(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    let text = to_text(given(args, 0).unwrap_or(&Value::Empty))?;
    let ignore_empty = match given(args, 3) {
        Some(value) => crate::formula::value::to_bool(value)?,
        None => false,
    };
    let any_case = choice(args, 4)?;
    let mut delimiters = |i: usize| match args.get(i) {
        None | Some(Val::Missing) => Ok(None),
        Some(val) => {
            let delimiters = Delimiters::new(calc, val, any_case)?;
            if delimiters.0.iter().any(Vec::is_empty) {
                return Err(CellError::Value);
            }
            Ok(Some(delimiters))
        }
    };
    let (by_col, by_row) = (delimiters(1)?, delimiters(2)?);
    if text.is_empty() || (by_col.is_none() && by_row.is_none()) {
        return Err(CellError::Value);
    }
    let padding = given(args, 5).cloned().unwrap_or(CellError::Na.into());
    let within = folded(&text, any_case);
    let chars: Vec<char> = text.chars().collect();
    let rows: Vec<Vec<(usize, usize)>> =
        pieces(&within, (0, within.len()), by_row.as_ref(), ignore_empty)
            .into_iter()
            .map(|row| pieces(&within, row, by_col.as_ref(), ignore_empty))
            .collect();
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    Array::build(rows.len(), cols, |r, c| match rows[r].get(c) {
        Some((start, end)) => Value::Text(chars[*start..*end].iter().collect()),
        None => padding.clone(),
    })
}
