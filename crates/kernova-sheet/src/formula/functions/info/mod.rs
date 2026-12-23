//! 信息.

mod cell;

use super::args::Args;
use super::lookup::{each_cell, one_area};
use super::{Call, Category::*, Func, GOES_OUT, NEW, NO_RANGES, PLACES, VOLATILE, func};
use crate::formula::eval::Calc;
use crate::formula::node::Node;
use crate::formula::value::{Res, Val, to_number, to_text};
use crate::{CellError, Value};

pub(super) const FUNCS: &[Func] = &[
    func(
        "CELL",
        Information,
        "info_type 要知道什么：address 地址，row 行号，col 列号，contents 内容，type 内容类型（b 空白，l 文本，v 其他），format 数字格式的代码，color 负数是否用颜色，parentheses 正数是否带括号，prefix 对齐方式，protect 是否锁定，width 列宽，filename 工作表名|[reference] 要查看的单元格，区域只看左上角；省略为公式所在的单元格",
        "返回单元格的地址、内容、格式等信息。",
        Call::Mixed("vr", |calc, a| cell::cell(calc, a).into()),
    )
    .with(VOLATILE | PLACES),
    func(
        "ERROR.TYPE",
        Information,
        "error_val 要识别的错误值",
        "返回错误值的编号，如 #N/A 为 7；不是错误时返回 #N/A。",
        Call::Lazy(|calc, args| each_value(calc, args, error_type)),
    ),
    func(
        "FIELDVALUE",
        Information,
        "value 带有字段的数据类型，如股票或地理|field_name 字段的名称",
        "取出关联数据类型的一个字段。Kernova 没有关联数据类型，普通的值都返回 #FIELD!。",
        Call::Each(field_value),
    )
    .with(NEW),
    func(
        "FORMATNUMBER",
        Information,
        "value 要显示的数字|[number_format] 数字格式代码，如 \"0.00\"",
        "让数字带着自己的格式。Kernova 的值还不能自带格式，目前只原样返回这个数字；要改显示方式请设置单元格格式，或用 TEXT。",
        Call::Each(|a| a.text(1).and(Ok(a.value(0).clone()))),
    )
    .with(NEW),
    func(
        "INFO",
        Information,
        "type_text 要知道什么：directory 当前文件夹，numfile 工作表数，origin 左上角的单元格，osversion 操作系统，recalc 重算方式，release Excel 版本号，system 系统名称",
        "返回当前操作环境的信息。",
        Call::Mixed("v", |calc, a| info(calc, &a[0]).into()),
    )
    .with(VOLATILE | GOES_OUT),
    func(
        "ISBLANK",
        Information,
        "value 要检查的值",
        "值是空白单元格时返回 TRUE。",
        Call::Lazy(|calc, args| is_each(calc, args, Value::is_empty)),
    ),
    func(
        "ISERR",
        Information,
        "value 要检查的值",
        "值是 #N/A 以外的错误时返回 TRUE。",
        Call::Lazy(|calc, args| {
            is_each(
                calc,
                args,
                |value| matches!(value, Value::Error(error) if *error != CellError::Na),
            )
        }),
    ),
    func(
        "ISERROR",
        Information,
        "value 要检查的值",
        "值是任何错误时返回 TRUE。",
        Call::Lazy(|calc, args| is_each(calc, args, |value| matches!(value, Value::Error(_)))),
    ),
    func(
        "ISEVEN",
        Information,
        "number 要检查的数字，小数部分忽略",
        "数字是偶数时返回 TRUE。",
        Call::Each(|a| is_even(a).map(Value::Bool)),
    )
    .with(NO_RANGES),
    func(
        "ISFORMULA",
        Information,
        "reference 要检查的单元格",
        "单元格里是公式时返回 TRUE。",
        Call::Mixed("r", |calc, a| is_formula(calc, &a[0]).into()),
    )
    .with(NEW | PLACES),
    func(
        "ISLOGICAL",
        Information,
        "value 要检查的值",
        "值是逻辑值 TRUE 或 FALSE 时返回 TRUE。",
        Call::Lazy(|calc, args| is_each(calc, args, |value| matches!(value, Value::Bool(_)))),
    ),
    func(
        "ISNA",
        Information,
        "value 要检查的值",
        "值是 #N/A 时返回 TRUE。",
        Call::Lazy(|calc, args| is_each(calc, args, |value| *value == Value::Error(CellError::Na))),
    ),
    func(
        "ISNONTEXT",
        Information,
        "value 要检查的值",
        "值不是文本时返回 TRUE，空白单元格也算。",
        Call::Lazy(|calc, args| is_each(calc, args, |value| !matches!(value, Value::Text(_)))),
    ),
    func(
        "ISNUMBER",
        Information,
        "value 要检查的值",
        "值是数字时返回 TRUE。",
        Call::Lazy(|calc, args| is_each(calc, args, |value| matches!(value, Value::Number(_)))),
    ),
    func(
        "ISODD",
        Information,
        "number 要检查的数字，小数部分忽略",
        "数字是奇数时返回 TRUE。",
        Call::Each(|a| is_even(a).map(|even| Value::Bool(!even))),
    )
    .with(NO_RANGES),
    func(
        "ISOMITTED",
        Information,
        "argument LAMBDA 的一个参数",
        "调用 LAMBDA 时没有给这个参数时返回 TRUE。",
        Call::Lazy(|calc, args| Val::V(calc.eval(&args[0]).is_missing().into())),
    )
    .with(NEW),
    func(
        "ISREF",
        Information,
        "value 要检查的值",
        "值是单元格引用时返回 TRUE。",
        Call::Lazy(|calc, args| Val::V(calc.eval(&args[0]).is_reference().into())),
    ),
    func(
        "ISTEXT",
        Information,
        "value 要检查的值",
        "值是文本时返回 TRUE。",
        Call::Lazy(|calc, args| is_each(calc, args, |value| matches!(value, Value::Text(_)))),
    ),
    func(
        "N",
        Information,
        "value 要转换的值，引用只看左上角的单元格",
        "把值变成数字：TRUE 为 1，文本为 0，数字和错误不变。",
        Call::Mixed("r", |calc, a| n(calc, &a[0])),
    ),
    func(
        "NA",
        Information,
        "",
        "返回错误值 #N/A。",
        Call::Each(|_| Err(CellError::Na)),
    ),
    func(
        "SHEET",
        Information,
        "[value] 工作表的名称或引用，省略为公式所在的工作表",
        "返回工作表是第几张，隐藏的也算在内。",
        Call::Mixed("r", |calc, a| sheet(calc, a.first()).into()),
    )
    .with(NEW | PLACES),
    func(
        "SHEETS",
        Information,
        "[reference] 引用，省略为整个工作簿",
        "返回引用涉及几张工作表。",
        Call::Mixed("r", |calc, a| sheets(calc, a.first()).into()),
    )
    .with(NEW | PLACES),
    func(
        "TYPE",
        Information,
        "value 要检查的值",
        "返回值的类型：1 数字，2 文本，4 逻辑值，16 错误，64 数组或多个单元格，128 函数。",
        Call::Mixed("r", |calc, a| Val::V(Value::Number(kind(calc, &a[0])))),
    ),
];

/// What a check says of a value, or of each value of an array.
fn is_each(calc: &mut Calc, args: &[Node], f: impl Fn(&Value) -> bool) -> Val {
    each_value(calc, args, |value| f(value).into())
}

/// `f` of the argument, or of each value of an array. An error is
/// something to look at here, not something to pass on.
fn each_value(calc: &mut Calc, args: &[Node], f: impl Fn(&Value) -> Value) -> Val {
    let val = calc.eval(&args[0]);
    match val {
        Val::Areas(_) => Val::V(f(&Value::Error(CellError::Value))),
        val => match calc.settled(val) {
            Val::V(value) => Val::V(f(&value)),
            other => calc.each(other, f),
        },
    }
}

fn error_type(value: &Value) -> Value {
    let Value::Error(error) = value else {
        return Value::Error(CellError::Na);
    };
    let number = match error {
        CellError::Null => 1,
        CellError::Div0 => 2,
        CellError::Value => 3,
        CellError::Ref => 4,
        CellError::Name => 5,
        CellError::Num => 6,
        CellError::Na => 7,
        CellError::GettingData | CellError::Busy => 8,
        CellError::Spill => 9,
        CellError::Connect => 10,
        CellError::Blocked => 11,
        CellError::Unknown => 12,
        CellError::Field => 13,
        CellError::Calc => 14,
        // Kernova's own; Excel would have stopped at it before.
        CellError::Circular => return value.clone(),
    };
    Value::Number(f64::from(number))
}

fn field_value(a: &Args) -> Res<Value> {
    if let Value::Error(error) = a.value(0) {
        return Err(*error);
    }
    a.text(1)?;
    Err(CellError::Field)
}

fn is_even(a: &Args) -> Res<bool> {
    // TRUE and FALSE are not taken for numbers here.
    if matches!(a.value(0), Value::Bool(_)) {
        return Err(CellError::Value);
    }
    Ok(to_number(a.value(0))?.trunc() % 2.0 == 0.0)
}

fn is_formula(calc: &mut Calc, val: &Val) -> Res<Val> {
    let (sheet, range) = one_area(val)?;
    let of = |at| {
        let cell = calc.sheets.get(sheet).and_then(|sheet| sheet.cell(at));
        Value::Bool(cell.is_some_and(|cell| cell.formula_text().is_some()))
    };
    each_cell(calc, sheet, range, of, Value::Bool(false))
}

fn n(calc: &mut Calc, val: &Val) -> Val {
    let of = |value: &Value| match value {
        Value::Bool(b) => Value::Number(f64::from(u8::from(*b))),
        Value::Text(_) | Value::Empty => Value::Number(0.0),
        other => other.clone(),
    };
    match val {
        Val::Area(sheet, range) => Val::V(of(&calc.cell(*sheet, range.start))),
        Val::Areas(_) => Val::err(CellError::Value),
        other => match calc.settled(other.clone()) {
            Val::V(value) => Val::V(of(&value)),
            other => calc.each(other, of),
        },
    }
}

fn sheet(calc: &mut Calc, val: Option<&Val>) -> Res<Value> {
    let index = match val {
        None | Some(Val::Missing) => calc.sheet,
        Some(Val::Area(sheet, _)) => *sheet,
        Some(Val::V(Value::Error(error))) => return Err(*error),
        Some(Val::V(name)) => {
            let name = to_text(name)?.to_lowercase();
            *calc.book.sheets.get(name.as_str()).ok_or(CellError::Na)?
        }
        Some(_) => return Err(CellError::Value),
    };
    Ok(Value::Number((index + 1) as f64))
}

fn sheets(calc: &mut Calc, val: Option<&Val>) -> Res<Value> {
    let count = match val {
        None | Some(Val::Missing) => calc.sheets.len(),
        Some(Val::Area(..)) => 1,
        Some(Val::Areas(areas)) => {
            let mut sheets: Vec<usize> = areas.iter().map(|(sheet, _)| *sheet).collect();
            sheets.sort_unstable();
            sheets.dedup();
            sheets.len()
        }
        Some(Val::V(Value::Error(error))) => return Err(*error),
        Some(_) => return Err(CellError::Value),
    };
    Ok(Value::Number(count as f64))
}

fn kind(calc: &mut Calc, val: &Val) -> f64 {
    let value = match val {
        Val::Area(sheet, range) if range.start == range.end => calc.cell(*sheet, range.start),
        Val::V(value) => value.clone(),
        Val::Area(..) | Val::Array(_) => return 64.0,
        Val::Lambda(_) => return 128.0,
        Val::Areas(_) | Val::Stack(_) => return 16.0,
        Val::Missing => Value::Empty,
    };
    match value {
        Value::Empty | Value::Number(_) => 1.0,
        Value::Text(_) => 2.0,
        Value::Bool(_) => 4.0,
        Value::Error(_) => 16.0,
    }
}

/// What INFO says of the machine and of Kernova, as if it were Excel.
fn info(calc: &mut Calc, kind: &Val) -> Res<Value> {
    let Val::V(kind) = kind else {
        return Err(CellError::Value);
    };
    let mac = cfg!(target_os = "macos");
    let text = match to_text(kind)?.trim().to_lowercase().as_str() {
        "directory" => {
            let folder = std::env::current_dir().map_err(|_| CellError::Na)?;
            format!("{}{}", folder.display(), std::path::MAIN_SEPARATOR)
        }
        "numfile" => return Ok(Value::Number(calc.sheets.len() as f64)),
        "origin" => "$A:$A$1".to_owned(),
        "osversion" if mac => "Macintosh (Intel) Version 10.15".to_owned(),
        "osversion" => "Windows (64-bit) NT 10.00".to_owned(),
        "recalc" => "自动".to_owned(),
        "release" => "16.0".to_owned(),
        "system" => if mac { "mac" } else { "pcdos" }.to_owned(),
        // These told of the memory, and give this error in newer versions.
        "memavail" | "memused" | "totmem" => return Err(CellError::Na),
        _ => return Err(CellError::Value),
    };
    Ok(Value::Text(text))
}
