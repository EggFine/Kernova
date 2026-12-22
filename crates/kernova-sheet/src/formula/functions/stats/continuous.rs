//! 统计: the continuous distributions, their inverses and the functions
//! they are made of.

use super::super::special::{
    Dd, Tails, beta_growth, beta_inverse, beta_tails, gamma_inverse, gamma_tails, normal_density,
    normal_from_middle, normal_inverse, normal_tails, poisson_weight, student_peak,
};
use super::super::{Args, Call, Category::*, Func, NEW, func};
use crate::formula::value::Res;
use crate::{CellError, Value};

pub(in crate::formula::functions) const FUNCS: &[Func] = &[
    func(
        "BETA.DIST",
        Statistical,
        "x 要计算的值，在 A 和 B 之间|alpha 分布参数 α，大于 0|beta 分布参数 β，大于 0|cumulative TRUE 返回累积概率，FALSE 返回概率密度|[A] 下界，省略为 0|[B] 上界，省略为 1",
        "返回 Beta 分布的累积概率或概率密度。",
        Call::Each(|a| {
            let [x, alpha, beta] = [a.num(0)?, a.num(1)?, a.num(2)?];
            let part = if a.truth(3)? { Part::Lower } else { Part::Density };
            beta_dist(x, alpha, beta, part, a.num_or(4, 0.0)?, a.num_or(5, 1.0)?)
        }),
    )
    .with(NEW),
    func(
        "BETA.INV",
        Statistical,
        "probability 累积概率，在 0 和 1 之间|alpha 分布参数 α，大于 0|beta 分布参数 β，大于 0|[A] 下界，省略为 0|[B] 上界，省略为 1",
        "返回 Beta 累积分布的反函数值：累积概率等于给定概率的那个值。",
        Call::Each(beta_inv),
    )
    .with(NEW),
    func(
        "CHISQ.DIST",
        Statistical,
        "x 要计算的值，不能是负数|deg_freedom 自由度，1 到 10^10，小数部分截去|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回卡方分布的左尾累积概率或概率密度。",
        Call::Each(|a| {
            let (x, freedom) = (a.num(0)?, a.int(1)?);
            let part = if a.truth(2)? { Part::Lower } else { Part::Density };
            chi_squared(x, freedom, part)
        }),
    )
    .with(NEW),
    func(
        "CHISQ.DIST.RT",
        Statistical,
        "x 要计算的值，不能是负数|deg_freedom 自由度，1 到 10^10，小数部分截去",
        "返回卡方分布的右尾概率。",
        Call::Each(chi_squared_upper),
    )
    .with(NEW),
    func(
        "CHISQ.INV",
        Statistical,
        "probability 左尾概率，在 0 和 1 之间|deg_freedom 自由度，1 到 10^10，小数部分截去",
        "返回卡方分布左尾概率的反函数值。",
        Call::Each(|a| chi_squared_inverse(from_lower(a.num(0)?), a.int(1)?)),
    )
    .with(NEW),
    func(
        "CHISQ.INV.RT",
        Statistical,
        "probability 右尾概率，在 0 和 1 之间|deg_freedom 自由度，1 到 10^10，小数部分截去",
        "返回卡方分布右尾概率的反函数值。",
        Call::Each(chi_squared_inverse_upper),
    )
    .with(NEW),
    func(
        "EXPON.DIST",
        Statistical,
        "x 要计算的值，不能是负数|lambda 分布参数 λ，大于 0，是平均值的倒数|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回指数分布的累积概率或概率密度。",
        Call::Each(exponential),
    )
    .with(NEW),
    func(
        "F.DIST",
        Statistical,
        "x 要计算的值，不能是负数|deg_freedom1 分子自由度，小数部分截去|deg_freedom2 分母自由度，小数部分截去|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回 F 分布的左尾累积概率或概率密度。",
        Call::Each(|a| {
            let (x, first, second) = (a.num(0)?, a.int(1)?, a.int(2)?);
            let part = if a.truth(3)? { Part::Lower } else { Part::Density };
            fisher(x, first, second, part)
        }),
    )
    .with(NEW),
    func(
        "F.DIST.RT",
        Statistical,
        "x 要计算的值，不能是负数|deg_freedom1 分子自由度，小数部分截去|deg_freedom2 分母自由度，小数部分截去",
        "返回 F 分布的右尾概率。",
        Call::Each(fisher_upper),
    )
    .with(NEW),
    func(
        "F.INV",
        Statistical,
        "probability 左尾概率，在 0 和 1 之间|deg_freedom1 分子自由度，小数部分截去|deg_freedom2 分母自由度，小数部分截去",
        "返回 F 分布左尾概率的反函数值。",
        Call::Each(|a| fisher_inverse(from_lower(a.num(0)?), a.int(1)?, a.int(2)?)),
    )
    .with(NEW),
    func(
        "F.INV.RT",
        Statistical,
        "probability 右尾概率，在 0 和 1 之间|deg_freedom1 分子自由度，小数部分截去|deg_freedom2 分母自由度，小数部分截去",
        "返回 F 分布右尾概率的反函数值。",
        Call::Each(fisher_inverse_upper),
    )
    .with(NEW),
    func(
        "FISHER",
        Statistical,
        "x 要变换的数，在 -1 和 1 之间",
        "返回费希尔变换值，用来检验相关系数。",
        Call::Each(|a| {
            let x = a.num(0)?;
            within(x.abs() < 1.0)?;
            Ok(libm::atanh(x).into())
        }),
    ),
    func(
        "FISHERINV",
        Statistical,
        "y 要做反变换的数",
        "返回费希尔变换的反函数值。",
        Call::Each(|a| Ok(libm::tanh(a.num(0)?).into())),
    ),
    func(
        "GAMMA",
        Statistical,
        "number 任意数，0 和负整数除外",
        "返回伽玛函数值，对正整数 n 就是 n-1 的阶乘。",
        Call::Each(|a| {
            let x = a.num(0)?;
            within(x > 0.0 || x != x.trunc())?;
            Ok(libm::tgamma(x).into())
        }),
    )
    .with(NEW),
    func(
        "GAMMA.DIST",
        Statistical,
        "x 要计算的值，不能是负数|alpha 形状参数 α，大于 0|beta 尺度参数 β，大于 0，为 1 时是标准伽玛分布|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回伽玛分布的累积概率或概率密度。",
        Call::Each(gamma_dist),
    )
    .with(NEW),
    func(
        "GAMMA.INV",
        Statistical,
        "probability 累积概率，在 0 和 1 之间|alpha 形状参数 α，大于 0|beta 尺度参数 β，大于 0",
        "返回伽玛累积分布的反函数值。",
        Call::Each(gamma_inv),
    )
    .with(NEW),
    func(
        "GAMMALN",
        Statistical,
        "x 正数",
        "返回伽玛函数的自然对数。",
        Call::Each(gamma_ln),
    ),
    func(
        "GAMMALN.PRECISE",
        Statistical,
        "x 正数",
        "返回伽玛函数的自然对数，和 GAMMALN 相同。",
        Call::Each(gamma_ln),
    )
    .with(NEW),
    func(
        "GAUSS",
        Statistical,
        "z 任意数",
        "返回标准正态分布中，落在平均值和平均值加 z 个标准偏差之间的概率。",
        Call::Each(|a| Ok(normal_from_middle(a.num(0)?).into())),
    )
    .with(NEW),
    func(
        "LOGNORM.DIST",
        Statistical,
        "x 要计算的值，大于 0|mean ln(x) 的平均值|standard_dev ln(x) 的标准偏差，大于 0|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回对数正态分布的累积概率或概率密度。",
        Call::Each(|a| {
            let [x, mean, deviation] = [a.num(0)?, a.num(1)?, a.num(2)?];
            log_normal(x, mean, deviation, a.truth(3)?)
        }),
    )
    .with(NEW),
    func(
        "LOGNORM.INV",
        Statistical,
        "probability 累积概率，在 0 和 1 之间|mean ln(x) 的平均值|standard_dev ln(x) 的标准偏差，大于 0",
        "返回对数正态累积分布的反函数值。",
        Call::Each(log_normal_inv),
    )
    .with(NEW),
    func(
        "NORM.DIST",
        Statistical,
        "x 要计算的值|mean 平均值|standard_dev 标准偏差，大于 0|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回正态分布的累积概率或概率密度。",
        Call::Each(normal),
    )
    .with(NEW),
    func(
        "NORM.INV",
        Statistical,
        "probability 累积概率，在 0 和 1 之间|mean 平均值|standard_dev 标准偏差，大于 0",
        "返回正态累积分布的反函数值。",
        Call::Each(normal_inv),
    )
    .with(NEW),
    func(
        "NORM.S.DIST",
        Statistical,
        "z 要计算的值|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回标准正态分布（平均值为 0，标准偏差为 1）的累积概率或概率密度。",
        Call::Each(|a| {
            if a.truth(1)? {
                standard_normal(a)
            } else {
                Ok(normal_density(Dd::from(a.num(0)?)).into())
            }
        }),
    )
    .with(NEW),
    func(
        "NORM.S.INV",
        Statistical,
        "probability 累积概率，在 0 和 1 之间",
        "返回标准正态累积分布的反函数值。",
        Call::Each(standard_normal_inv),
    )
    .with(NEW),
    func(
        "PHI",
        Statistical,
        "x 任意数",
        "返回标准正态分布的概率密度。",
        Call::Each(|a| Ok(normal_density(Dd::from(a.num(0)?)).into())),
    )
    .with(NEW),
    func(
        "STANDARDIZE",
        Statistical,
        "x 要标准化的值|mean 平均值|standard_dev 标准偏差，大于 0",
        "返回一个值离平均值有几个标准偏差。",
        Call::Each(|a| {
            let [x, mean, deviation] = [a.num(0)?, a.num(1)?, a.num(2)?];
            within(deviation > 0.0)?;
            Ok(((x - mean) / deviation).into())
        }),
    ),
    func(
        "T.DIST",
        Statistical,
        "x 要计算的值|deg_freedom 自由度，小数部分截去|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回学生 t 分布的左尾累积概率或概率密度。",
        Call::Each(|a| {
            let (x, freedom) = (a.num(0)?, a.int(1)?);
            let cumulative = a.truth(2)?;
            degrees(freedom)?;
            Ok(if cumulative {
                student(x, freedom).lower
            } else {
                student_density(x, freedom)
            }
            .into())
        }),
    )
    .with(NEW),
    func(
        "T.DIST.2T",
        Statistical,
        "x 要计算的值，不能是负数|deg_freedom 自由度，小数部分截去",
        "返回学生 t 分布的双尾概率。",
        Call::Each(|a| student_beyond(a.num(0)?, a.int(1)?, 2.0)),
    )
    .with(NEW),
    func(
        "T.DIST.RT",
        Statistical,
        "x 要计算的值|deg_freedom 自由度，小数部分截去",
        "返回学生 t 分布的右尾概率。",
        Call::Each(|a| {
            let (x, freedom) = (a.num(0)?, a.int(1)?);
            degrees(freedom)?;
            Ok(student(x, freedom).upper.into())
        }),
    )
    .with(NEW),
    func(
        "T.INV",
        Statistical,
        "probability 左尾概率，在 0 和 1 之间|deg_freedom 自由度，小数部分截去",
        "返回学生 t 分布左尾概率的反函数值。",
        Call::Each(|a| {
            let (p, freedom) = (a.num(0)?, a.int(1)?);
            within(p > 0.0 && p < 1.0)?;
            degrees(freedom)?;
            Ok(if p <= 0.5 {
                -student_inverse(from_lower(2.0 * p), freedom)
            } else {
                student_inverse(from_lower(2.0 * (1.0 - p)), freedom)
            }
            .into())
        }),
    )
    .with(NEW),
    func(
        "T.INV.2T",
        Statistical,
        "probability 双尾概率，在 0 和 1 之间|deg_freedom 自由度，小数部分截去",
        "返回学生 t 分布双尾概率的反函数值。",
        Call::Each(student_inv_both),
    )
    .with(NEW),
    func(
        "WEIBULL.DIST",
        Statistical,
        "x 要计算的值，不能是负数|alpha 形状参数 α，大于 0|beta 尺度参数 β，大于 0|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回韦伯分布的累积概率或概率密度。",
        Call::Each(weibull),
    )
    .with(NEW),
];

/// The most degrees of freedom Excel takes.
const MOST_FREEDOM: f64 = 1e10;

/// Which of a distribution's values is asked for.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::formula::functions) enum Part {
    Density,
    Lower,
    Upper,
}

impl Part {
    /// The tail, or the density where that is asked for.
    fn of(self, tails: impl FnOnce() -> Tails, density: impl FnOnce() -> f64) -> f64 {
        match self {
            Part::Density => density(),
            Part::Lower => tails().lower,
            Part::Upper => tails().upper,
        }
    }
}

/// `#NUM!` unless something holds of the arguments.
fn within(holds: bool) -> Res<()> {
    if holds { Ok(()) } else { Err(CellError::Num) }
}

fn degrees(freedom: f64) -> Res<()> {
    within((1.0..=MOST_FREEDOM).contains(&freedom))
}

fn from_lower(lower: f64) -> Tails {
    Tails {
        lower,
        upper: 1.0 - lower,
    }
}

fn from_upper(upper: f64) -> Tails {
    Tails {
        lower: 1.0 - upper,
        upper,
    }
}

/// `#NUM!` unless both parts are chances.
fn chances(parts: Tails) -> Res<()> {
    within(parts.lower >= 0.0 && parts.upper >= 0.0)
}

/// The density at 0 of a distribution that starts there as `x^(shape - 1)`:
/// `at_one` where that is constant, and `#NUM!` where it has no end.
fn at_start(shape: f64, at_one: f64) -> Res<f64> {
    match shape {
        _ if shape < 1.0 => Err(CellError::Num),
        1.0 => Ok(at_one),
        _ => Ok(0.0),
    }
}

pub(in crate::formula::functions) fn beta_dist(
    x: f64,
    alpha: f64,
    beta: f64,
    part: Part,
    from: f64,
    to: f64,
) -> Res<Value> {
    within(alpha > 0.0 && beta > 0.0 && from < to && (from..=to).contains(&x))?;
    let width = Dd::sum(to, -from);
    let (above, below) = (Dd::sum(x, -from) / width, Dd::sum(to, -x) / width);
    if part == Part::Density {
        let width = width.value();
        if x == from {
            return Ok((at_start(alpha, beta)? / width).into());
        }
        if x == to {
            return Ok((at_start(beta, alpha)? / width).into());
        }
        let growth = beta_growth(alpha, beta, above, below);
        return Ok((growth / above.value() / below.value() / width).into());
    }
    Ok(beta_tails(alpha, beta, above, below).lower.into())
}

pub(in crate::formula::functions) fn beta_inv(a: &Args) -> Res<Value> {
    let [p, alpha, beta] = [a.num(0)?, a.num(1)?, a.num(2)?];
    let (from, to) = (a.num_or(3, 0.0)?, a.num_or(4, 1.0)?);
    within(p > 0.0 && p <= 1.0 && alpha > 0.0 && beta > 0.0 && from < to)?;
    let odds = beta_inverse(alpha, beta, from_lower(p));
    // Counted from the nearer end.
    Ok(if odds <= 1.0 {
        from + (to - from) * (odds / (1.0 + odds))
    } else {
        to - (to - from) / (1.0 + odds)
    }
    .into())
}

fn chi_squared(x: f64, freedom: f64, part: Part) -> Res<Value> {
    within(x >= 0.0)?;
    degrees(freedom)?;
    gamma_part(x, freedom / 2.0, 2.0, part).map(Value::Number)
}

pub(in crate::formula::functions) fn chi_squared_upper(a: &Args) -> Res<Value> {
    chi_squared(a.num(0)?, a.int(1)?, Part::Upper)
}

fn chi_squared_inverse(parts: Tails, freedom: f64) -> Res<Value> {
    chances(parts)?;
    degrees(freedom)?;
    Ok((2.0 * gamma_inverse(freedom / 2.0, parts)).into())
}

pub(in crate::formula::functions) fn chi_squared_inverse_upper(a: &Args) -> Res<Value> {
    chi_squared_inverse(from_upper(a.num(0)?), a.int(1)?)
}

pub(in crate::formula::functions) fn exponential(a: &Args) -> Res<Value> {
    let (x, lambda, cumulative) = (a.num(0)?, a.num(1)?, a.truth(2)?);
    within(x >= 0.0 && lambda > 0.0)?;
    let power = -Dd::product(lambda, x);
    Ok(if cumulative {
        -libm::expm1(power.value())
    } else {
        lambda * power.exp()
    }
    .into())
}

/// The F distribution, by the share that the first sum of squares has of
/// both together, which is beta distributed.
pub(super) fn fisher(x: f64, first: f64, second: f64, part: Part) -> Res<Value> {
    within(x >= 0.0)?;
    degrees(first)?;
    degrees(second)?;
    if x == 0.0 && part == Part::Density {
        return at_start(first / 2.0, 1.0).map(Value::Number);
    }
    // Both made smaller where the first could be too big a number.
    let scale = if x > 1e200 { 1e-100 } else { 1.0 };
    let one = Dd::product(first, x * scale);
    let other = Dd::product(second, scale);
    let both = one + other;
    let (share, rest) = (one / both, other / both);
    let (a, b) = (first / 2.0, second / 2.0);
    Ok(part
        .of(
            || beta_tails(a, b, share, rest),
            || beta_growth(a, b, share, rest) / x,
        )
        .into())
}

pub(in crate::formula::functions) fn fisher_upper(a: &Args) -> Res<Value> {
    fisher(a.num(0)?, a.int(1)?, a.int(2)?, Part::Upper)
}

fn fisher_inverse(parts: Tails, first: f64, second: f64) -> Res<Value> {
    chances(parts)?;
    degrees(first)?;
    degrees(second)?;
    Ok((beta_inverse(first / 2.0, second / 2.0, parts) * second / first).into())
}

pub(in crate::formula::functions) fn fisher_inverse_upper(a: &Args) -> Res<Value> {
    fisher_inverse(from_upper(a.num(0)?), a.int(1)?, a.int(2)?)
}

/// The gamma distribution of a shape and a scale, for an `x` not below 0.
fn gamma_part(x: f64, shape: f64, scale: f64, part: Part) -> Res<f64> {
    if x == 0.0 && part == Part::Density {
        return Ok(at_start(shape, 1.0)? / scale);
    }
    let scaled = Dd::ratio(x, scale);
    Ok(part.of(
        || gamma_tails(shape, scaled),
        || poisson_weight(shape, scaled) * shape / x,
    ))
}

pub(in crate::formula::functions) fn gamma_dist(a: &Args) -> Res<Value> {
    let [x, shape, scale] = [a.num(0)?, a.num(1)?, a.num(2)?];
    let part = if a.truth(3)? {
        Part::Lower
    } else {
        Part::Density
    };
    within(x >= 0.0 && shape > 0.0 && scale > 0.0)?;
    gamma_part(x, shape, scale, part).map(Value::Number)
}

pub(in crate::formula::functions) fn gamma_inv(a: &Args) -> Res<Value> {
    let [p, shape, scale] = [a.num(0)?, a.num(1)?, a.num(2)?];
    chances(from_lower(p))?;
    within(shape > 0.0 && scale > 0.0)?;
    Ok((scale * gamma_inverse(shape, from_lower(p))).into())
}

fn gamma_ln(a: &Args) -> Res<Value> {
    let x = a.num(0)?;
    within(x > 0.0)?;
    Ok(libm::lgamma(x).into())
}

pub(in crate::formula::functions) fn log_normal(
    x: f64,
    mean: f64,
    deviation: f64,
    cumulative: bool,
) -> Res<Value> {
    within(x > 0.0 && deviation > 0.0)?;
    let z = (Dd::from(x).ln() - mean) / deviation;
    Ok(if cumulative {
        normal_tails(z).lower
    } else {
        normal_density(z) / x / deviation
    }
    .into())
}

pub(in crate::formula::functions) fn log_normal_inv(a: &Args) -> Res<Value> {
    let [p, mean, deviation] = [a.num(0)?, a.num(1)?, a.num(2)?];
    within(p > 0.0 && p < 1.0 && deviation > 0.0)?;
    let z = normal_inverse(from_lower(p));
    Ok((Dd::product(z, deviation) + mean).exp().into())
}

pub(in crate::formula::functions) fn normal(a: &Args) -> Res<Value> {
    let [x, mean, deviation] = [a.num(0)?, a.num(1)?, a.num(2)?];
    let cumulative = a.truth(3)?;
    within(deviation > 0.0)?;
    let z = Dd::sum(x, -mean) / deviation;
    Ok(if cumulative {
        normal_tails(z).lower
    } else {
        normal_density(z) / deviation
    }
    .into())
}

pub(in crate::formula::functions) fn normal_inv(a: &Args) -> Res<Value> {
    let [p, mean, deviation] = [a.num(0)?, a.num(1)?, a.num(2)?];
    within(p > 0.0 && p < 1.0 && deviation > 0.0)?;
    Ok((mean + deviation * normal_inverse(from_lower(p))).into())
}

pub(in crate::formula::functions) fn standard_normal(a: &Args) -> Res<Value> {
    Ok(normal_tails(Dd::from(a.num(0)?)).lower.into())
}

pub(in crate::formula::functions) fn standard_normal_inv(a: &Args) -> Res<Value> {
    let p = a.num(0)?;
    within(p > 0.0 && p < 1.0)?;
    Ok(normal_inverse(from_lower(p)).into())
}

/// The parts of the t distribution below and above `x`.
pub(super) fn student(x: f64, freedom: f64) -> Tails {
    // The square of `x`, as a part of itself and the freedom, is beta
    // distributed.
    let square = Dd::product(x, x);
    let (outer, inner) = if x.abs() < 1e150 {
        let both = square + freedom;
        let tails = beta_tails(freedom / 2.0, 0.5, Dd::from(freedom) / both, square / both);
        (tails.lower / 2.0, tails.upper / 2.0)
    } else {
        // So far out only the density's last power of `x` is left.
        let power =
            Dd::from(freedom).ln() * ((freedom + 1.0) / 2.0) - Dd::from(x.abs()).ln() * freedom;
        (student_peak(freedom) / freedom * power.exp(), 0.5)
    };
    let tails = Tails {
        lower: outer,
        upper: 0.5 + inner,
    };
    if x < 0.0 {
        tails
    } else {
        Tails {
            lower: tails.upper,
            upper: tails.lower,
        }
    }
}

fn student_density(x: f64, freedom: f64) -> f64 {
    let square = Dd::product(x, x);
    if !square.hi.is_finite() {
        return 0.0;
    }
    let fall = (square / freedom + 1.0).ln() * (-(freedom + 1.0) / 2.0);
    student_peak(freedom) * fall.exp()
}

/// The chance of `x` or more, on one side or on both.
pub(in crate::formula::functions) fn student_beyond(
    x: f64,
    freedom: f64,
    sides: f64,
) -> Res<Value> {
    within(x >= 0.0)?;
    degrees(freedom)?;
    Ok((sides * student(x, freedom).upper).into())
}

/// The number that a t distributed one is beyond, on either side, with the
/// chance `parts.lower`.
pub(super) fn student_inverse(parts: Tails, freedom: f64) -> f64 {
    (freedom / beta_inverse(freedom / 2.0, 0.5, parts)).sqrt()
}

pub(in crate::formula::functions) fn student_inv_both(a: &Args) -> Res<Value> {
    let (p, freedom) = (a.num(0)?, a.int(1)?);
    within(p > 0.0 && p <= 1.0)?;
    degrees(freedom)?;
    Ok(student_inverse(from_lower(p), freedom).into())
}

pub(in crate::formula::functions) fn weibull(a: &Args) -> Res<Value> {
    let [x, shape, scale] = [a.num(0)?, a.num(1)?, a.num(2)?];
    let cumulative = a.truth(3)?;
    within(x >= 0.0 && shape > 0.0 && scale > 0.0)?;
    if x == 0.0 && !cumulative {
        return Ok((at_start(shape, 1.0)? / scale).into());
    }
    let power = libm::pow(x / scale, shape);
    Ok(if cumulative {
        -libm::expm1(-power)
    } else {
        shape / x * power * libm::exp(-power)
    }
    .into())
}
