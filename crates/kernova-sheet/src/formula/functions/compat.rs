//! 兼容性: the statistical functions Excel keeps under their old names.

use super::special::{hypergeometric_weight, negative_binomial_weight};
use super::stats::continuous::{self, Part};
use super::stats::order::{mode, percent_rank, percentile_inc, quartile, rank_equal};
use super::stats::{discrete, of_numbers, pairs, spread, testing};
use super::{Call, Category::*, Func, func};
use crate::CellError;

pub(super) const FUNCS: &[Func] = &[
    func(
        "BETADIST",
        Compatibility,
        "x 要计算的值，在 A 和 B 之间|alpha 分布参数 α，大于 0|beta 分布参数 β，大于 0|[A] 下界，省略为 0|[B] 上界，省略为 1",
        "返回 Beta 分布的累积概率；新函数是 BETA.DIST。",
        Call::Each(|a| {
            let [x, alpha, beta] = [a.num(0)?, a.num(1)?, a.num(2)?];
            let (from, to) = (a.num_or(3, 0.0)?, a.num_or(4, 1.0)?);
            continuous::beta_dist(x, alpha, beta, Part::Lower, from, to)
        }),
    ),
    func(
        "BETAINV",
        Compatibility,
        "probability 累积概率，在 0 和 1 之间|alpha 分布参数 α，大于 0|beta 分布参数 β，大于 0|[A] 下界，省略为 0|[B] 上界，省略为 1",
        "返回 Beta 累积分布的反函数值；新函数是 BETA.INV。",
        Call::Each(continuous::beta_inv),
    ),
    func(
        "BINOMDIST",
        Compatibility,
        "number_s 成功次数，小数部分截去|trials 试验次数，小数部分截去|probability_s 每次成功的概率|cumulative TRUE 返回至多成功这么多次的概率，FALSE 返回恰好这么多次的概率",
        "返回二项分布的概率；新函数是 BINOM.DIST。",
        Call::Each(discrete::binomial),
    ),
    func(
        "CHIDIST",
        Compatibility,
        "x 要计算的值，不能是负数|deg_freedom 自由度，1 到 10^10，小数部分截去",
        "返回卡方分布的右尾概率；新函数是 CHISQ.DIST.RT。",
        Call::Each(continuous::chi_squared_upper),
    ),
    func(
        "CHIINV",
        Compatibility,
        "probability 右尾概率，在 0 和 1 之间|deg_freedom 自由度，1 到 10^10，小数部分截去",
        "返回卡方分布右尾概率的反函数值；新函数是 CHISQ.INV.RT。",
        Call::Each(continuous::chi_squared_inverse_upper),
    ),
    func(
        "CHITEST",
        Compatibility,
        "actual_range 实际观察到的次数|expected_range 期望的次数，大小相同",
        "返回卡方检验的概率；新函数是 CHISQ.TEST。",
        Call::Mixed("r", testing::chi_squared_test),
    ),
    func(
        "CONFIDENCE",
        Compatibility,
        "alpha 显著水平，如 0.05 对应 95% 的置信度|standard_dev 总体的标准偏差，已知|size 样本大小，小数部分截去",
        "用正态分布，返回总体平均值的置信区间的一半宽度；新函数是 CONFIDENCE.NORM。",
        Call::Each(testing::confidence),
    ),
    func(
        "COVAR",
        Compatibility,
        "array1 第一组数据|array2 第二组数据，个数相同",
        "返回两组数据的总体协方差；新函数是 COVARIANCE.P。",
        Call::Mixed("r", pairs::covariance),
    ),
    func(
        "CRITBINOM",
        Compatibility,
        "trials 试验次数，小数部分截去|probability_s 每次成功的概率|alpha 临界值，在 0 和 1 之间",
        "返回使二项分布累积概率达到临界值的最小成功次数；新函数是 BINOM.INV。",
        Call::Each(discrete::binomial_inv),
    ),
    func(
        "EXPONDIST",
        Compatibility,
        "x 要计算的值，不能是负数|lambda 分布参数 λ，大于 0，是平均值的倒数|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回指数分布的累积概率或概率密度；新函数是 EXPON.DIST。",
        Call::Each(continuous::exponential),
    ),
    func(
        "FDIST",
        Compatibility,
        "x 要计算的值，不能是负数|deg_freedom1 分子自由度，小数部分截去|deg_freedom2 分母自由度，小数部分截去",
        "返回 F 分布的右尾概率；新函数是 F.DIST.RT。",
        Call::Each(continuous::fisher_upper),
    ),
    func(
        "FINV",
        Compatibility,
        "probability 右尾概率，在 0 和 1 之间|deg_freedom1 分子自由度，小数部分截去|deg_freedom2 分母自由度，小数部分截去",
        "返回 F 分布右尾概率的反函数值；新函数是 F.INV.RT。",
        Call::Each(continuous::fisher_inverse_upper),
    ),
    func(
        "FTEST",
        Compatibility,
        "array1 第一组数据|array2 第二组数据",
        "返回 F 检验的双尾概率；新函数是 F.TEST。",
        Call::Mixed("r", testing::fisher_test),
    ),
    func(
        "GAMMADIST",
        Compatibility,
        "x 要计算的值，不能是负数|alpha 形状参数 α，大于 0|beta 尺度参数 β，大于 0，为 1 时是标准伽玛分布|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回伽玛分布的累积概率或概率密度；新函数是 GAMMA.DIST。",
        Call::Each(continuous::gamma_dist),
    ),
    func(
        "GAMMAINV",
        Compatibility,
        "probability 累积概率，在 0 和 1 之间|alpha 形状参数 α，大于 0|beta 尺度参数 β，大于 0",
        "返回伽玛累积分布的反函数值；新函数是 GAMMA.INV。",
        Call::Each(continuous::gamma_inv),
    ),
    func(
        "HYPGEOMDIST",
        Compatibility,
        "sample_s 样本中的成功次数|number_sample 样本大小|population_s 总体中的成功次数|number_pop 总体大小",
        "返回超几何分布中恰好成功这么多次的概率；新函数是 HYPGEOM.DIST。",
        Call::Each(|a| {
            let (k, draw) = discrete::hypergeometric(a)?;
            Ok(hypergeometric_weight(k, draw).into())
        }),
    ),
    func(
        "LOGINV",
        Compatibility,
        "probability 累积概率，在 0 和 1 之间|mean ln(x) 的平均值|standard_dev ln(x) 的标准偏差，大于 0",
        "返回对数正态累积分布的反函数值；新函数是 LOGNORM.INV。",
        Call::Each(continuous::log_normal_inv),
    ),
    func(
        "LOGNORMDIST",
        Compatibility,
        "x 要计算的值，大于 0|mean ln(x) 的平均值|standard_dev ln(x) 的标准偏差，大于 0",
        "返回对数正态分布的累积概率；新函数是 LOGNORM.DIST。",
        Call::Each(|a| {
            let [x, mean, deviation] = [a.num(0)?, a.num(1)?, a.num(2)?];
            continuous::log_normal(x, mean, deviation, true)
        }),
    ),
    func(
        "MODE",
        Compatibility,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "返回一组数中出现次数最多的数，有好几个时返回最先出现的；新函数是 MODE.SNGL。",
        Call::Mixed("r", |calc, a| of_numbers(calc, a, mode)),
    ),
    func(
        "NEGBINOMDIST",
        Compatibility,
        "number_f 失败次数，小数部分截去|number_s 要达到的成功次数，小数部分截去|probability_s 每次成功的概率",
        "返回达到给定成功次数之前恰好失败给定次数的概率；新函数是 NEGBINOM.DIST。",
        Call::Each(|a| {
            let (failures, successes, p) = discrete::negative_binomial(a)?;
            Ok(negative_binomial_weight(failures, successes, p).into())
        }),
    ),
    func(
        "NORMDIST",
        Compatibility,
        "x 要计算的值|mean 平均值|standard_dev 标准偏差，大于 0|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回正态分布的累积概率或概率密度；新函数是 NORM.DIST。",
        Call::Each(continuous::normal),
    ),
    func(
        "NORMINV",
        Compatibility,
        "probability 累积概率，在 0 和 1 之间|mean 平均值|standard_dev 标准偏差，大于 0",
        "返回正态累积分布的反函数值；新函数是 NORM.INV。",
        Call::Each(continuous::normal_inv),
    ),
    func(
        "NORMSDIST",
        Compatibility,
        "z 要计算的值",
        "返回标准正态分布的累积概率；新函数是 NORM.S.DIST。",
        Call::Each(continuous::standard_normal),
    ),
    func(
        "NORMSINV",
        Compatibility,
        "probability 累积概率，在 0 和 1 之间",
        "返回标准正态累积分布的反函数值；新函数是 NORM.S.INV。",
        Call::Each(continuous::standard_normal_inv),
    ),
    func(
        "PERCENTILE",
        Compatibility,
        "array 数据区域|k 百分位，从 0 到 1",
        "返回数据的第 k 个百分位值；新函数是 PERCENTILE.INC。",
        Call::Mixed("rv", percentile_inc),
    ),
    func(
        "PERCENTRANK",
        Compatibility,
        "array 数据区域|x 要看排在哪里的值|[significance] 结果保留几位小数，省略为 3，多余的直接截去",
        "返回一个值在数据中的百分比排位；新函数是 PERCENTRANK.INC。",
        Call::Mixed("rv", percent_rank),
    ),
    func(
        "POISSON",
        Compatibility,
        "x 事件次数，小数部分截去|mean 平均次数|cumulative TRUE 返回至多发生这么多次的概率，FALSE 返回恰好这么多次的概率",
        "返回泊松分布的概率；新函数是 POISSON.DIST。",
        Call::Each(discrete::poisson),
    ),
    func(
        "QUARTILE",
        Compatibility,
        "array 数据区域|quart 第几个四分位：0 最小值，1 到 3 四分位，4 最大值",
        "返回数据的四分位数；新函数是 QUARTILE.INC。",
        Call::Mixed("rv", quartile),
    ),
    func(
        "RANK",
        Compatibility,
        "number 要排名的数|ref 一组数所在的区域|[order] 0 或省略从大到小排，其他数从小到大排",
        "返回一个数在一组数中的排名，并列时名次相同；新函数是 RANK.EQ。",
        Call::Mixed("vrv", rank_equal),
    ),
    func(
        "STDEV",
        Compatibility,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "把数据当作样本，估算标准偏差；新函数是 STDEV.S。",
        Call::Mixed("r", |calc, a| of_numbers(calc, a, spread::deviation_s)),
    ),
    func(
        "STDEVP",
        Compatibility,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "把数据当作整个总体，返回标准偏差；新函数是 STDEV.P。",
        Call::Mixed("r", |calc, a| of_numbers(calc, a, spread::deviation_p)),
    ),
    func(
        "TDIST",
        Compatibility,
        "x 要计算的值，不能是负数|deg_freedom 自由度，小数部分截去|tails 1 单尾，2 双尾",
        "返回学生 t 分布的右尾或双尾概率；新函数是 T.DIST.RT 和 T.DIST.2T。",
        Call::Each(|a| {
            let (x, freedom, tails) = (a.num(0)?, a.int(1)?, a.int(2)?);
            if tails != 1.0 && tails != 2.0 {
                return Err(CellError::Num);
            }
            continuous::student_beyond(x, freedom, tails)
        }),
    ),
    func(
        "TINV",
        Compatibility,
        "probability 双尾概率，在 0 和 1 之间|deg_freedom 自由度，小数部分截去",
        "返回学生 t 分布双尾概率的反函数值；新函数是 T.INV.2T。",
        Call::Each(continuous::student_inv_both),
    ),
    func(
        "TTEST",
        Compatibility,
        "array1 第一组数据|array2 第二组数据|tails 1 单尾，2 双尾|type 1 成对数据，2 两组方差相等，3 两组方差不等",
        "返回学生 t 检验的概率；新函数是 T.TEST。",
        Call::Mixed("rrv", testing::student_test),
    ),
    func(
        "VAR",
        Compatibility,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "把数据当作样本，估算方差；新函数是 VAR.S。",
        Call::Mixed("r", |calc, a| of_numbers(calc, a, spread::variance_s)),
    ),
    func(
        "VARP",
        Compatibility,
        "number1 数据或区域|[number2] 更多数据或区域|...",
        "把数据当作整个总体，返回方差；新函数是 VAR.P。",
        Call::Mixed("r", |calc, a| of_numbers(calc, a, spread::variance_p)),
    ),
    func(
        "WEIBULL",
        Compatibility,
        "x 要计算的值，不能是负数|alpha 形状参数 α，大于 0|beta 尺度参数 β，大于 0|cumulative TRUE 返回累积概率，FALSE 返回概率密度",
        "返回韦伯分布的累积概率或概率密度；新函数是 WEIBULL.DIST。",
        Call::Each(continuous::weibull),
    ),
    func(
        "ZTEST",
        Compatibility,
        "array 样本数据|x 要检验的平均值|[sigma] 总体的标准偏差，省略时用样本的标准偏差",
        "返回 z 检验的单尾概率；新函数是 Z.TEST。",
        Call::Mixed("rv", testing::normal_test),
    ),
];
