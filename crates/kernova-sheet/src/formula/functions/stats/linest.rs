//! 统计: regression by least squares, on one or more columns of x.

use super::super::special::Dd;
use super::super::{Call, Category::*, Func, func};
use super::single;
use crate::formula::eval::Calc;
use crate::formula::value::{Array, Res, Val, number, to_bool};
use crate::{CellError, Value};

pub(in crate::formula::functions) const FUNCS: &[Func] = &[
    func(
        "GROWTH",
        Statistical,
        "known_y's 已知的 y 值，都是正数|[known_x's] 已知的 x 值，省略为 1、2、3……|[new_x's] 要预测的 x 值，省略时和 known_x's 相同|[const] TRUE 或省略正常计算系数 b，FALSE 强制 b 为 1",
        "用指数曲线 y = b*m^x 拟合已知数据，返回曲线上的 y 值。",
        Call::Mixed("rrrv", |calc, a| Val::from(trend(calc, a, true))),
    ),
    func(
        "LINEST",
        Statistical,
        "known_y's 已知的 y 值|[known_x's] 已知的 x 值，可以有几列，省略为 1、2、3……|[const] TRUE 或省略正常计算截距 b，FALSE 强制 b 为 0|[stats] TRUE 还返回各项回归统计，FALSE 或省略只返回系数",
        "用最小二乘法拟合直线 y = mx + b，返回描述这条直线的数组。",
        Call::Mixed("rrv", |calc, a| Val::from(line(calc, a, false))),
    ),
    func(
        "LOGEST",
        Statistical,
        "known_y's 已知的 y 值，都是正数|[known_x's] 已知的 x 值，可以有几列，省略为 1、2、3……|[const] TRUE 或省略正常计算系数 b，FALSE 强制 b 为 1|[stats] TRUE 还返回各项回归统计，FALSE 或省略只返回系数",
        "用指数曲线 y = b*m^x 拟合数据，返回描述这条曲线的数组。",
        Call::Mixed("rrv", |calc, a| Val::from(line(calc, a, true))),
    ),
    func(
        "TREND",
        Statistical,
        "known_y's 已知的 y 值|[known_x's] 已知的 x 值，可以有几列，省略为 1、2、3……|[new_x's] 要预测的 x 值，省略时和 known_x's 相同|[const] TRUE 或省略正常计算截距 b，FALSE 强制 b 为 0",
        "用最小二乘法拟合直线，返回直线上的 y 值。",
        Call::Mixed("rrrv", |calc, a| Val::from(trend(calc, a, false))),
    ),
];

/// More work than this many products is refused, so that nothing hangs: it
/// takes some seconds.
const MOST_WORK: usize = 100_000_000;

/// How the values of one variable lie.
#[derive(Clone, Copy, PartialEq)]
enum Lies {
    /// Down a column, each variable in one of its own.
    Down,
    /// Along a row.
    Along,
    /// All over a range, of which there is only one variable.
    Over,
}

/// The known values: the y's, and the x's of each variable.
struct Known {
    ys: Vec<f64>,
    xs: Vec<Vec<f64>>,
    lies: Lies,
    /// The rows and columns of the y's.
    size: (usize, usize),
}

/// The numbers of an array row by row; anything else in it is `#VALUE!`.
fn all_numbers(array: &Array) -> Res<Vec<f64>> {
    // Places outside the cells in use are empty.
    if array.rest_count() > 0 && !matches!(array.rest(), Value::Number(_)) {
        return Err(array
            .held_values()
            .iter()
            .find_map(|value| match value {
                Value::Error(error) => Some(*error),
                _ => None,
            })
            .unwrap_or(CellError::Value));
    }
    array
        .values()
        .map(|value| match value {
            Value::Number(n) => Ok(*n),
            Value::Error(error) => Err(*error),
            _ => Err(CellError::Value),
        })
        .collect()
}

/// The lines of an array that hold one variable each.
fn variables(array: &Array, numbers: &[f64], lies: Lies) -> Vec<Vec<f64>> {
    let (rows, cols) = (array.rows(), array.cols());
    match lies {
        Lies::Down => (0..cols)
            .map(|c| (0..rows).map(|r| numbers[r * cols + c]).collect())
            .collect(),
        Lies::Along => numbers.chunks(cols).map(<[f64]>::to_vec).collect(),
        Lies::Over => vec![numbers.to_vec()],
    }
}

fn given(args: &[Val], i: usize) -> Option<&Val> {
    args.get(i).filter(|val| !val.is_missing())
}

fn known(calc: &mut Calc, args: &[Val], exponential: bool) -> Res<Known> {
    let y = calc.array(&args[0])?;
    let mut ys = all_numbers(&y)?;
    let size = (y.rows(), y.cols());
    let (lies, xs) = match given(args, 1) {
        None => {
            let xs = (1..=ys.len()).map(|i| i as f64).collect();
            (
                match size {
                    (_, 1) => Lies::Down,
                    (1, _) => Lies::Along,
                    _ => Lies::Over,
                },
                vec![xs],
            )
        }
        Some(x) => {
            let x = calc.array(x)?;
            let numbers = all_numbers(&x)?;
            let lies = match size {
                (rows, 1) if x.rows() == rows => Lies::Down,
                (1, cols) if x.cols() == cols => Lies::Along,
                _ if (x.rows(), x.cols()) == size => Lies::Over,
                _ => return Err(CellError::Ref),
            };
            (lies, variables(&x, &numbers, lies))
        }
    };
    if exponential && ys.iter().any(|y| *y <= 0.0) {
        return Err(CellError::Num);
    }
    if ys.len().saturating_mul(xs.len() * xs.len()) > MOST_WORK {
        return Err(CellError::Num);
    }
    if exponential {
        ys = ys.into_iter().map(libm::log).collect();
    }
    Ok(Known { ys, xs, lies, size })
}

/// A plane fitted to the known values.
struct Fit {
    /// The slope along each variable; 0 for one that adds nothing to the
    /// others.
    slopes: Vec<Dd>,
    intercept: Dd,
    /// The standard errors of these for a standard error of 1 of y.
    slope_errors: Vec<f64>,
    intercept_error: f64,
    /// How many variables are used.
    used: usize,
    /// How many values there are beyond those that fix the plane.
    freedom: usize,
    /// The sums of squares explained and left over.
    explained: f64,
    left: f64,
}

fn sum(values: impl Iterator<Item = Dd>) -> Dd {
    values.fold(Dd::ZERO, |sum, value| sum + value)
}

/// The first of 32 digits that may be wrong for being rounded.
const ROUNDED: f64 = 1e-28;

/// `sum`, but 0 where what is left of the terms is only their rounding.
fn settled(terms: impl Iterator<Item = Dd>) -> Dd {
    let mut size = 0.0;
    let total = sum(terms.inspect(|term| size += term.hi.abs()));
    if total.hi.abs() <= ROUNDED * size {
        Dd::ZERO
    } else {
        total
    }
}

/// Turns a column of numbers into what they differ from their mean by.
fn centred(values: &[f64], constant: bool) -> (Dd, Vec<Dd>) {
    let mean = if constant {
        sum(values.iter().map(|x| Dd::from(*x))) / values.len() as f64
    } else {
        Dd::ZERO
    };
    (mean, values.iter().map(|x| Dd::from(*x) - mean).collect())
}

/// Least squares by a QR decomposition with Householder's reflections, the
/// variables taken in the order Excel takes them (its knowledge base,
/// article 828533): always the one with the most left that those before do
/// not explain. In 32 digits, so that near-alike columns such as the
/// powers of a year still give all digits of the answer.
fn fit(known: &Known, constant: bool) -> Fit {
    let count = known.ys.len();
    let (mean, mut ys) = centred(&known.ys, constant);
    let mut means = Vec::new();
    let mut columns = Vec::new();
    // What of each column could be the rounding of its numbers alone.
    let mut noise = Vec::new();
    for xs in &known.xs {
        let (mean, column) = centred(xs, constant);
        means.push(mean);
        columns.push(column);
        noise.push(4e-30 * xs.iter().map(|x| x * x).sum::<f64>());
    }
    let total = sum(ys.iter().map(|y| *y * *y));
    let mut order: Vec<usize> = Vec::new();
    let mut waiting: Vec<usize> = (0..columns.len()).collect();
    while order.len() < count {
        let row = order.len();
        let rest: Vec<f64> = waiting
            .iter()
            .map(|i| sum(columns[*i][row..].iter().map(|x| *x * *x)).value())
            .collect();
        let most = waiting
            .iter()
            .zip(&rest)
            .filter(|(i, rest)| **rest > noise[**i])
            .map(|(_, rest)| *rest)
            .fold(0.0, f64::max);
        if most <= 0.0 {
            break;
        }
        // Of columns with as much left, the first.
        let Some(next) = rest.iter().position(|rest| *rest >= most * (1.0 - 1e-14)) else {
            break;
        };
        let column = waiting.remove(next);
        let mut mirror = columns[column][row..].to_vec();
        let square = sum(mirror.iter().map(|x| *x * *x));
        let length = root(square);
        let length = if mirror[0].hi > 0.0 { -length } else { length };
        mirror[0] = mirror[0] - length;
        let whole = sum(mirror.iter().map(|x| *x * *x));
        let reflect = |values: &mut [Dd]| {
            let along = sum(mirror.iter().zip(&*values).map(|(m, v)| *m * *v)) * 2.0 / whole;
            for (m, v) in mirror.iter().zip(values) {
                *v = *v - *m * along;
            }
        };
        for i in &waiting {
            reflect(&mut columns[*i][row..]);
        }
        reflect(&mut ys[row..]);
        columns[column][row] = length;
        order.push(column);
    }
    let used = order.len();
    let size = known.ys.iter().fold(0.0, |size, y| y.abs().max(size));
    for y in &mut ys[..used] {
        if y.hi.abs() <= ROUNDED * size {
            *y = Dd::ZERO;
        }
    }
    // `R` times the slopes, in the order taken, is the top of `ys`.
    let corner = |r: usize, c: usize| columns[order[c]][r];
    let mut slopes = vec![Dd::ZERO; columns.len()];
    for r in (0..used).rev() {
        let known = sum((r + 1..used).map(|c| corner(r, c) * slopes[order[c]]));
        slopes[order[r]] = (ys[r] - known) / corner(r, r);
    }
    // The squares of the rows of R's inverse add up to the errors.
    let mut slope_errors = vec![0.0; columns.len()];
    let mut inverse = vec![vec![Dd::ZERO; used]; used];
    for c in 0..used {
        for r in (0..=c).rev() {
            let one = if r == c { Dd::ONE } else { Dd::ZERO };
            let known = sum((r + 1..=c).map(|k| corner(r, k) * inverse[k][c]));
            inverse[r][c] = (one - known) / corner(r, r);
        }
    }
    for r in 0..used {
        slope_errors[order[r]] = sum(inverse[r].iter().map(|x| *x * *x)).value().sqrt();
    }
    let at_zero = sum((0..used).map(|c| {
        let part = sum((0..=c).map(|r| means[order[r]] * inverse[r][c]));
        part * part
    }));
    let mut left = sum(ys[used..].iter().map(|y| *y * *y)).value();
    let freedom = (count - used).saturating_sub(usize::from(constant));
    // Nothing is left but the rounding of the numbers.
    if freedom == 0 || left <= 1e-30 * size * size * count as f64 {
        left = 0.0;
    }
    Fit {
        intercept: settled(
            slopes
                .iter()
                .zip(&means)
                .map(|(slope, mean)| -(*slope * *mean))
                .chain([mean]),
        ),
        slopes,
        slope_errors,
        intercept_error: (at_zero.value() + 1.0 / count as f64).sqrt(),
        used,
        freedom,
        explained: total.value() - left,
        left,
    }
}

fn root(square: Dd) -> Dd {
    let near = Dd::from(square.value().sqrt());
    if near.hi == 0.0 {
        return near;
    }
    // One step of Newton's doubles the digits.
    near + (square - near * near) / (near.hi * 2.0)
}

/// An optional logical argument.
fn truth_or(args: &[Val], i: usize, default: bool) -> Res<bool> {
    match given(args, i) {
        None => Ok(default),
        Some(Val::V(value)) => to_bool(value),
        Some(other) => single(other).map(|n| n != 0.0),
    }
}

/// LINEST and LOGEST.
fn line(calc: &mut Calc, args: &[Val], exponential: bool) -> Res<Array> {
    let constant = truth_or(args, 2, true)?;
    let stats = truth_or(args, 3, false)?;
    let known = known(calc, args, exponential)?;
    let fit = fit(&known, constant);
    let shown = |n: Dd| number(if exponential { n.exp() } else { n.value() });
    // The last variable comes first, and the intercept last.
    let mut first: Vec<Value> = fit.slopes.iter().rev().map(|n| shown(*n)).collect();
    first.push(shown(if constant { fit.intercept } else { Dd::ZERO }));
    let width = first.len();
    if !stats {
        return Array::row(first);
    }
    let error = if fit.freedom > 0 {
        (fit.left / fit.freedom as f64).sqrt()
    } else {
        0.0
    };
    let mut errors: Vec<Value> = fit
        .slope_errors
        .iter()
        .rev()
        .map(|part| number(part * error))
        .collect();
    errors.push(if constant {
        number(fit.intercept_error * error)
    } else {
        CellError::Na.into()
    });
    let total = fit.explained + fit.left;
    let share = if total > 0.0 {
        fit.explained / total
    } else {
        1.0
    };
    let f = if fit.freedom > 0 && fit.used > 0 {
        number(fit.explained / fit.used as f64 / (fit.left / fit.freedom as f64))
    } else {
        CellError::Num.into()
    };
    let pair = |a: Value, b: Value| {
        let mut row = vec![Value::Error(CellError::Na); width];
        row[0] = a;
        row[1] = b;
        row
    };
    Array::from_rows(vec![
        first,
        errors,
        pair(number(share), number(error)),
        pair(f, Value::Number(fit.freedom as f64)),
        pair(number(fit.explained), number(fit.left)),
    ])
}

/// TREND and GROWTH.
fn trend(calc: &mut Calc, args: &[Val], exponential: bool) -> Res<Array> {
    let constant = truth_or(args, 3, true)?;
    let known = known(calc, args, exponential)?;
    // Where to find the y's: the size of the answer, and the x's.
    let (size, new) = match given(args, 2) {
        None => (known.size, known.xs.clone()),
        Some(new) => {
            let new = calc.array(new)?;
            let numbers = all_numbers(&new)?;
            let count = known.xs.len();
            if count == 1 {
                (
                    (new.rows(), new.cols()),
                    variables(&new, &numbers, Lies::Over),
                )
            } else if known.lies == Lies::Down && new.cols() == count {
                ((new.rows(), 1), variables(&new, &numbers, Lies::Down))
            } else if known.lies == Lies::Along && new.rows() == count {
                ((1, new.cols()), variables(&new, &numbers, Lies::Along))
            } else {
                return Err(CellError::Ref);
            }
        }
    };
    let fit = fit(&known, constant);
    let start = if constant { fit.intercept } else { Dd::ZERO };
    Array::build(size.0, size.1, |r, c| {
        let at = r * size.1 + c;
        let parts = fit.slopes.iter().zip(&new);
        let y = settled(parts.map(|(slope, xs)| *slope * xs[at]).chain([start]));
        number(if exponential { y.exp() } else { y.value() })
    })
}
