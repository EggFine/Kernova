//! 数学与三角函数.

use super::criteria::{numbers_at, places};
use super::{Call, Category::*, Func, func};
use crate::format::{round_half_away, round15};
use crate::formula::eval::{Calc, power};
use crate::formula::value::{Array, Res, Val, number, zip_arrays};
use crate::{CellError, Value};

pub(super) const FUNCS: &[Func] = &[
    func(
        "ABS",
        Math,
        "number 要取绝对值的数",
        "返回数字的绝对值，即不带正负号的数。",
        Call::Each(|a| Ok(a.num(0)?.abs().into())),
    ),
    func(
        "INT",
        Math,
        "number 要取整的数",
        "把数字向下取整到最接近的整数。",
        Call::Each(|a| Ok(a.num(0)?.floor().into())),
    ),
    func(
        "MOD",
        Math,
        "number 被除数|divisor 除数",
        "返回两数相除的余数，正负号和除数相同。",
        Call::Each(|a| {
            let (x, y) = (a.num(0)?, a.num(1)?);
            if y == 0.0 {
                return Err(CellError::Div0);
            }
            Ok((x - y * (x / y).floor()).into())
        }),
    ),
    func(
        "PI",
        Math,
        "",
        "返回圆周率 π，精确到 15 位。",
        Call::Each(|_| Ok(std::f64::consts::PI.into())),
    ),
    func(
        "POWER",
        Math,
        "number 底数|power 指数",
        "返回数字的乘幂。",
        Call::Each(|a| Ok(power(a.num(0)?, a.num(1)?)?.into())),
    ),
    func(
        "PRODUCT",
        Math,
        "number1 要相乘的数或区域|[number2] 更多要相乘的数或区域|...",
        "返回所有参数的乘积。",
        Call::Mixed("r", |calc, a| {
            Val::from(calc.numbers(a).map(|numbers| {
                if numbers.is_empty() {
                    Value::Number(0.0)
                } else {
                    number(numbers.iter().product())
                }
            }))
        }),
    ),
    func(
        "ROUND",
        Math,
        "number 要舍入的数|num_digits 保留几位小数，负数表示舍入到小数点左边",
        "按指定的位数把数字四舍五入。",
        Call::Each(|a| Ok(round_half_away(a.num(0)?, digits(a.num(1)?)).into())),
    ),
    func(
        "ROUNDDOWN",
        Math,
        "number 要舍去尾数的数|num_digits 保留几位小数",
        "按指定的位数向零的方向舍去。",
        Call::Each(|a| Ok(cut(a.num(0)?, digits(a.num(1)?), f64::floor).into())),
    ),
    func(
        "ROUNDUP",
        Math,
        "number 要进位的数|num_digits 保留几位小数",
        "按指定的位数向远离零的方向进位。",
        Call::Each(|a| Ok(cut(a.num(0)?, digits(a.num(1)?), f64::ceil).into())),
    ),
    func(
        "SIGN",
        Math,
        "number 任意数字",
        "返回数字的符号：正数为 1，零为 0，负数为 -1。",
        Call::Each(|a| {
            let x = a.num(0)?;
            Ok(if x == 0.0 { 0.0 } else { x.signum() }.into())
        }),
    ),
    func(
        "SQRT",
        Math,
        "number 要开平方的数，不能是负数",
        "返回数字的平方根。",
        Call::Each(|a| {
            let x = a.num(0)?;
            if x < 0.0 {
                return Err(CellError::Num);
            }
            Ok(x.sqrt().into())
        }),
    ),
    func(
        "SUM",
        Math,
        "number1 要相加的数或区域|[number2] 更多要相加的数或区域|...",
        "计算单元格区域中所有数值的和。",
        Call::Mixed("r", |calc, a| {
            Val::from(calc.numbers(a).map(|numbers| number(numbers.iter().sum())))
        }),
    ),
    func(
        "SUMIF",
        Math,
        "range 要检查条件的区域|criteria 条件，如 5、\">5\"、\"苹果*\"|[sum_range] 要相加的区域，省略时就加 range",
        "对满足条件的单元格求和。",
        Call::Mixed("rvr", |calc, a| {
            Val::from(sum_if(calc, a).map(|numbers| number(numbers.iter().sum())))
        }),
    ),
    func(
        "SUMIFS",
        Math,
        "sum_range 要相加的区域|criteria_range1 要检查第一个条件的区域|criteria1 第一个条件|[criteria_range2] 要检查下一个条件的区域|[criteria2] 下一个条件|...",
        "对同时满足多组条件的单元格求和。",
        Call::Mixed("r|rv", |calc, a| {
            Val::from(sum_ifs(calc, a).map(|numbers| number(numbers.iter().sum())))
        }),
    ),
    func(
        "SUMPRODUCT",
        Math,
        "array1 第一个数组|[array2] 要和它对应相乘的数组|...",
        "返回几个区域对应数值的乘积之和。",
        Call::Mixed("r", |calc, a| Val::from(sum_product(calc, a))),
    ),
];

/// A count of digits as ROUND takes it.
fn digits(n: f64) -> i32 {
    n.trunc().clamp(-400.0, 400.0) as i32
}

/// A number cut or raised at a digit, away from what binary fractions make
/// of it: `ROUNDDOWN(2.3,1)` is 2.3.
fn cut(x: f64, digits: i32, f: fn(f64) -> f64) -> f64 {
    if digits > 300 || x == 0.0 {
        return x;
    }
    if digits < -308 {
        return 0.0;
    }
    let factor = 10f64.powi(digits.abs());
    let scaled = round15(if digits >= 0 { x * factor } else { x / factor });
    let whole = f(scaled.abs()).copysign(x);
    round15(if digits >= 0 {
        whole / factor
    } else {
        whole * factor
    })
}

/// The numbers SUMIF and AVERAGEIF work on.
pub(super) fn sum_if(calc: &mut Calc, args: &[Val]) -> Res<Vec<f64>> {
    let places = places(calc, &args[..2])?;
    let range = match args.get(2) {
        None | Some(Val::Missing) => &args[0],
        Some(range) => range,
    };
    numbers_at(calc, range, &places, true)
}

/// The numbers SUMIFS and AVERAGEIFS work on.
pub(super) fn sum_ifs(calc: &mut Calc, args: &[Val]) -> Res<Vec<f64>> {
    let places = places(calc, &args[1..])?;
    numbers_at(calc, &args[0], &places, false)
}

fn sum_product(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    let mut arrays = Vec::new();
    for arg in args {
        arrays.push(calc.array(arg)?);
    }
    let size = (arrays[0].rows(), arrays[0].cols());
    if arrays.iter().any(|a| (a.rows(), a.cols()) != size) {
        return Err(CellError::Value);
    }
    let borrowed: Vec<&Array> = arrays.iter().map(|array| &**array).collect();
    let products = zip_arrays(&borrowed, |values| {
        let mut product = 1.0;
        for value in values {
            match value {
                Value::Number(n) => product *= n,
                Value::Error(error) => return Value::Error(*error),
                _ => product = 0.0,
            }
        }
        number(product)
    })?;
    let mut sum = 0.0;
    for value in products.held_values() {
        match value {
            Value::Number(n) => sum += n,
            Value::Error(error) => return Err(*error),
            _ => {}
        }
    }
    if let Value::Number(n) = products.rest() {
        sum += n * products.rest_count() as f64;
    }
    Ok(number(sum))
}
