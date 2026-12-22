//! 信息.

use super::{Call, Category::*, Func, NEW, func};
use crate::formula::eval::Calc;
use crate::formula::node::Node;
use crate::formula::value::Val;
use crate::{CellError, Value};

pub(super) const FUNCS: &[Func] = &[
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
        "ISNUMBER",
        Information,
        "value 要检查的值",
        "值是数字时返回 TRUE。",
        Call::Lazy(|calc, args| is_each(calc, args, |value| matches!(value, Value::Number(_)))),
    ),
    func(
        "ISOMITTED",
        Information,
        "argument LAMBDA 的一个参数",
        "调用 LAMBDA 时没有给这个参数时返回 TRUE。",
        Call::Lazy(|calc, args| Val::V(calc.eval(&args[0]).is_missing().into())),
    )
    .with(NEW),
    func(
        "ISTEXT",
        Information,
        "value 要检查的值",
        "值是文本时返回 TRUE。",
        Call::Lazy(|calc, args| is_each(calc, args, |value| matches!(value, Value::Text(_)))),
    ),
    func(
        "NA",
        Information,
        "",
        "返回错误值 #N/A。",
        Call::Each(|_| Err(CellError::Na)),
    ),
];

/// What a check says of a value, or of each value of an array.
fn is_each(calc: &mut Calc, args: &[Node], f: impl Fn(&Value) -> bool) -> Val {
    let val = calc.eval(&args[0]);
    match val {
        Val::Areas(_) => Val::V(f(&Value::Error(CellError::Value)).into()),
        val => match calc.settled(val) {
            // An error is something to check, not something to pass on.
            Val::V(value) => Val::V(f(&value).into()),
            other => calc.each(other, |value| f(value).into()),
        },
    }
}
