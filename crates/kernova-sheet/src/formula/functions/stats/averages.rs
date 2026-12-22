//! 统计: averages, counts and the greatest and least.

use super::super::criteria::places;
use super::super::math::{sum_if, sum_ifs};
use super::super::{Call, Category::*, Func, NEW, func};
use super::{mean, of_all, of_numbers};
use crate::formula::eval::{Calc, Item};
use crate::formula::text_value::number_in;
use crate::formula::totals::Total;
use crate::formula::value::{Val, number};
use crate::{CellError, Value};

pub(in crate::formula::functions) const FUNCS: &[Func] = &[
    func(
        "AVERAGE",
        Statistical,
        "number1 要平均的数或区域|[number2] 更多要平均的数或区域|...",
        "返回参数的算术平均值。",
        Call::Mixed("r", |calc, a| {
            if let Some(total) = calc.totals(a) {
                return Val::from(match (total.error, total.numbers) {
                    (Some(error), _) => Err(error),
                    (None, 0) => Err(CellError::Div0),
                    (None, count) => Ok(number(total.sum / count as f64)),
                });
            }
            Val::from(calc.numbers(a).and_then(|numbers| mean(&numbers)))
        }),
    ),
    func(
        "AVERAGEA",
        Statistical,
        "value1 要平均的值或区域|[value2] 更多要平均的值或区域|...",
        "返回参数的平均值，单元格里的文本和 FALSE 算作 0，TRUE 算作 1。",
        Call::Mixed("r", |calc, a| {
            Val::from(calc.numbers_a(a).and_then(|numbers| mean(&numbers)))
        }),
    ),
    func(
        "AVERAGEIF",
        Statistical,
        "range 要检查条件的区域|criteria 条件，如 5、\">5\"、\"苹果*\"|[average_range] 要平均的区域，省略时就平均 range",
        "返回区域中满足给定条件的单元格的平均值。",
        Call::Mixed("rvr", |calc, a| {
            Val::from(sum_if(calc, a).and_then(|numbers| mean(&numbers)))
        }),
    ),
    func(
        "AVERAGEIFS",
        Statistical,
        "average_range 要平均的区域|criteria_range1 要检查第一个条件的区域|criteria1 第一个条件|[criteria_range2] 要检查下一个条件的区域|[criteria2] 下一个条件|...",
        "返回同时满足多组条件的单元格的平均值。",
        Call::Mixed("r|rv", |calc, a| {
            Val::from(sum_ifs(calc, a).and_then(|numbers| mean(&numbers)))
        }),
    ),
    func(
        "COUNT",
        Statistical,
        "value1 要计数的值或区域|[value2] 更多要计数的值或区域|...",
        "计算区域中包含数字的单元格个数。",
        Call::Mixed("r", |calc, a| {
            if let Some(total) = calc.totals(a) {
                return Value::Number(total.numbers as f64).into();
            }
            let mut count = 0;
            let result = calc.go_through(a, &mut |item| {
                count += u32::from(match item {
                    Item::Held(value) => matches!(value, Value::Number(_)),
                    Item::Given(Value::Text(text)) => number_in(text).is_some(),
                    Item::Given(value) => !matches!(value, Value::Error(_)),
                });
                Ok(())
            });
            Val::from(result.map(|()| Value::Number(f64::from(count))))
        }),
    ),
    func(
        "COUNTA",
        Statistical,
        "value1 要计数的值或区域|[value2] 更多要计数的值或区域|...",
        "计算区域中不是空白的单元格个数。",
        Call::Mixed("r", |calc, a| {
            if let Some(total) = calc.totals(a) {
                return Value::Number(total.filled as f64).into();
            }
            let mut count = 0;
            let result = calc.go_through(a, &mut |item| {
                count += u32::from(match item {
                    Item::Held(value) => !value.is_empty(),
                    Item::Given(_) => true,
                });
                Ok(())
            });
            Val::from(result.map(|()| Value::Number(f64::from(count))))
        }),
    ),
    func(
        "COUNTBLANK",
        Statistical,
        "range 要计数的区域",
        "计算区域中空白单元格的个数。",
        Call::Mixed("r", |calc, a| {
            let Val::Area(sheet, range) = a[0] else {
                return Val::err(a[0].error().unwrap_or(CellError::Value));
            };
            let mut filled = 0;
            calc.read(sheet, range, &mut |_, value| {
                filled += u64::from(!matches!(value, Value::Text(text) if text.is_empty()));
            });
            Val::V(Value::Number((range.len() - filled) as f64))
        }),
    ),
    func(
        "COUNTIF",
        Statistical,
        "range 要检查的区域|criteria 条件，如 5、\">5\"、\"苹果*\"",
        "计算区域中满足给定条件的单元格个数。",
        Call::Mixed("rv", count_ifs),
    ),
    func(
        "COUNTIFS",
        Statistical,
        "criteria_range1 要检查第一个条件的区域|criteria1 第一个条件|[criteria_range2] 要检查下一个条件的区域|[criteria2] 下一个条件|...",
        "计算同时满足多组条件的单元格个数。",
        Call::Mixed("|rv", count_ifs),
    ),
    func(
        "MAX",
        Statistical,
        "number1 要比较的数或区域|[number2] 更多要比较的数或区域|...",
        "返回一组数值中的最大值，不计逻辑值和文本。",
        Call::Mixed("r", |calc, a| match calc.totals(a) {
            Some(total) => extreme(&total, total.greatest),
            None => of_numbers(calc, a, |n| Ok(greatest(n))),
        }),
    ),
    func(
        "MAXA",
        Statistical,
        "value1 要比较的值或区域|[value2] 更多要比较的值或区域|...",
        "返回一组值中的最大值，单元格里的文本和 FALSE 算作 0，TRUE 算作 1。",
        Call::Mixed("r", |calc, a| of_all(calc, a, |n| Ok(greatest(n)))),
    ),
    func(
        "MAXIFS",
        Statistical,
        "max_range 要取最大值的区域|criteria_range1 要检查第一个条件的区域|criteria1 第一个条件|[criteria_range2] 要检查下一个条件的区域|[criteria2] 下一个条件|...",
        "返回同时满足多组条件的单元格中的最大值。",
        Call::Mixed("r|rv", |calc, a| {
            Val::from(sum_ifs(calc, a).map(|n| number(greatest(&n))))
        }),
    )
    .with(NEW),
    func(
        "MIN",
        Statistical,
        "number1 要比较的数或区域|[number2] 更多要比较的数或区域|...",
        "返回一组数值中的最小值，不计逻辑值和文本。",
        Call::Mixed("r", |calc, a| match calc.totals(a) {
            Some(total) => extreme(&total, total.least),
            None => of_numbers(calc, a, |n| Ok(least(n))),
        }),
    ),
    func(
        "MINA",
        Statistical,
        "value1 要比较的值或区域|[value2] 更多要比较的值或区域|...",
        "返回一组值中的最小值，单元格里的文本和 FALSE 算作 0，TRUE 算作 1。",
        Call::Mixed("r", |calc, a| of_all(calc, a, |n| Ok(least(n)))),
    ),
    func(
        "MINIFS",
        Statistical,
        "min_range 要取最小值的区域|criteria_range1 要检查第一个条件的区域|criteria1 第一个条件|[criteria_range2] 要检查下一个条件的区域|[criteria2] 下一个条件|...",
        "返回同时满足多组条件的单元格中的最小值。",
        Call::Mixed("r|rv", |calc, a| {
            Val::from(sum_ifs(calc, a).map(|n| number(least(&n))))
        }),
    )
    .with(NEW),
];

/// The greatest or least number of a range, 0 if it has none.
fn extreme(total: &Total, found: f64) -> Val {
    Val::from(match total.error {
        Some(error) => Err(error),
        None if total.numbers == 0 => Ok(Value::Number(0.0)),
        None => Ok(number(found)),
    })
}

/// 0 of nothing.
fn greatest(numbers: &[f64]) -> f64 {
    numbers.iter().copied().reduce(f64::max).unwrap_or(0.0)
}

/// 0 of nothing.
fn least(numbers: &[f64]) -> f64 {
    numbers.iter().copied().reduce(f64::min).unwrap_or(0.0)
}

fn count_ifs(calc: &mut Calc, args: &[Val]) -> Val {
    Val::from(
        places(calc, args).map(|places| Value::Number((places.at.len() + places.outside) as f64)),
    )
}
