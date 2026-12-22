//! 统计: tests of hypotheses, and confidence intervals.

use super::super::special::{Dd, Tails, gamma_tails, normal_inverse, normal_tails};
use super::super::{Args, Call, Category::*, Func, NEW, func};
use super::continuous::{Part, fisher, student, student_inverse};
use super::single;
use super::spread::{centre, deviation_s, squares, variance_s};
use crate::formula::eval::Calc;
use crate::formula::value::{Res, Val, number};
use crate::{CellError, Value};

pub(in crate::formula::functions) const FUNCS: &[Func] = &[
    func(
        "CHISQ.TEST",
        Statistical,
        "actual_range 实际观察到的次数|expected_range 期望的次数，大小相同",
        "返回卡方检验的概率：实际次数与期望次数的差别全出于偶然的可能性。",
        Call::Mixed("r", chi_squared_test),
    )
    .with(NEW),
    func(
        "CONFIDENCE.NORM",
        Statistical,
        "alpha 显著水平，如 0.05 对应 95% 的置信度|standard_dev 总体的标准偏差，已知|size 样本大小，小数部分截去",
        "用正态分布，返回总体平均值的置信区间的一半宽度。",
        Call::Each(confidence),
    )
    .with(NEW),
    func(
        "CONFIDENCE.T",
        Statistical,
        "alpha 显著水平，如 0.05 对应 95% 的置信度|standard_dev 标准偏差|size 样本大小，小数部分截去",
        "用学生 t 分布，返回总体平均值的置信区间的一半宽度。",
        Call::Each(|a| {
            let (alpha, deviation, size) = confidence_arguments(a)?;
            if size < 2.0 {
                return Err(CellError::Div0);
            }
            let parts = Tails {
                lower: alpha,
                upper: 1.0 - alpha,
            };
            Ok((student_inverse(parts, (size - 1.0).min(1e15)) * deviation / size.sqrt()).into())
        }),
    )
    .with(NEW),
    func(
        "F.TEST",
        Statistical,
        "array1 第一组数据|array2 第二组数据",
        "返回 F 检验的双尾概率：两组数据的方差没有差别的可能性。",
        Call::Mixed("r", fisher_test),
    )
    .with(NEW),
    func(
        "T.TEST",
        Statistical,
        "array1 第一组数据|array2 第二组数据|tails 1 单尾，2 双尾|type 1 成对数据，2 两组方差相等，3 两组方差不等",
        "返回学生 t 检验的概率：两组数据的平均值没有差别的可能性。",
        Call::Mixed("rrv", student_test),
    )
    .with(NEW),
    func(
        "Z.TEST",
        Statistical,
        "array 样本数据|x 要检验的平均值|[sigma] 总体的标准偏差，省略时用样本的标准偏差",
        "返回 z 检验的单尾概率：总体平均值为 x 时，样本平均值比现在更大的可能性。",
        Call::Mixed("rv", normal_test),
    )
    .with(NEW),
];

pub(in crate::formula::functions) fn chi_squared_test(calc: &mut Calc, args: &[Val]) -> Val {
    let chance = |calc: &mut Calc| {
        let (actual, expected) = (calc.array(&args[0])?, calc.array(&args[1])?);
        if actual.len() != expected.len() || actual.len() < 2 {
            return Err(CellError::Na);
        }
        let mut sum = 0.0;
        for (actual, expected) in actual.values().zip(expected.values()) {
            match (actual, expected) {
                (Value::Error(error), _) | (_, Value::Error(error)) => return Err(*error),
                (Value::Number(_), Value::Number(expected)) if *expected == 0.0 => {
                    return Err(CellError::Div0);
                }
                (Value::Number(actual), Value::Number(expected)) => {
                    if *expected < 0.0 || *actual < 0.0 {
                        return Err(CellError::Num);
                    }
                    sum += (actual - expected) * ((actual - expected) / expected);
                }
                _ => {}
            }
        }
        let freedom = if actual.rows() > 1 && actual.cols() > 1 {
            (actual.rows() - 1) * (actual.cols() - 1)
        } else {
            actual.len() - 1
        };
        let tails = gamma_tails(freedom as f64 / 2.0, Dd::from(sum / 2.0));
        Ok(number(tails.upper))
    };
    Val::from(chance(calc))
}

fn confidence_arguments(a: &Args) -> Res<(f64, f64, f64)> {
    let (alpha, deviation, size) = (a.num(0)?, a.num(1)?, a.int(2)?);
    if alpha > 0.0 && alpha < 1.0 && deviation > 0.0 && size >= 1.0 {
        Ok((alpha, deviation, size))
    } else {
        Err(CellError::Num)
    }
}

pub(in crate::formula::functions) fn confidence(a: &Args) -> Res<Value> {
    let (alpha, deviation, size) = confidence_arguments(a)?;
    let z = normal_inverse(Tails {
        lower: 1.0 - alpha / 2.0,
        upper: alpha / 2.0,
    });
    Ok((z * deviation / size.sqrt()).into())
}

pub(in crate::formula::functions) fn fisher_test(calc: &mut Calc, args: &[Val]) -> Val {
    let chance = |calc: &mut Calc| {
        let a = calc.numbers(&args[..1])?;
        let b = calc.numbers(&args[1..2])?;
        let (first, second) = (variance_s(&a)?, variance_s(&b)?);
        if first == 0.0 || second == 0.0 {
            return Err(CellError::Div0);
        }
        let (n, m) = ((a.len() - 1) as f64, (b.len() - 1) as f64);
        let ratio = first / second;
        if !ratio.is_finite() {
            return Err(CellError::Num);
        }
        let upper = to_number(fisher(ratio, n, m, Part::Upper)?);
        let lower = to_number(fisher(ratio, n, m, Part::Lower)?);
        Ok(number(2.0 * upper.min(lower)))
    };
    Val::from(chance(calc))
}

fn to_number(value: Value) -> f64 {
    match value {
        Value::Number(n) => n,
        _ => f64::NAN,
    }
}

pub(in crate::formula::functions) fn student_test(calc: &mut Calc, args: &[Val]) -> Val {
    let chance = |calc: &mut Calc| {
        let (tails, kind) = (single(&args[2])?.trunc(), single(&args[3])?.trunc());
        let sides = if tails == 1.0 || tails == 2.0 {
            tails
        } else {
            return Err(CellError::Num);
        };
        let (t, freedom) = match kind {
            1.0 => paired(calc, args)?,
            2.0 => unpaired(calc, args, true)?,
            3.0 => unpaired(calc, args, false)?,
            _ => return Err(CellError::Num),
        };
        Ok(number(sides * student(t.abs(), freedom).upper))
    };
    Val::from(chance(calc))
}

/// How far the mean difference of pairs is from 0, in its standard errors,
/// and the degrees of freedom.
fn paired(calc: &mut Calc, args: &[Val]) -> Res<(f64, f64)> {
    let (a, b) = calc.pairs(&args[0], &args[1])?;
    let differences: Vec<f64> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
    let count = differences.len() as f64;
    let error = deviation_s(&differences)? / count.sqrt();
    if error == 0.0 {
        return Err(CellError::Div0);
    }
    Ok((centre(&differences) / error, count - 1.0))
}

/// The same for the means of two samples, whose variances are taken to be
/// `equal` or not.
fn unpaired(calc: &mut Calc, args: &[Val], equal: bool) -> Res<(f64, f64)> {
    let a = calc.numbers(&args[..1])?;
    let b = calc.numbers(&args[1..2])?;
    if a.len() < 2 || b.len() < 2 {
        return Err(CellError::Div0);
    }
    let (n, m) = (a.len() as f64, b.len() as f64);
    let (error, freedom) = if equal {
        let freedom = n + m - 2.0;
        let variance = (squares(&a) + squares(&b)) / freedom;
        (variance * (1.0 / n + 1.0 / m), freedom)
    } else {
        let (first, second) = (variance_s(&a)? / n, variance_s(&b)? / m);
        let both = first + second;
        // B. L. Welch's degrees of freedom, which Excel does not round.
        let freedom = both * both / (first * first / (n - 1.0) + second * second / (m - 1.0));
        (both, freedom)
    };
    if error == 0.0 {
        return Err(CellError::Div0);
    }
    Ok(((centre(&a) - centre(&b)) / error.sqrt(), freedom))
}

pub(in crate::formula::functions) fn normal_test(calc: &mut Calc, args: &[Val]) -> Val {
    let chance = |calc: &mut Calc| {
        let numbers = calc.numbers(&args[..1])?;
        let x = single(&args[1])?;
        let sigma = match args.get(2) {
            None | Some(Val::Missing) => None,
            Some(sigma) => Some(single(sigma)?),
        };
        if numbers.is_empty() {
            return Err(CellError::Na);
        }
        let sigma = match sigma {
            Some(sigma) if sigma <= 0.0 => return Err(CellError::Num),
            Some(sigma) => sigma,
            None => deviation_s(&numbers)?,
        };
        if sigma == 0.0 {
            return Err(CellError::Div0);
        }
        let z = (centre(&numbers) - x) / (sigma / (numbers.len() as f64).sqrt());
        Ok(number(normal_tails(Dd::from(z)).upper))
    };
    Val::from(chance(calc))
}
