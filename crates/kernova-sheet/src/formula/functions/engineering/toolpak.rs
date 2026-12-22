//! Reading arguments as the old Analysis ToolPak's functions do, which
//! Excel took over with their ways: a logical value is `#VALUE!` where any
//! other function counts TRUE as 1, and an argument that is needed but left
//! out between commas is `#N/A` where any other function takes it as 0.

use crate::formula::eval::{Calc, Item};
use crate::formula::functions::Args;
use crate::formula::value::{Res, Val, to_number};
use crate::{CellError, Value};

fn checked(a: &Args, i: usize) -> Res<()> {
    if i < a.len() && !a.given(i) {
        return Err(CellError::Na);
    }
    match a.value(i) {
        Value::Bool(_) => Err(CellError::Value),
        Value::Error(error) => Err(*error),
        _ => Ok(()),
    }
}

/// A number that has to be there.
pub(in crate::formula::functions) fn num(a: &Args, i: usize) -> Res<f64> {
    checked(a, i)?;
    a.num(i)
}

/// A number, or `default` if it is left out, either way.
pub(in crate::formula::functions) fn num_or(a: &Args, i: usize, default: f64) -> Res<f64> {
    if a.given(i) { num(a, i) } else { Ok(default) }
}

/// Text that has to be there; a number is taken as it is written.
pub(in crate::formula::functions) fn text(a: &Args, i: usize) -> Res<String> {
    checked(a, i)?;
    a.text(i)
}

/// The numbers of arguments that may be ranges: empty cells are passed
/// over, but text among cells must be a number too.
pub(in crate::formula::functions) fn numbers(calc: &mut Calc, args: &[Val]) -> Res<Vec<f64>> {
    if args.iter().any(Val::is_missing) {
        return Err(CellError::Na);
    }
    let mut numbers = Vec::new();
    calc.go_through(args, &mut |item| {
        let (Item::Held(value) | Item::Given(value)) = item;
        match value {
            Value::Empty if matches!(item, Item::Held(_)) => {}
            Value::Bool(_) => return Err(CellError::Value),
            value => numbers.push(to_number(value)?),
        }
        Ok(())
    })?;
    Ok(numbers)
}
