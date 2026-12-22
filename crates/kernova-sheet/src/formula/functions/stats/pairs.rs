//! 统计: how two sets of numbers go together, and the line through them.

use super::super::{Call, Category::*, Func, NEW, func};
use super::single;
use super::spread::centre;
use crate::CellError;
use crate::formula::eval::Calc;
use crate::formula::value::{Res, Val, number};

pub(in crate::formula::functions) const FUNCS: &[Func] = &[
    func(
        "CORREL",
        Statistical,
        "array1 第一组数据|array2 第二组数据，个数相同",
        "返回两组数据的相关系数，从 -1 到 1。",
        Call::Mixed("r", |calc, a| of_pairs(calc, a, correlation)),
    ),
    func(
        "COVARIANCE.P",
        Statistical,
        "array1 第一组数据|array2 第二组数据，个数相同",
        "把数据当作整个总体，返回两组数据的协方差。",
        Call::Mixed("r", covariance),
    )
    .with(NEW),
    func(
        "COVARIANCE.S",
        Statistical,
        "array1 第一组数据|array2 第二组数据，个数相同",
        "把数据当作样本，返回两组数据的协方差。",
        Call::Mixed("r", |calc, a| {
            of_pairs(calc, a, |p| {
                if p.count < 2.0 {
                    return Err(CellError::Div0);
                }
                Ok(p.both / (p.count - 1.0))
            })
        }),
    )
    .with(NEW),
    func(
        "FORECAST",
        Statistical,
        "x 要预测的点|known_y's 已知的 y 值|known_x's 已知的 x 值，个数相同",
        "用已知数据的回归直线，预测某个 x 对应的 y 值。",
        Call::Mixed("vrr", forecast),
    ),
    func(
        "FORECAST.LINEAR",
        Statistical,
        "x 要预测的点|known_y's 已知的 y 值|known_x's 已知的 x 值，个数相同",
        "用已知数据的回归直线，预测某个 x 对应的 y 值，和 FORECAST 相同。",
        Call::Mixed("vrr", forecast),
    )
    .with(NEW),
    func(
        "INTERCEPT",
        Statistical,
        "known_y's 已知的 y 值|known_x's 已知的 x 值，个数相同",
        "返回回归直线的截距，即 x 为 0 时的 y 值。",
        Call::Mixed("r", |calc, a| {
            of_pairs(calc, a, |p| Ok(p.mean_a - p.slope()? * p.mean_b))
        }),
    ),
    func(
        "PEARSON",
        Statistical,
        "array1 第一组数据|array2 第二组数据，个数相同",
        "返回两组数据的皮尔逊相关系数，和 CORREL 相同。",
        Call::Mixed("r", |calc, a| of_pairs(calc, a, correlation)),
    ),
    func(
        "RSQ",
        Statistical,
        "known_y's 已知的 y 值|known_x's 已知的 x 值，个数相同",
        "返回相关系数的平方，即 y 的变化中能用 x 解释的比例。",
        Call::Mixed("r", |calc, a| {
            of_pairs(calc, a, |p| correlation(p).map(|r| r * r))
        }),
    ),
    func(
        "SLOPE",
        Statistical,
        "known_y's 已知的 y 值|known_x's 已知的 x 值，个数相同",
        "返回回归直线的斜率。",
        Call::Mixed("r", |calc, a| of_pairs(calc, a, Pairs::slope)),
    ),
    func(
        "STEYX",
        Statistical,
        "known_y's 已知的 y 值，至少三个|known_x's 已知的 x 值，个数相同",
        "返回用回归直线预测 y 时的标准误差。",
        Call::Mixed("r", |calc, a| {
            Val::from(standard_error(calc, a).map(number))
        }),
    ),
];

/// What pairs of numbers add up to about their means.
struct Pairs {
    count: f64,
    mean_a: f64,
    mean_b: f64,
    squares_a: f64,
    squares_b: f64,
    both: f64,
}

impl Pairs {
    /// `#DIV/0!` if there are none.
    fn new(a: &[f64], b: &[f64]) -> Res<Pairs> {
        if a.is_empty() {
            return Err(CellError::Div0);
        }
        let count = a.len() as f64;
        let (mean_a, mean_b) = (centre(a), centre(b));
        let (mut squares_a, mut squares_b, mut both) = (0.0, 0.0, 0.0);
        let (mut off_a, mut off_b) = (0.0, 0.0);
        for (a, b) in a.iter().zip(b) {
            let (da, db) = (a - mean_a, b - mean_b);
            squares_a += da * da;
            squares_b += db * db;
            both += da * db;
            off_a += da;
            off_b += db;
        }
        // The means are rounded; this takes out what that adds.
        Ok(Pairs {
            count,
            mean_a,
            mean_b,
            squares_a: squares_a - off_a * off_a / count,
            squares_b: squares_b - off_b * off_b / count,
            both: both - off_a * off_b / count,
        })
    }

    /// The slope of the first of each pair along the second.
    fn slope(&self) -> Res<f64> {
        if self.squares_b <= 0.0 {
            return Err(CellError::Div0);
        }
        Ok(self.both / self.squares_b)
    }
}

fn of_pairs(calc: &mut Calc, args: &[Val], f: fn(&Pairs) -> Res<f64>) -> Val {
    Val::from(
        calc.pairs(&args[0], &args[1])
            .and_then(|(a, b)| f(&Pairs::new(&a, &b)?))
            .map(number),
    )
}

fn correlation(p: &Pairs) -> Res<f64> {
    if p.squares_a <= 0.0 || p.squares_b <= 0.0 {
        return Err(CellError::Div0);
    }
    let r = p.both / (p.squares_a.sqrt() * p.squares_b.sqrt());
    Ok(r.clamp(-1.0, 1.0))
}

pub(in crate::formula::functions) fn covariance(calc: &mut Calc, args: &[Val]) -> Val {
    of_pairs(calc, args, |p| Ok(p.both / p.count))
}

fn forecast(calc: &mut Calc, args: &[Val]) -> Val {
    let point = |calc: &mut Calc| {
        let x = single(&args[0])?;
        let (ys, xs) = calc.pairs(&args[1], &args[2])?;
        let line = Pairs::new(&ys, &xs)?;
        Ok(number(line.mean_a + line.slope()? * (x - line.mean_b)))
    };
    Val::from(point(calc))
}

fn standard_error(calc: &mut Calc, args: &[Val]) -> Res<f64> {
    let (ys, xs) = calc.pairs(&args[0], &args[1])?;
    if ys.len() < 3 {
        return Err(CellError::Div0);
    }
    let line = Pairs::new(&ys, &xs)?;
    let slope = line.slope()?;
    let left: f64 = ys
        .iter()
        .zip(&xs)
        .map(|(y, x)| ((y - line.mean_a) - slope * (x - line.mean_b)).powi(2))
        .sum();
    Ok((left / (line.count - 2.0)).sqrt())
}
