//! 统计: numbers by their order, and how often they occur.

use super::super::{Call, Category::*, Func, NEW, func};
use super::{of_numbers, single};
use crate::CellError;
use crate::Value;
use crate::format::round15;
use crate::formula::again::InOrder;
use crate::formula::eval::Calc;
use crate::formula::value::{Array, Res, Val, number};
use std::collections::HashMap;
use std::sync::Arc;

pub(in crate::formula::functions) const FUNCS: &[Func] = &[
    func(
        "FREQUENCY",
        Statistical,
        "data_array 要统计的数据|bins_array 各区间的上限",
        "统计数据落在各个区间里的个数，返回一列，比区间多一个：最后一个是超过所有上限的个数。",
        Call::Mixed("r", |calc, a| Val::from(frequency(calc, a))),
    ),
    func(
        "LARGE",
        Statistical,
        "array 数据区域|k 第几大，1 是最大的",
        "返回数据中第 k 大的值。",
        Call::Mixed("rv", |calc, a| {
            picked(calc, a, |sorted, k| {
                // A place between two is the next smaller one's.
                Ok(sorted[sorted.len() - place(k.ceil(), sorted)?])
            })
        }),
    ),
    func(
        "MEDIAN",
        Statistical,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "返回一组数的中位数，即从小到大排在正中间的数。",
        Call::Mixed("r", |calc, a| {
            of_numbers(calc, a, |numbers| {
                let sorted = sorted(numbers)?;
                let half = sorted.len() / 2;
                Ok(if sorted.len() % 2 == 1 {
                    sorted[half]
                } else {
                    sorted[half - 1].midpoint(sorted[half])
                })
            })
        }),
    ),
    func(
        "MODE.MULT",
        Statistical,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "返回一组数中出现次数最多的数，有好几个时全部返回，排成一列。",
        Call::Mixed("r", |calc, a| {
            Val::from(
                calc.numbers(a)
                    .and_then(|numbers| modes(&numbers))
                    .and_then(|modes| Array::column(modes.into_iter().map(Value::Number).collect())),
            )
        }),
    )
    .with(NEW),
    func(
        "MODE.SNGL",
        Statistical,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "返回一组数中出现次数最多的数，有好几个时返回最先出现的。",
        Call::Mixed("r", |calc, a| of_numbers(calc, a, mode)),
    )
    .with(NEW),
    func(
        "PERCENTILE.EXC",
        Statistical,
        "array 数据区域|k 百分位，在 0 和 1 之间，不包括 0 和 1",
        "返回数据的第 k 个百分位值，两端不算在内。",
        Call::Mixed("rv", |calc, a| picked(calc, a, percentile_exc)),
    )
    .with(NEW),
    func(
        "PERCENTILE.INC",
        Statistical,
        "array 数据区域|k 百分位，从 0 到 1",
        "返回数据的第 k 个百分位值，0 是最小值，1 是最大值。",
        Call::Mixed("rv", |calc, a| picked(calc, a, percentile)),
    )
    .with(NEW),
    func(
        "PERCENTRANK.EXC",
        Statistical,
        "array 数据区域|x 要看排在哪里的值|[significance] 结果保留几位小数，省略为 3，多余的直接截去",
        "返回一个值在数据中的百分比排位，两端不算在内。",
        Call::Mixed("rv", |calc, a| {
            Val::from(ranked(calc, a, |at, count| (at + 1.0) / (count + 1.0)))
        }),
    )
    .with(NEW),
    func(
        "PERCENTRANK.INC",
        Statistical,
        "array 数据区域|x 要看排在哪里的值|[significance] 结果保留几位小数，省略为 3，多余的直接截去",
        "返回一个值在数据中的百分比排位，最小值是 0，最大值是 1。",
        Call::Mixed("rv", percent_rank),
    )
    .with(NEW),
    func(
        "PROB",
        Statistical,
        "x_range 各个取值|prob_range 每个取值的概率，合计必须是 1|lower_limit 下限|[upper_limit] 上限，省略时只算恰好等于下限的概率",
        "返回取值落在两个界限之间的概率。",
        Call::Mixed("rrv", |calc, a| Val::from(probability(calc, a).map(number))),
    ),
    func(
        "QUARTILE.EXC",
        Statistical,
        "array 数据区域|quart 第几个四分位：1、2 或 3",
        "返回数据的四分位数，两端不算在内。",
        Call::Mixed("rv", |calc, a| {
            picked(calc, a, |sorted, quart| {
                percentile_exc(sorted, quart.trunc() / 4.0)
            })
        }),
    )
    .with(NEW),
    func(
        "QUARTILE.INC",
        Statistical,
        "array 数据区域|quart 第几个四分位：0 最小值，1 到 3 四分位，4 最大值",
        "返回数据的四分位数。",
        Call::Mixed("rv", quartile),
    )
    .with(NEW),
    func(
        "RANK.AVG",
        Statistical,
        "number 要排名的数|ref 一组数所在的区域|[order] 0 或省略从大到小排，其他数从小到大排",
        "返回一个数在一组数中的排名，并列时取平均名次。",
        Call::Mixed("vrv", |calc, a| {
            Val::from(rank(calc, a).map(|(before, same)| {
                Value::Number(before as f64 + (same as f64 + 1.0) / 2.0)
            }))
        }),
    )
    .with(NEW),
    func(
        "RANK.EQ",
        Statistical,
        "number 要排名的数|ref 一组数所在的区域|[order] 0 或省略从大到小排，其他数从小到大排",
        "返回一个数在一组数中的排名，并列时名次相同，取靠前的。",
        Call::Mixed("vrv", rank_equal),
    )
    .with(NEW),
    func(
        "SMALL",
        Statistical,
        "array 数据区域|k 第几小，1 是最小的",
        "返回数据中第 k 小的值。",
        Call::Mixed("rv", |calc, a| {
            picked(calc, a, |sorted, k| Ok(sorted[place(k.floor(), sorted)? - 1]))
        }),
    ),
    func(
        "TRIMMEAN",
        Statistical,
        "array 数据区域|percent 去掉的比例，如 0.2 表示从两头各去掉 10%",
        "去掉最大和最小的一部分数据，返回剩下的平均值。",
        Call::Mixed("rv", |calc, a| {
            picked(calc, a, |sorted, percent| {
                if !(0.0..1.0).contains(&percent) {
                    return Err(CellError::Num);
                }
                let count = sorted.len();
                let cut = (round15(count as f64 * percent) / 2.0).floor() as usize;
                let kept = &sorted[cut..count - cut];
                Ok(kept.iter().sum::<f64>() / kept.len() as f64)
            })
        }),
    ),
];

/// The numbers of an argument in order.
fn ordered(calc: &mut Calc, val: &Val) -> Res<Arc<InOrder>> {
    let found = match calc.in_order(val) {
        Some(found) => found,
        None => {
            let mut numbers = calc.numbers(std::slice::from_ref(val))?;
            numbers.sort_unstable_by(f64::total_cmp);
            Arc::new(InOrder {
                numbers,
                error: None,
            })
        }
    };
    match found.error {
        Some(error) => Err(error),
        None => Ok(found),
    }
}

/// The numbers in order, `#NUM!` if there are none.
fn sorted(numbers: &[f64]) -> Res<Vec<f64>> {
    if numbers.is_empty() {
        return Err(CellError::Num);
    }
    let mut sorted = numbers.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    Ok(sorted)
}

/// What `f` picks from the first argument's numbers, in order, by the
/// second argument.
fn picked(calc: &mut Calc, args: &[Val], f: fn(&[f64], f64) -> Res<f64>) -> Val {
    let pick = |calc: &mut Calc| {
        let found = ordered(calc, &args[0])?;
        let by = single(&args[1])?;
        if found.numbers.is_empty() {
            return Err(CellError::Num);
        }
        f(&found.numbers, by).map(number)
    };
    Val::from(pick(calc))
}

/// A place counted from 1, `#NUM!` for one there is not.
fn place(k: f64, sorted: &[f64]) -> Res<usize> {
    if k >= 1.0 && k <= sorted.len() as f64 {
        Ok(k as usize)
    } else {
        Err(CellError::Num)
    }
}

/// The number at a place counted from 0 that may lie between two.
fn between(sorted: &[f64], at: f64) -> f64 {
    let low = (at.floor() as usize).min(sorted.len() - 1);
    let high = (low + 1).min(sorted.len() - 1);
    sorted[low] + (at - low as f64) * (sorted[high] - sorted[low])
}

fn percentile(sorted: &[f64], k: f64) -> Res<f64> {
    if !(0.0..=1.0).contains(&k) {
        return Err(CellError::Num);
    }
    Ok(between(sorted, round15(k * (sorted.len() - 1) as f64)))
}

fn percentile_exc(sorted: &[f64], k: f64) -> Res<f64> {
    let count = sorted.len() as f64;
    let at = round15(k * (count + 1.0));
    if k <= 0.0 || k >= 1.0 || at < 1.0 || at > count {
        return Err(CellError::Num);
    }
    Ok(between(sorted, at - 1.0))
}

pub(in crate::formula::functions) fn percentile_inc(calc: &mut Calc, args: &[Val]) -> Val {
    picked(calc, args, percentile)
}

pub(in crate::formula::functions) fn quartile(calc: &mut Calc, args: &[Val]) -> Val {
    picked(calc, args, |sorted, quart| {
        percentile(sorted, quart.trunc() / 4.0)
    })
}

/// PERCENTRANK and its kin: `share` makes the answer of the place among
/// the numbers in order, counted from 0, and their count.
fn ranked(calc: &mut Calc, args: &[Val], share: fn(f64, f64) -> f64) -> Res<Value> {
    let found = ordered(calc, &args[0])?;
    let x = single(&args[1])?;
    let digits = match args.get(2) {
        None | Some(Val::Missing) => 3.0,
        Some(digits) => single(digits)?.trunc(),
    };
    if digits < 1.0 {
        return Err(CellError::Num);
    }
    let sorted = &found.numbers;
    if sorted.is_empty() {
        return Err(CellError::Num);
    }
    let below = sorted.partition_point(|n| *n < x);
    let at = match sorted.get(below) {
        None => return Err(CellError::Na),
        Some(next) if *next == x => below as f64,
        Some(_) if below == 0 => return Err(CellError::Na),
        Some(next) => {
            let last = sorted[below - 1];
            (below - 1) as f64 + (x - last) / (next - last)
        }
    };
    let rank = share(at, sorted.len() as f64);
    if digits > 14.0 {
        return Ok(number(rank));
    }
    let scale = 10f64.powi(digits as i32);
    Ok(number(round15(rank * scale).floor() / scale))
}

pub(in crate::formula::functions) fn percent_rank(calc: &mut Calc, args: &[Val]) -> Val {
    Val::from(ranked(calc, args, |at, count| {
        if count == 1.0 {
            1.0
        } else {
            at / (count - 1.0)
        }
    }))
}

/// How many numbers of the range come before the one asked for, and how
/// many are it.
fn rank(calc: &mut Calc, args: &[Val]) -> Res<(usize, usize)> {
    let x = single(&args[0])?;
    let up = match args.get(2) {
        None => false,
        Some(order) => single(order)? != 0.0,
    };
    match &args[1] {
        Val::Area(..) | Val::Areas(_) => {}
        // Excel takes only cells here.
        other => return Err(other.error().unwrap_or(CellError::Value)),
    }
    let found = ordered(calc, &args[1])?;
    let numbers = &found.numbers;
    let less = numbers.partition_point(|n| *n < x);
    let not_more = numbers.partition_point(|n| *n <= x);
    if less == not_more {
        return Err(CellError::Na);
    }
    let before = if up { less } else { numbers.len() - not_more };
    Ok((before, not_more - less))
}

pub(in crate::formula::functions) fn rank_equal(calc: &mut Calc, args: &[Val]) -> Val {
    Val::from(rank(calc, args).map(|(before, _)| Value::Number((before + 1) as f64)))
}

/// The numbers that occur most often, in the order they first occur;
/// `#N/A` if none occurs twice.
fn modes(numbers: &[f64]) -> Res<Vec<f64>> {
    // Each number with where it first is and how often.
    let mut counts: HashMap<u64, (usize, usize)> = HashMap::new();
    for (i, x) in numbers.iter().enumerate() {
        // 0 and -0 are one number.
        counts.entry((x + 0.0).to_bits()).or_insert((i, 0)).1 += 1;
    }
    let most = counts.values().map(|(_, count)| *count).max().unwrap_or(0);
    if most < 2 {
        return Err(CellError::Na);
    }
    let mut first: Vec<usize> = counts
        .into_values()
        .filter(|(_, count)| *count == most)
        .map(|(first, _)| first)
        .collect();
    first.sort_unstable();
    Ok(first.into_iter().map(|i| numbers[i]).collect())
}

pub(in crate::formula::functions) fn mode(numbers: &[f64]) -> Res<f64> {
    modes(numbers).map(|modes| modes[0])
}

fn frequency(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    let data = calc.numbers(&args[..1])?;
    let bins = calc.numbers(&args[1..2])?;
    let mut order: Vec<usize> = (0..bins.len()).collect();
    order.sort_by(|a, b| bins[*a].total_cmp(&bins[*b]));
    let mut counts = vec![0u32; bins.len() + 1];
    for x in data {
        // Of bins alike the first gets it.
        let at = order.partition_point(|bin| bins[*bin] < x);
        counts[order.get(at).copied().unwrap_or(bins.len())] += 1;
    }
    Array::column(
        counts
            .into_iter()
            .map(|count| Value::Number(f64::from(count)))
            .collect(),
    )
}

fn probability(calc: &mut Calc, args: &[Val]) -> Res<f64> {
    let count = |calc: &mut Calc, val: &Val| -> Res<usize> { Ok(calc.array(val)?.len()) };
    if count(calc, &args[0])? != count(calc, &args[1])? {
        return Err(CellError::Na);
    }
    let (values, chances) = calc.pairs(&args[0], &args[1])?;
    let low = single(&args[2])?;
    let high = match args.get(3) {
        None => low,
        Some(high) => single(high)?,
    };
    let whole: f64 = chances.iter().sum();
    if chances.iter().any(|p| *p <= 0.0 || *p > 1.0) || (whole - 1.0).abs() > 1e-7 {
        return Err(CellError::Num);
    }
    Ok(values
        .iter()
        .zip(&chances)
        .filter(|(x, _)| (low..=high).contains(*x))
        .map(|(_, p)| p)
        .sum())
}
