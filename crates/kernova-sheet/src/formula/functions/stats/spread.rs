//! 统计: how numbers lie about their mean, and other means.

use super::super::{Call, Category::*, Func, NEW, func};
use super::{of_all, of_numbers};
use crate::CellError;
use crate::formula::value::Res;

pub(in crate::formula::functions) const FUNCS: &[Func] = &[
    func(
        "AVEDEV",
        Statistical,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "返回各数据与它们平均值之差的绝对值的平均值。",
        Call::Mixed("r", |calc, a| {
            of_numbers(calc, a, |numbers| {
                let mean = centre(some(numbers, CellError::Num)?);
                let sum: f64 = numbers.iter().map(|x| (x - mean).abs()).sum();
                Ok(sum / numbers.len() as f64)
            })
        }),
    ),
    func(
        "DEVSQ",
        Statistical,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "返回各数据与它们平均值之差的平方和。",
        Call::Mixed("r", |calc, a| {
            of_numbers(calc, a, |numbers| {
                Ok(squares(some(numbers, CellError::Num)?))
            })
        }),
    ),
    func(
        "GEOMEAN",
        Statistical,
        "number1 正数或区域|[number2] 更多正数或区域|...",
        "返回一组正数的几何平均值。",
        Call::Mixed("r", |calc, a| of_numbers(calc, a, geometric_mean)),
    ),
    func(
        "HARMEAN",
        Statistical,
        "number1 正数或区域|[number2] 更多正数或区域|...",
        "返回一组正数的调和平均值，即倒数的平均值的倒数。",
        Call::Mixed("r", |calc, a| {
            of_numbers(calc, a, |numbers| {
                positive(some(numbers, CellError::Na)?)?;
                let sum: f64 = numbers.iter().map(|x| 1.0 / x).sum();
                Ok(numbers.len() as f64 / sum)
            })
        }),
    ),
    func(
        "KURT",
        Statistical,
        "number1 数据或区域，至少四个数|[number2] 更多数据或区域|...",
        "返回一组数据的峰度：比正态分布更尖为正，更平为负。",
        Call::Mixed("r", |calc, a| {
            of_numbers(calc, a, |numbers| {
                let n = numbers.len() as f64;
                if n < 4.0 {
                    return Err(CellError::Div0);
                }
                let fourth = moment(numbers, 4, n - 1.0)?;
                let outer = (n - 2.0) * (n - 3.0);
                Ok(n * (n + 1.0) / ((n - 1.0) * outer) * fourth
                    - 3.0 * (n - 1.0) * (n - 1.0) / outer)
            })
        }),
    ),
    func(
        "SKEW",
        Statistical,
        "number1 数据或区域，至少三个数|[number2] 更多数据或区域|...",
        "返回一组样本数据的偏度：长尾在右边为正，在左边为负。",
        Call::Mixed("r", |calc, a| {
            of_numbers(calc, a, |numbers| {
                let n = numbers.len() as f64;
                if n < 3.0 {
                    return Err(CellError::Div0);
                }
                Ok(n / ((n - 1.0) * (n - 2.0)) * moment(numbers, 3, n - 1.0)?)
            })
        }),
    ),
    func(
        "SKEW.P",
        Statistical,
        "number1 数据或区域，至少三个数|[number2] 更多数据或区域|...",
        "把数据当作整个总体，返回它的偏度。",
        Call::Mixed("r", |calc, a| {
            of_numbers(calc, a, |numbers| {
                let n = numbers.len() as f64;
                if n < 3.0 {
                    return Err(CellError::Div0);
                }
                Ok(moment(numbers, 3, n)? / n)
            })
        }),
    )
    .with(NEW),
    func(
        "STDEV.P",
        Statistical,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "把数据当作整个总体，返回标准偏差，不计逻辑值和文本。",
        Call::Mixed("r", |calc, a| of_numbers(calc, a, deviation_p)),
    )
    .with(NEW),
    func(
        "STDEV.S",
        Statistical,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "把数据当作样本，估算标准偏差，不计逻辑值和文本。",
        Call::Mixed("r", |calc, a| of_numbers(calc, a, deviation_s)),
    )
    .with(NEW),
    func(
        "STDEVA",
        Statistical,
        "value1 数据或区域|[value2] 更多数据或区域|...",
        "把数据当作样本，估算标准偏差，文本和 FALSE 算作 0，TRUE 算作 1。",
        Call::Mixed("r", |calc, a| of_all(calc, a, deviation_s)),
    ),
    func(
        "STDEVPA",
        Statistical,
        "value1 数据或区域|[value2] 更多数据或区域|...",
        "把数据当作整个总体，返回标准偏差，文本和 FALSE 算作 0，TRUE 算作 1。",
        Call::Mixed("r", |calc, a| of_all(calc, a, deviation_p)),
    ),
    func(
        "VAR.P",
        Statistical,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "把数据当作整个总体，返回方差，不计逻辑值和文本。",
        Call::Mixed("r", |calc, a| of_numbers(calc, a, variance_p)),
    )
    .with(NEW),
    func(
        "VAR.S",
        Statistical,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "把数据当作样本，估算方差，不计逻辑值和文本。",
        Call::Mixed("r", |calc, a| of_numbers(calc, a, variance_s)),
    )
    .with(NEW),
    func(
        "VARA",
        Statistical,
        "value1 数据或区域|[value2] 更多数据或区域|...",
        "把数据当作样本，估算方差，文本和 FALSE 算作 0，TRUE 算作 1。",
        Call::Mixed("r", |calc, a| of_all(calc, a, variance_s)),
    ),
    func(
        "VARPA",
        Statistical,
        "value1 数据或区域|[value2] 更多数据或区域|...",
        "把数据当作整个总体，返回方差，文本和 FALSE 算作 0，TRUE 算作 1。",
        Call::Mixed("r", |calc, a| of_all(calc, a, variance_p)),
    ),
];

/// The numbers, or an error if there are none.
fn some(numbers: &[f64], error: CellError) -> Res<&[f64]> {
    if numbers.is_empty() {
        Err(error)
    } else {
        Ok(numbers)
    }
}

/// `#NUM!` unless all numbers are above 0.
fn positive(numbers: &[f64]) -> Res<()> {
    if numbers.iter().any(|x| *x <= 0.0) {
        Err(CellError::Num)
    } else {
        Ok(())
    }
}

/// The mean, put right by what the numbers add up to about it, so that
/// numbers alike in their first digits keep their last ones.
pub(super) fn centre(numbers: &[f64]) -> f64 {
    let n = numbers.len() as f64;
    let mean = numbers.iter().sum::<f64>() / n;
    let off = numbers.iter().map(|x| x - mean).sum::<f64>() / n;
    if off.is_finite() { mean + off } else { mean }
}

/// The sum of the squares of what the numbers differ from their mean by.
pub(super) fn squares(numbers: &[f64]) -> f64 {
    let mean = centre(numbers);
    let (mut sum, mut off) = (0.0, 0.0);
    for x in numbers {
        let d = x - mean;
        sum += d * d;
        off += d;
    }
    // The mean itself is rounded; this takes out what that adds.
    sum - off * off / numbers.len().max(1) as f64
}

pub(in crate::formula::functions) fn variance_s(numbers: &[f64]) -> Res<f64> {
    if numbers.len() < 2 {
        return Err(CellError::Div0);
    }
    Ok(squares(numbers) / (numbers.len() - 1) as f64)
}

pub(in crate::formula::functions) fn variance_p(numbers: &[f64]) -> Res<f64> {
    if numbers.is_empty() {
        return Err(CellError::Div0);
    }
    Ok(squares(numbers) / numbers.len() as f64)
}

pub(in crate::formula::functions) fn deviation_s(numbers: &[f64]) -> Res<f64> {
    variance_s(numbers).map(f64::sqrt)
}

pub(in crate::formula::functions) fn deviation_p(numbers: &[f64]) -> Res<f64> {
    variance_p(numbers).map(f64::sqrt)
}

/// The sum of a power of what the numbers differ from their mean by,
/// counted in standard deviations with `freedom` below their squares.
fn moment(numbers: &[f64], power: i32, freedom: f64) -> Res<f64> {
    let mean = centre(numbers);
    let deviation = (squares(numbers) / freedom).sqrt();
    if deviation == 0.0 {
        return Err(CellError::Div0);
    }
    Ok(numbers
        .iter()
        .map(|x| ((x - mean) / deviation).powi(power))
        .sum())
}

fn geometric_mean(numbers: &[f64]) -> Res<f64> {
    positive(some(numbers, CellError::Num)?)?;
    let n = numbers.len() as f64;
    // As a number from 1/2 to 1 and a power of two, so that no product is
    // too big or too small.
    let (mut product, mut twos) = (1.0, 0i64);
    for x in numbers {
        let (part, exponent) = libm::frexp(product * libm::frexp(*x).0);
        product = part;
        twos += i64::from(exponent) + i64::from(libm::frexp(*x).1);
    }
    let plain = libm::ldexp(product, twos.clamp(-2000, 2000) as i32);
    if plain.is_normal() {
        return Ok(match numbers.len() {
            1 => plain,
            2 => plain.sqrt(),
            3 => libm::cbrt(plain),
            _ => libm::pow(plain, 1.0 / n),
        });
    }
    // Whole powers of two outside the root are exact.
    let count = numbers.len() as i64;
    let (whole, left) = (twos.div_euclid(count), twos.rem_euclid(count));
    let root = libm::pow(product, 1.0 / n) * libm::exp2(left as f64 / n);
    Ok(libm::ldexp(root, whole as i32))
}
