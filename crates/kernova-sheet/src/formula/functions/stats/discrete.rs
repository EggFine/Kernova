//! 统计: the distributions of counts, and counts of arrangements.

use super::super::special::{
    Dd, Draw, binomial_between, binomial_inverse, binomial_tails, binomial_weight, gamma_tails,
    hypergeometric_tail, hypergeometric_weight, negative_binomial_tail, negative_binomial_weight,
    poisson_weight,
};
use super::super::{Args, Call, Category::*, Func, NEW, func};
use crate::formula::value::Res;
use crate::{CellError, Value};

pub(in crate::formula::functions) const FUNCS: &[Func] = &[
    func(
        "BINOM.DIST",
        Statistical,
        "number_s 成功次数，小数部分截去|trials 试验次数，小数部分截去|probability_s 每次成功的概率|cumulative TRUE 返回至多成功这么多次的概率，FALSE 返回恰好这么多次的概率",
        "返回二项分布的概率。",
        Call::Each(binomial),
    )
    .with(NEW),
    func(
        "BINOM.DIST.RANGE",
        Statistical,
        "trials 试验次数，小数部分截去|probability_s 每次成功的概率|number_s 成功次数|[number_s2] 给出时，计算成功次数在 number_s 到它之间的概率",
        "返回二项分布中，成功次数恰好是某个数或落在某个范围的概率。",
        Call::Each(|a| {
            let (n, p, from) = (a.int(0)?, a.num(1)?, a.int(2)?);
            let to = a.int_or(3, from)?;
            within(n >= 0.0 && chance(p) && from >= 0.0 && from <= to && to <= n)?;
            Ok(binomial_between(from, to, n, p).into())
        }),
    )
    .with(NEW),
    func(
        "BINOM.INV",
        Statistical,
        "trials 试验次数，小数部分截去|probability_s 每次成功的概率|alpha 临界值，在 0 和 1 之间",
        "返回使二项分布累积概率达到临界值的最小成功次数。",
        Call::Each(binomial_inv),
    )
    .with(NEW),
    func(
        "HYPGEOM.DIST",
        Statistical,
        "sample_s 样本中的成功次数|number_sample 样本大小|population_s 总体中的成功次数|number_pop 总体大小|cumulative TRUE 返回至多这么多次的概率，FALSE 返回恰好这么多次的概率",
        "返回超几何分布的概率：从有限的总体中不放回地抽样，抽到给定次数成功的概率。",
        Call::Each(|a| {
            let (k, draw) = hypergeometric(a)?;
            Ok(if a.truth(4)? {
                hypergeometric_tail(k, draw)
            } else {
                hypergeometric_weight(k, draw)
            }
            .into())
        }),
    )
    .with(NEW),
    func(
        "NEGBINOM.DIST",
        Statistical,
        "number_f 失败次数，小数部分截去|number_s 要达到的成功次数，小数部分截去|probability_s 每次成功的概率|cumulative TRUE 返回至多失败这么多次的概率，FALSE 返回恰好这么多次的概率",
        "返回负二项分布的概率：达到给定成功次数之前，失败给定次数的概率。",
        Call::Each(|a| {
            let (failures, successes, p) = negative_binomial(a)?;
            Ok(if a.truth(3)? {
                negative_binomial_tail(failures, successes, p)
            } else {
                negative_binomial_weight(failures, successes, p)
            }
            .into())
        }),
    )
    .with(NEW),
    func(
        "PERMUT",
        Statistical,
        "number 对象总数，小数部分截去|number_chosen 每个排列中的对象个数，小数部分截去",
        "返回从若干对象中取出几个，有多少种排列。",
        Call::Each(|a| {
            let (n, k) = (a.int(0)?, a.int(1)?);
            within(n > 0.0 && k >= 0.0 && k <= n)?;
            let mut product = 1.0;
            let mut left = k;
            // Past the biggest number the answer is #NUM! whatever follows.
            while left > 0.0 && product < f64::MAX {
                product *= n - k + left;
                left -= 1.0;
            }
            Ok(product.into())
        }),
    ),
    func(
        "PERMUTATIONA",
        Statistical,
        "number 对象总数，小数部分截去|number_chosen 每个排列中的对象个数，小数部分截去",
        "返回可以重复取用对象时，有多少种排列。",
        Call::Each(|a| {
            let (n, k) = (a.int(0)?, a.int(1)?);
            within(n >= 0.0 && k >= 0.0)?;
            Ok(libm::pow(n, k).into())
        }),
    )
    .with(NEW),
    func(
        "POISSON.DIST",
        Statistical,
        "x 事件次数，小数部分截去|mean 平均次数|cumulative TRUE 返回至多发生这么多次的概率，FALSE 返回恰好这么多次的概率",
        "返回泊松分布的概率。",
        Call::Each(poisson),
    )
    .with(NEW),
];

/// `#NUM!` unless something holds of the arguments.
fn within(holds: bool) -> Res<()> {
    if holds { Ok(()) } else { Err(CellError::Num) }
}

fn chance(p: f64) -> bool {
    (0.0..=1.0).contains(&p)
}

pub(in crate::formula::functions) fn binomial(a: &Args) -> Res<Value> {
    let (k, n, p, cumulative) = (a.int(0)?, a.int(1)?, a.num(2)?, a.truth(3)?);
    within(k >= 0.0 && k <= n && chance(p))?;
    Ok(if cumulative {
        binomial_tails(k, n, p).lower
    } else {
        binomial_weight(k, n, p)
    }
    .into())
}

pub(in crate::formula::functions) fn binomial_inv(a: &Args) -> Res<Value> {
    let (n, p, alpha) = (a.int(0)?, a.num(1)?, a.num(2)?);
    within(n >= 0.0 && chance(p) && alpha > 0.0 && alpha < 1.0)?;
    Ok(binomial_inverse(n, p, alpha).into())
}

/// The arguments of HYPGEOM.DIST but for the last.
pub(in crate::formula::functions) fn hypergeometric(a: &Args) -> Res<(f64, Draw)> {
    let k = a.int(0)?;
    let draw = Draw {
        sample: a.int(1)?,
        successes: a.int(2)?,
        population: a.int(3)?,
    };
    let (sample, successes) = (draw.sample, draw.successes);
    within(sample > 0.0 && sample <= draw.population)?;
    within(successes > 0.0 && successes <= draw.population)?;
    within(k >= 0.0 && k <= sample && k <= successes)?;
    within(k >= sample - (draw.population - successes))?;
    Ok((k, draw))
}

/// The arguments of NEGBINOM.DIST but for the last.
pub(in crate::formula::functions) fn negative_binomial(a: &Args) -> Res<(f64, f64, f64)> {
    let (failures, successes, p) = (a.int(0)?, a.int(1)?, a.num(2)?);
    within(failures >= 0.0 && successes >= 1.0 && chance(p))?;
    Ok((failures, successes, p))
}

pub(in crate::formula::functions) fn poisson(a: &Args) -> Res<Value> {
    let (k, mean, cumulative) = (a.int(0)?, a.num(1)?, a.truth(2)?);
    within(k >= 0.0 && mean >= 0.0)?;
    let mean = Dd::from(mean);
    Ok(if cumulative {
        gamma_tails(k + 1.0, mean).upper
    } else {
        poisson_weight(k, mean)
    }
    .into())
}
