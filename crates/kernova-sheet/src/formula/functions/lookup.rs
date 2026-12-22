//! 查找与引用.

use super::logical::{chosen, pick_each};
use super::search::{Line, find_exact, find_sorted};
use super::{Call, Category::*, Func, func};
use crate::formula::eval::Calc;
use crate::formula::node::Node;
use crate::formula::value::{Array, Res, Val, to_bool, to_number};
use crate::{CellError, CellRange, CellRef, Value};
use std::sync::Arc;

pub(super) const FUNCS: &[Func] = &[
    func(
        "CHOOSE",
        Lookup,
        "index_num 选第几个，从 1 开始|value1 第一个值|[value2] 更多可选的值|...",
        "按序号从一串值中选出一个。",
        Call::Lazy(choose),
    ),
    func(
        "HLOOKUP",
        Lookup,
        "lookup_value 要在首行找的值|table_array 要查找的区域|row_index_num 返回区域的第几行|[range_lookup] TRUE 或省略为近似匹配（首行要升序），FALSE 为精确匹配",
        "在区域的首行查找值，返回同一列中指定行的值。",
        Call::Mixed("vrvv", |calc, a| look_up(calc, a, false).into()),
    ),
    func(
        "INDEX",
        Lookup,
        "array 区域或数组|row_num 第几行，0 表示整列|[column_num] 第几列，0 表示整行|[area_num] 引用有几块时用第几块",
        "返回区域中指定行和列交叉处的值。",
        Call::Mixed("rvvv", |calc, a| index(calc, a).into()),
    ),
    func(
        "MATCH",
        Lookup,
        "lookup_value 要找的值|lookup_array 在哪一行或哪一列里找|[match_type] 1 或省略：不大于它的最大值，要升序；0：完全相等；-1：不小于它的最小值，要降序",
        "返回值在区域中的相对位置。",
        Call::Mixed("vrv", |calc, a| match_(calc, a).into()),
    ),
    func(
        "VLOOKUP",
        Lookup,
        "lookup_value 要在首列找的值|table_array 要查找的区域|col_index_num 返回区域的第几列|[range_lookup] TRUE 或省略为近似匹配（首列要升序），FALSE 为精确匹配",
        "在区域的首列查找值，返回同一行中指定列的值。",
        Call::Mixed("vrvv", |calc, a| look_up(calc, a, true).into()),
    ),
];

/// A single argument's value; empty where it was left out.
fn value(args: &[Val], i: usize) -> Value {
    match args.get(i) {
        Some(Val::V(value)) => value.clone(),
        _ => Value::Empty,
    }
}

fn int(args: &[Val], i: usize) -> Res<f64> {
    to_number(&value(args, i)).map(f64::trunc)
}

fn choose(calc: &mut Calc, args: &[Node]) -> Val {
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

/// The part of `val` from `(row, col)`, `rows` by `cols`: still a reference
/// if `val` is one.
pub(super) fn part(
    val: &Val,
    array: &Array,
    (row, col): (usize, usize),
    (rows, cols): (usize, usize),
) -> Res<Val> {
    if rows == 0 || cols == 0 || row + rows > array.rows() || col + cols > array.cols() {
        return Err(CellError::Ref);
    }
    if let Val::Area(sheet, range) = val {
        let start = CellRef::new(range.start.row + row as u32, range.start.col + col as u32);
        let end = CellRef::new(start.row + rows as u32 - 1, start.col + cols as u32 - 1);
        return Ok(Val::Area(*sheet, CellRange { start, end }));
    }
    if rows == 1 && cols == 1 {
        return Ok(Val::V(array.get(row, col).clone()));
    }
    Array::build(rows, cols, |r, c| array.get(row + r, col + c).clone()).map(Val::from)
}

fn look_up(calc: &mut Calc, args: &[Val], vertical: bool) -> Res<Val> {
    let needle = value(args, 0);
    if let Value::Error(error) = needle {
        return Err(error);
    }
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
        find_sorted(&needle, keys, false)
    } else {
        find_exact(&needle, keys)
    }
    .ok_or(CellError::Na)?;
    let offset = index as usize - 1;
    let at = if vertical {
        (found, offset)
    } else {
        (offset, found)
    };
    part(&args[1], &table, at, (1, 1))
}

fn match_(calc: &mut Calc, args: &[Val]) -> Res<Val> {
    let needle = value(args, 0);
    if let Value::Error(error) = needle {
        return Err(error);
    }
    let kind = match args.get(2) {
        None => 1.0,
        Some(_) => to_number(&value(args, 2))?,
    };
    let array = calc.array(&args[1])?;
    let line = Line::of(&array).ok_or(CellError::Na)?;
    let found = if kind == 0.0 {
        find_exact(&needle, line)
    } else {
        find_sorted(&needle, line, kind < 0.0)
    };
    found
        .map(|at| Val::V(Value::Number((at + 1) as f64)))
        .ok_or(CellError::Na)
}

fn index(calc: &mut Calc, args: &[Val]) -> Res<Val> {
    let area = match args.get(3) {
        None | Some(Val::Missing) => 1.0,
        Some(_) => int(args, 3)?,
    };
    let source = match &args[0] {
        Val::Areas(areas) => {
            if area < 1.0 {
                return Err(CellError::Value);
            }
            let (sheet, range) = *areas.get(area as usize - 1).ok_or(CellError::Ref)?;
            Val::Area(sheet, range)
        }
        other if area == 1.0 => other.clone(),
        _ => return Err(CellError::Ref),
    };
    let array: Arc<Array> = match &source {
        // The size is all that is needed of a reference.
        Val::Area(_, range) => Arc::new(Array::with_rest(
            (range.rows() as usize, range.cols() as usize),
            (0, 0),
            Vec::new(),
            Value::Empty,
        )),
        other => calc.array(other)?,
    };
    let row = int(args, 1)?;
    let col = args.get(2).map(|_| int(args, 2)).transpose()?;
    if row < 0.0 || col.is_some_and(|col| col < 0.0) {
        return Err(CellError::Value);
    }
    // A single row takes its one index along it.
    let (row, col) = match col {
        None if array.rows() == 1 && array.cols() > 1 => (1.0, row),
        None => (row, if array.cols() == 1 { 1.0 } else { 0.0 }),
        Some(col) => (row, col),
    };
    let (row, col) = (row as usize, col as usize);
    let from = (row.saturating_sub(1), col.saturating_sub(1));
    let size = (
        if row == 0 { array.rows() } else { 1 },
        if col == 0 { array.cols() } else { 1 },
    );
    part(&source, &array, from, size)
}
