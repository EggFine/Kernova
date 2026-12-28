//! 数据库: totals of the records of a list that meet a range of criteria.

use super::criteria::Criterion;
use super::lookup::one_area;
use super::{Call, Category::*, Func, func};
use crate::formula::eval::Calc;
use crate::formula::node::Node;
use crate::formula::value::{Array, Res, Val, compare_text, number, to_bool, to_text};
use crate::{CellError, CellRef, Value};
use std::sync::Arc;

/// How many criteria formulas may stand on each other.
const MOST_CRITERIA: usize = 4;

/// The arguments every one of them takes.
const ARGS: &str = "database 数据列表，第一行是各列的标题|field 要计算哪一列：带引号的列标题，或从 1 开始的列号|criteria 条件区域：第一行是列标题，下面写条件；同一行的条件要同时满足，不同行满足一行即可";
/// The same where the field may be left out between commas.
const COUNT_ARGS: &str = "database 数据列表，第一行是各列的标题|field 要计数哪一列：带引号的列标题，或从 1 开始的列号；留空则数符合条件的记录|criteria 条件区域：第一行是列标题，下面写条件；同一行的条件要同时满足，不同行满足一行即可";

macro_rules! of_numbers {
    ($name:literal, $summary:literal, $f:expr) => {
        func(
            $name,
            Database,
            ARGS,
            $summary,
            Call::Mixed("rvr", |calc, args| {
                numbers(calc, args)
                    .and_then($f)
                    .map(number)
                    .map(Val::V)
                    .into()
            }),
        )
    };
}

pub(super) const FUNCS: &[Func] = &[
    of_numbers!(
        "DAVERAGE",
        "求列表中符合条件的记录在某一列的平均值。",
        |n: Vec<f64>| if n.is_empty() {
            Err(CellError::Div0)
        } else {
            Ok(n.iter().sum::<f64>() / n.len() as f64)
        }
    ),
    func(
        "DCOUNT",
        Database,
        COUNT_ARGS,
        "数列表中符合条件的记录在某一列有多少个数字。",
        Call::Mixed("rvr", |calc, args| {
            count(calc, args, |value| matches!(value, Value::Number(_))).into()
        }),
    ),
    func(
        "DCOUNTA",
        Database,
        COUNT_ARGS,
        "数列表中符合条件的记录在某一列有多少个非空单元格。",
        Call::Mixed("rvr", |calc, args| {
            count(calc, args, |value| !value.is_empty()).into()
        }),
    ),
    func(
        "DGET",
        Database,
        ARGS,
        "取出列表中唯一一条符合条件的记录在某一列的值；没有返回 #VALUE!，多于一条返回 #NUM!。",
        Call::Mixed("rvr", |calc, args| get(calc, args).into()),
    ),
    of_numbers!(
        "DMAX",
        "求列表中符合条件的记录在某一列的最大值。",
        |n: Vec<f64>| Ok(n.into_iter().reduce(f64::max).unwrap_or(0.0))
    ),
    of_numbers!(
        "DMIN",
        "求列表中符合条件的记录在某一列的最小值。",
        |n: Vec<f64>| Ok(n.into_iter().reduce(f64::min).unwrap_or(0.0))
    ),
    of_numbers!(
        "DPRODUCT",
        "求列表中符合条件的记录在某一列的乘积。",
        |n: Vec<f64>| Ok(n.into_iter().reduce(|x, y| x * y).unwrap_or(0.0))
    ),
    of_numbers!(
        "DSTDEV",
        "把符合条件的记录当作样本，估算某一列的标准偏差。",
        |n: Vec<f64>| variance(&n, 1).map(f64::sqrt)
    ),
    of_numbers!(
        "DSTDEVP",
        "把符合条件的记录当作全体，计算某一列的标准偏差。",
        |n: Vec<f64>| variance(&n, 0).map(f64::sqrt)
    ),
    of_numbers!(
        "DSUM",
        "求列表中符合条件的记录在某一列的和。",
        |n: Vec<f64>| Ok(n.iter().sum())
    ),
    of_numbers!(
        "DVAR",
        "把符合条件的记录当作样本，估算某一列的方差。",
        |n: Vec<f64>| variance(&n, 1)
    ),
    of_numbers!(
        "DVARP",
        "把符合条件的记录当作全体，计算某一列的方差。",
        |n: Vec<f64>| variance(&n, 0)
    ),
];

/// The variance of numbers, divided by how many there are less `less`.
fn variance(numbers: &[f64], less: usize) -> Res<f64> {
    if numbers.len() <= less {
        return Err(CellError::Div0);
    }
    let count = numbers.len() as f64;
    let mean = numbers.iter().sum::<f64>() / count;
    // What the mean is off by for its own rounding is taken out again.
    let off = numbers.iter().map(|x| x - mean).sum::<f64>();
    let squares = numbers.iter().map(|x| (x - mean).powi(2)).sum::<f64>();
    Ok((squares - off * off / count) / (count - less as f64))
}

/// One condition of a row of the criteria range.
enum Condition {
    /// On the values of a column of the list.
    On(usize, Criterion),
    /// A formula in a cell of a sheet, written for the first record and
    /// moved down with the records.
    Formula(Arc<Node>, usize, CellRef),
    /// The same for every record.
    Fixed(bool),
}

/// The records that meet the criteria.
struct Records {
    list: Arc<Array>,
    /// The column asked for; `None` where it was left out.
    field: Option<usize>,
    /// Rows of the list, the headings being row 0.
    rows: Vec<usize>,
    /// How many more there are below the cells in use, all empty.
    empty: usize,
}

fn heading(value: &Value) -> Option<String> {
    to_text(value).ok().filter(|text| !text.is_empty())
}

/// The column of a list with a heading.
fn column(list: &Array, name: &str) -> Option<usize> {
    (0..list.held().1).find(|&c| {
        heading(list.get(0, c)).is_some_and(|heading| compare_text(&heading, name).is_eq())
    })
}

fn field(list: &Array, val: &Val) -> Res<Option<usize>> {
    match val {
        Val::Missing | Val::V(Value::Empty) => Ok(None),
        Val::V(Value::Error(error)) => Err(*error),
        Val::V(Value::Number(n)) => {
            if (1.0..list.cols() as f64 + 1.0).contains(n) {
                Ok(Some(*n as usize - 1))
            } else {
                Err(CellError::Value)
            }
        }
        Val::V(Value::Text(name)) => column(list, name).map(Some).ok_or(CellError::Value),
        _ => Err(CellError::Value),
    }
}

/// The criteria range as rows of conditions, of which one row has to hold.
fn conditions(calc: &mut Calc, list: &Array, criteria: &Val) -> Res<Vec<Vec<Condition>>> {
    let grid = calc.array(criteria)?;
    if grid.rows() < 2 {
        return Err(CellError::Value);
    }
    let columns: Vec<Option<usize>> = (0..grid.held().1)
        .map(|c| heading(grid.get(0, c)).and_then(|name| column(list, &name)))
        .collect();
    let mut rows = Vec::new();
    // Rows below the cells in use are all empty, and one says as much as
    // the rest.
    for r in 1..grid.rows().min(grid.held().0.max(1) + 1) {
        let mut row = Vec::new();
        for (c, column) in columns.iter().enumerate() {
            let value = grid.get(r, c);
            if let Some(column) = column {
                row.extend(Criterion::of_list(value).map(|test| Condition::On(*column, test)));
                continue;
            }
            // Under a heading the list does not have, a formula says of
            // each record whether it is meant.
            match formula(calc, criteria, (r, c)) {
                Some((node, sheet, at)) => row.push(Condition::Formula(node, sheet, at)),
                None if value.is_empty() => {}
                None => row.push(Condition::Fixed(to_bool(value).unwrap_or(false))),
            }
        }
        rows.push(row);
    }
    Ok(rows)
}

/// The formula in a cell of the criteria range, if it has one.
fn formula(
    calc: &Calc,
    criteria: &Val,
    (row, col): (usize, usize),
) -> Option<(Arc<Node>, usize, CellRef)> {
    let Val::Area(sheet, range) = criteria else {
        return None;
    };
    let at = range.start.offset(row as i64, col as i64)?;
    let text = calc.sheets.get(*sheet)?.cell(at)?.formula_text()?;
    Some((Arc::new(calc.book.compile(text, at, *sheet)?), *sheet, at))
}

/// What a criteria formula says of the record `down` rows below the first.
fn holds(calc: &mut Calc, node: &Node, sheet: usize, at: CellRef, down: usize) -> bool {
    let Some(own) = at.offset(down as i64, 0) else {
        return false;
    };
    // Criteria may stand on others, but not on themselves.
    if calc.criteria.contains(&(sheet, at)) || calc.criteria.len() >= MOST_CRITERIA {
        return false;
    }
    calc.criteria.push((sheet, at));
    // What this one reads, the formula itself does not tell.
    calc.reads_elsewhere = true;
    let before = (calc.sheet, calc.own, std::mem::take(&mut calc.scope));
    (calc.sheet, calc.own) = (sheet, own);
    let result = calc.eval(node);
    let result = calc.single(result);
    (calc.sheet, calc.own, calc.scope) = before;
    calc.criteria.pop();
    to_bool(&result).unwrap_or(false)
}

fn records(calc: &mut Calc, args: &[Val]) -> Res<Records> {
    // The list and the criteria have to be on a sheet: Excel takes no
    // arrays here.
    for val in [&args[0], &args[2]] {
        one_area(val)?;
    }
    let list = calc.array(&args[0])?;
    let field = field(&list, &args[1])?;
    let alternatives = conditions(calc, &list, &args[2])?;
    let held = list.held().0.max(1);
    let mut rows = Vec::new();
    let mut empty = 0;
    // The first row past those in use stands for all that follow it.
    for r in 1..list.rows().min(held + 1) {
        let mut met = false;
        for row in &alternatives {
            met = true;
            for condition in row {
                met = match condition {
                    Condition::On(column, test) => test.matches(list.get(r, *column)),
                    Condition::Formula(node, sheet, at) => holds(calc, node, *sheet, *at, r - 1),
                    Condition::Fixed(fixed) => *fixed,
                };
                if !met {
                    break;
                }
            }
            if met {
                break;
            }
        }
        if calc.stopped() {
            break;
        }
        if met && r < held {
            rows.push(r);
        } else if met {
            empty = list.rows() - held;
        }
    }
    Ok(Records {
        list,
        field,
        rows,
        empty,
    })
}

/// The numbers the records have in the field asked for.
fn numbers(calc: &mut Calc, args: &[Val]) -> Res<Vec<f64>> {
    let records = records(calc, args)?;
    let field = records.field.ok_or(CellError::Value)?;
    let mut numbers = Vec::new();
    for r in records.rows {
        match records.list.get(r, field) {
            Value::Number(n) => numbers.push(*n),
            Value::Error(error) => return Err(*error),
            _ => {}
        }
    }
    Ok(numbers)
}

fn count(calc: &mut Calc, args: &[Val], f: fn(&Value) -> bool) -> Res<Value> {
    let records = records(calc, args)?;
    let count = match records.field {
        None => records.rows.len() + records.empty,
        Some(field) => records
            .rows
            .iter()
            .filter(|&&r| f(records.list.get(r, field)))
            .count(),
    };
    Ok(Value::Number(count as f64))
}

fn get(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let records = records(calc, args)?;
    let field = records.field.ok_or(CellError::Value)?;
    match records.rows[..] {
        [] if records.empty == 0 => Err(CellError::Value),
        [one] if records.empty == 0 => Ok(records.list.get(one, field).clone()),
        _ => Err(CellError::Num),
    }
}
