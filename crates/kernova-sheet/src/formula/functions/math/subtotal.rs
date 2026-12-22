//! SUBTOTAL and AGGREGATE: statistics of a list that leave out some of its
//! cells: other subtotals, rows not shown, and errors.

use super::order;
use crate::formula::eval::Calc;
use crate::formula::value::{Array, Res, Val, number, to_number};
use crate::{CellContent, CellError, CellRange, Sheet, Value};

/// Which cells are left out.
#[derive(Clone, Copy, Debug, Default)]
struct Without {
    /// Those whose formula has a SUBTOTAL or an AGGREGATE in it.
    subtotals: bool,
    /// Those in rows a filter hides.
    filtered: bool,
    /// Those in rows hidden in any way.
    hidden: bool,
    errors: bool,
}

impl Without {
    fn row(self, sheet: &Sheet, row: u32) -> bool {
        self.filtered && sheet.filtered_out(row) || self.hidden && sheet.row_height(row) == 0.0
    }
}

/// What a list holds of use to the statistics.
#[derive(Debug, Default)]
struct List {
    numbers: Vec<f64>,
    /// The values that are not empty.
    filled: usize,
    /// The first error.
    error: Option<CellError>,
}

impl List {
    fn add(&mut self, value: &Value, without: Without) {
        match value {
            Value::Empty => return,
            Value::Number(n) => self.numbers.push(*n),
            Value::Error(_) if without.errors => return,
            Value::Error(error) => self.error = self.error.or(Some(*error)),
            _ => {}
        }
        self.filled += 1;
    }

    fn numbers(&self) -> Res<&[f64]> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(&self.numbers),
        }
    }
}

/// Whether a formula has a SUBTOTAL or an AGGREGATE anywhere in it, as
/// Excel tells a subtotal: `=IF(A1,SUBTOTAL(9,B1:B5))` is one too.
fn is_subtotal(formula: &str) -> bool {
    let mut quote = None;
    // Where the last word is, and whether it still goes on.
    let (mut start, mut end, mut going) = (0, 0, false);
    for (i, c) in formula.char_indices() {
        if quote.is_some() {
            if quote == Some(c) {
                quote = None;
            }
        } else if c.is_alphanumeric() || matches!(c, '_' | '\\') {
            if !going {
                start = i;
            }
            end = i + c.len_utf8();
            going = true;
        } else {
            let word = &formula[start..end];
            if c == '('
                && formula[end..i].trim().is_empty()
                && (word.eq_ignore_ascii_case("SUBTOTAL") || word.eq_ignore_ascii_case("AGGREGATE"))
            {
                return true;
            }
            going = false;
            if matches!(c, '"' | '\'') {
                quote = Some(c);
            }
        }
    }
    false
}

/// Adds the cells of a range to a list.
fn add_range(calc: &mut Calc, list: &mut List, at: (usize, CellRange), without: Without) {
    let (sheet, range) = at;
    let sheets = calc.sheets;
    let Some(data) = sheets.get(sheet) else {
        return;
    };
    // Cells come row by row, so each row is looked up once.
    let mut last = None;
    calc.read(sheet, range, &mut |at, value| {
        let left_out = match last {
            Some((row, left_out)) if row == at.row => left_out,
            _ => without.row(data, at.row),
        };
        last = Some((at.row, left_out));
        if left_out {
            return;
        }
        let subtotal = without.subtotals
            && matches!(
                data.cell(at).map(|cell| &cell.content),
                Some(CellContent::Formula { text, .. }) if is_subtotal(text)
            );
        if !subtotal {
            list.add(value, without);
        }
    });
}

/// The cells of arguments that have to be references. One over several
/// sheets, or an array worked out, is `#VALUE!`.
fn from_references(calc: &mut Calc, args: &[Val], without: Without) -> Res<List> {
    let mut list = List::default();
    for arg in args {
        match arg {
            Val::V(Value::Error(error)) => return Err(*error),
            Val::Area(sheet, range) => add_range(calc, &mut list, (*sheet, *range), without),
            Val::Areas(areas) if areas.iter().all(|(sheet, _)| *sheet == areas[0].0) => {
                for area in areas.iter() {
                    add_range(calc, &mut list, *area, without);
                }
            }
            _ => return Err(CellError::Value),
        }
    }
    Ok(list)
}

/// The eleven statistics both functions have.
fn statistic(function: u32, list: &List) -> Res<f64> {
    match function {
        2 => return Ok(list.numbers.len() as f64),
        3 => return Ok(list.filled as f64),
        _ => {}
    }
    let numbers = list.numbers()?;
    Ok(match function {
        1 => order::mean(numbers)?,
        4 => order::most(numbers, f64::max),
        5 => order::most(numbers, f64::min),
        6 => order::product(numbers),
        7 => libm::sqrt(order::variance(numbers, 1)?),
        8 => libm::sqrt(order::variance(numbers, 0)?),
        9 => order::sum(numbers),
        10 => order::variance(numbers, 1)?,
        11 => order::variance(numbers, 0)?,
        12 => order::median(numbers)?,
        13 => order::mode(numbers)?,
        _ => return Err(CellError::Value),
    })
}

/// A choice of the first arguments, a whole number.
fn choice(calc: &mut Calc, val: &Val) -> Res<f64> {
    let value = calc.single(val.clone());
    to_number(&value).map(f64::trunc)
}

pub(super) fn subtotal(calc: &mut Calc, args: &[Val]) -> Val {
    let result = choice(calc, &args[0]).and_then(|function| {
        let hidden = function > 100.0;
        let function = if hidden { function - 100.0 } else { function };
        if !(1.0..=11.0).contains(&function) {
            return Err(CellError::Value);
        }
        let without = Without {
            subtotals: true,
            filtered: true,
            hidden,
            errors: false,
        };
        let list = from_references(calc, &args[1..], without)?;
        statistic(function as u32, &list).map(number)
    });
    Val::from(result)
}

/// The statistics of AGGREGATE from 14 on, which take a `k` and an array
/// that may be worked out.
fn ranked(function: u32, sorted: &[f64], k: &Value) -> Res<Value> {
    let k = to_number(k)?;
    let quarter = || {
        let k = k.trunc();
        if (0.0..=4.0).contains(&k) {
            Ok(k / 4.0)
        } else {
            Err(CellError::Num)
        }
    };
    let result = match function {
        14 => {
            let from_end = sorted.len() as f64 + 1.0 - k.ceil();
            if k.ceil() < 1.0 {
                return Err(CellError::Num);
            }
            order::kth(sorted, from_end)
        }
        15 => order::kth(sorted, k),
        16 => order::percentile_inc(sorted, k),
        17 => order::percentile_inc(sorted, quarter()?),
        18 => order::percentile_exc(sorted, k),
        _ => order::percentile_exc(sorted, quarter()?),
    };
    result.map(number)
}

/// The list one of those works on: cells, of which some may be left out,
/// or an array, of which only errors may.
fn from_any(calc: &mut Calc, val: &Val, without: Without) -> Res<List> {
    if let Val::Array(array) = val {
        let mut list = List::default();
        for value in array.held_values() {
            list.add(value, without);
        }
        if !array.rest().is_empty() {
            for _ in 0..array.rest_count() {
                list.add(array.rest(), without);
            }
        }
        return Ok(list);
    }
    if let Val::V(value @ (Value::Number(_) | Value::Error(_))) = val {
        return from_any(calc, &Val::from(Array::single(value.clone())), without);
    }
    from_references(calc, std::slice::from_ref(val), without)
}

pub(super) fn aggregate(calc: &mut Calc, args: &[Val]) -> Val {
    Val::from(aggregated(calc, args))
}

fn aggregated(calc: &mut Calc, args: &[Val]) -> Res<Val> {
    let function = choice(calc, &args[0])?;
    let option = choice(calc, &args[1])?;
    if !(1.0..=19.0).contains(&function) || !(0.0..=7.0).contains(&option) {
        return Err(CellError::Value);
    }
    let (function, option) = (function as u32, option as u32);
    let without = Without {
        subtotals: option < 4,
        filtered: false,
        hidden: option & 1 != 0,
        errors: option & 2 != 0,
    };
    if function < 14 {
        let list = from_references(calc, &args[2..], without)?;
        return statistic(function, &list).map(|n| Val::V(number(n)));
    }
    let [_, _, array, k] = args else {
        return Err(CellError::Value);
    };
    let list = from_any(calc, array, without)?;
    let sorted = order::sorted(list.numbers()?);
    let of = |k: &Value| ranked(function, &sorted, k).unwrap_or_else(Value::Error);
    // An array of places gives as many results: {1;2;3} the three greatest.
    let k = match k {
        Val::Missing => return Err(CellError::Value),
        k => calc.settled(k.clone()),
    };
    Ok(match k {
        Val::Array(k) => Val::from(k.map(of)),
        k => Val::V(of(&calc.single(k))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CellRef, ColumnFilter, Origin, SheetId, Workbook};

    #[test]
    fn a_subtotal_is_told_by_its_formula() {
        for formula in [
            "SUBTOTAL(9,A1:A3)",
            "1+subtotal(9,A1:A3)*2",
            "IF(A1,\"x\",Aggregate (9,4,A1:A3))",
            "_xlfn.AGGREGATE(9,4,A1:A3)",
            "'a (b'!A1+SUBTOTAL(9,A1)",
        ] {
            assert!(is_subtotal(formula), "{formula}");
        }
        for formula in [
            "SUM(A1:A3)",
            "\"SUBTOTAL(9,A1)\"&A1",
            "MYSUBTOTAL(1)",
            "SUBTOTALS(1)",
            "'SUBTOTAL('!A1",
            "SUBTOTAL+(1)",
        ] {
            assert!(!is_subtotal(formula), "{formula}");
        }
    }
    /// 1 to 5 in A2:A6, of which a filter leaves out the 2, and the row of
    /// the 4 is hidden by hand.
    fn some_rows_hidden() -> (Workbook, SheetId) {
        let mut workbook = Workbook::new();
        let sheet = workbook.sheets()[0].id();
        workbook
            .edit(Origin::User, |tx| {
                for (row, text) in ["数", "1", "2", "3", "4", "5"].iter().enumerate() {
                    tx.set_input(sheet, CellRef::new(row as u32, 0), text)?;
                }
                tx.set_auto_filter(sheet, Some("A1:A6".parse().unwrap()))?;
                let texts = ["1", "3", "4", "5"].map(str::to_owned).into();
                let shown = ColumnFilter::Values {
                    texts,
                    blanks: false,
                };
                tx.filter_column(sheet, 0, Some(shown))?;
                tx.set_row_height(sheet, 4, Some(0.0))
            })
            .unwrap();
        (workbook, sheet)
    }

    #[test]
    fn rows_not_shown_are_left_out() {
        let (workbook, sheet) = some_rows_hidden();
        let gives = |formula: &str| {
            let at = CellRef::new(99, 25);
            let answer = workbook.evaluate(sheet, at, formula).unwrap();
            answer[0][0].clone()
        };
        for (formula, wanted) in [
            // Filtered rows never count, hidden ones not from 101 on.
            ("SUBTOTAL(9,A2:A6)", 13.0),
            ("SUBTOTAL(109,A2:A6)", 9.0),
            ("SUBTOTAL(2,A2:A6)", 4.0),
            ("SUBTOTAL(103,A2:A6)", 3.0),
            ("SUBTOTAL(1,A:A)", 3.25),
            ("SUBTOTAL(105,A3:A3)", 0.0),
            // To AGGREGATE both are hidden rows.
            ("AGGREGATE(9,4,A2:A6)", 15.0),
            ("AGGREGATE(9,6,A2:A6)", 15.0),
            ("AGGREGATE(9,5,A2:A6)", 9.0),
            ("AGGREGATE(9,3,A2:A6)", 9.0),
            ("AGGREGATE(12,7,A2:A6)", 3.0),
            ("AGGREGATE(14,5,A2:A6,2)", 3.0),
            ("AGGREGATE(14,1,A2:A6,3)", 1.0),
            // An array worked out has no rows to hide.
            ("AGGREGATE(14,5,A2:A6*1,2)", 4.0),
            ("SUM(A2:A6)", 15.0),
        ] {
            assert_eq!(gives(formula), Value::Number(wanted), "{formula}");
        }
    }
}
