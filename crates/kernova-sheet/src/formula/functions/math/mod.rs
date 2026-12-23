//! 数学与三角函数.

mod counting;
mod euro;
mod made;
mod matrix;
mod numerals;
mod order;
mod rounding;
mod subtotal;
mod sums;
mod trig;
mod wide;

pub(super) use sums::{sum_if, sum_ifs};

use super::engineering::toolpak::num;
use super::{BY_ROWS_SHOWN, Call, Category::*, Func, HIDDEN, NEW, NO_RANGES, VOLATILE, func};
use crate::formula::eval::{Calc, power};
use crate::formula::value::{Val, number};
use rounding::Way;

pub(super) const FUNCS: &[Func] = &[
    func(
        "ABS",
        Math,
        "number 要取绝对值的数",
        "返回数字的绝对值，即不带正负号的数。",
        Call::Each(|a| trig::of(a, f64::abs)),
    ),
    func(
        "ACOS",
        Math,
        "number 角度的余弦值，在 -1 到 1 之间",
        "返回数字的反余弦值，是 0 到 π 之间的弧度。",
        Call::Each(|a| trig::of(a, libm::acos)),
    ),
    func(
        "ACOSH",
        Math,
        "number 不小于 1 的数",
        "返回数字的反双曲余弦值。",
        Call::Each(|a| trig::of(a, libm::acosh)),
    ),
    func(
        "ACOT",
        Math,
        "number 角度的余切值，可以是任意数字",
        "返回数字的反余切值，是 0 到 π 之间的弧度。",
        Call::Each(|a| trig::of(a, trig::acot)),
    )
    .with(NEW),
    func(
        "ACOTH",
        Math,
        "number 绝对值大于 1 的数",
        "返回数字的反双曲余切值。",
        Call::Each(|a| trig::of(a, trig::acoth)),
    )
    .with(NEW),
    func(
        "AGGREGATE",
        Math,
        "function_num 统计方式：1 平均值，2 计数，3 非空计数，4 最大值，5 最小值，6 乘积，7 样本标准偏差，8 总体标准偏差，9 求和，10 样本方差，11 总体方差，12 中位数，13 众数，14 第 k 个最大值，15 第 k 个最小值，16 百分位数，17 四分位数，18 百分位数（不含 0 和 1），19 四分位数（不含 0 和 1）|options 忽略什么：0 嵌套的 SUBTOTAL 和 AGGREGATE，1 再加隐藏行，2 再加错误值，3 三样都忽略，4 什么也不忽略，5 隐藏行，6 错误值，7 隐藏行和错误值|ref1 要统计的区域；统计方式是 14 到 19 时也可以是数组|[ref2] 更多要统计的区域；统计方式是 14 到 19 时必填，是其中的 k|...",
        "对区域做求和、平均、排名等统计，可以忽略隐藏行和错误值。",
        Call::Mixed("vvr", subtotal::aggregate),
    )
    .with(NEW | BY_ROWS_SHOWN),
    func(
        "ARABIC",
        Math,
        "text 罗马数字，如 \"MCMXII\"，不分大小写，前面可以有负号",
        "把罗马数字转换成阿拉伯数字。",
        Call::Each(numerals::from_roman),
    )
    .with(NEW),
    func(
        "ASIN",
        Math,
        "number 角度的正弦值，在 -1 到 1 之间",
        "返回数字的反正弦值，是 -π/2 到 π/2 之间的弧度。",
        Call::Each(|a| trig::of(a, libm::asin)),
    ),
    func(
        "ASINH",
        Math,
        "number 任意数字",
        "返回数字的反双曲正弦值。",
        Call::Each(|a| trig::of(a, libm::asinh)),
    ),
    func(
        "ATAN",
        Math,
        "number 角度的正切值",
        "返回数字的反正切值，是 -π/2 到 π/2 之间的弧度。",
        Call::Each(|a| trig::of(a, libm::atan)),
    ),
    func(
        "ATAN2",
        Math,
        "x_num 点的 x 坐标|y_num 点的 y 坐标",
        "返回从 x 轴到给定点的角度，是 -π 到 π 之间的弧度，不含 -π。",
        Call::Each(trig::atan2),
    ),
    func(
        "ATANH",
        Math,
        "number 大于 -1 且小于 1 的数",
        "返回数字的反双曲正切值。",
        Call::Each(|a| trig::of(a, trig::atanh)),
    ),
    func(
        "BASE",
        Math,
        "number 要转换的数，不小于 0 且小于 2^53|radix 基数，2 到 36|[min_length] 结果至少几位，不足时前面补 0；省略为不补，最多 255",
        "把数字转换成给定基数的文本，如二进制、三十六进制。",
        Call::Each(numerals::to_base),
    )
    .with(NEW),
    func(
        "CEILING",
        Compatibility,
        "number 要舍入的数|significance 要舍入到它的倍数；number 是正数时不能是负数",
        "把数字向远离零的方向舍入到最接近的倍数；number 为负而 significance 为正时向零舍入。",
        Call::Each(rounding::ceiling),
    ),
    func(
        "CEILING.MATH",
        Math,
        "number 要舍入的数|[significance] 要舍入到它的倍数，不计正负号，省略为 1|[mode] 负数往哪边舍入：0 或省略为向零，其他数字为远离零",
        "把数字向上舍入到最接近的整数或倍数，可以选负数的方向。",
        Call::Each(|a| rounding::math(a, f64::ceil, f64::floor)),
    )
    .with(NEW),
    func(
        "CEILING.PRECISE",
        Math,
        "number 要舍入的数|[significance] 要舍入到它的倍数，不计正负号，省略为 1",
        "把数字向上舍入到最接近的整数或倍数，正数负数都往大的方向。",
        Call::Each(|a| rounding::precise(a, f64::ceil)),
    )
    .with(NEW),
    func(
        "COMBIN",
        Math,
        "number 项目的总数，小数部分舍去|number_chosen 每个组合里的项目数，小数部分舍去",
        "返回从给定数目的项目里取出若干个的组合数，不计次序，不能重复。",
        Call::Each(counting::combin),
    ),
    func(
        "COMBINA",
        Math,
        "number 项目的总数，小数部分舍去|number_chosen 每个组合里的项目数，小数部分舍去",
        "返回从给定数目的项目里取出若干个的组合数，不计次序，可以重复。",
        Call::Each(counting::combina),
    )
    .with(NEW),
    func(
        "COS",
        Math,
        "number 角度，用弧度表示，绝对值要小于 2^27",
        "返回角度的余弦值。",
        Call::Each(|a| trig::angle(a, libm::cos)),
    ),
    func(
        "COSH",
        Math,
        "number 任意数字",
        "返回数字的双曲余弦值。",
        Call::Each(|a| trig::of(a, libm::cosh)),
    ),
    func(
        "COT",
        Math,
        "number 角度，用弧度表示，绝对值要小于 2^27",
        "返回角度的余切值。",
        Call::Each(|a| trig::angle(a, trig::cot)),
    )
    .with(NEW),
    func(
        "COTH",
        Math,
        "number 不等于 0 的数，绝对值要小于 2^27",
        "返回数字的双曲余切值。",
        Call::Each(|a| trig::angle(a, trig::coth)),
    )
    .with(NEW),
    func(
        "CSC",
        Math,
        "number 角度，用弧度表示，绝对值要小于 2^27",
        "返回角度的余割值。",
        Call::Each(|a| trig::angle(a, trig::csc)),
    )
    .with(NEW),
    func(
        "CSCH",
        Math,
        "number 不等于 0 的数，绝对值要小于 2^27",
        "返回数字的双曲余割值。",
        Call::Each(|a| trig::angle(a, trig::csch)),
    )
    .with(NEW),
    func(
        "DECIMAL",
        Math,
        "text 用给定基数写的数，不分大小写，最多 255 个字符|radix 基数，2 到 36",
        "把用给定基数写的文本转换成十进制数。",
        Call::Each(numerals::from_base),
    )
    .with(NEW),
    func(
        "DEGREES",
        Math,
        "angle 用弧度表示的角度",
        "把弧度转换成度。",
        Call::Each(|a| trig::of(a, f64::to_degrees)),
    ),
    func(
        "ECMA.CEILING",
        Compatibility,
        "number 要舍入的数|significance 要舍入到它的倍数",
        "把数字舍入到最接近的倍数，和 CEILING 相同。",
        Call::Each(rounding::ceiling),
    )
    .with(HIDDEN),
    func(
        "EUROCONVERT",
        Math,
        "number 要换算的金额|source 原来的货币代码，如 \"DEM\"、\"EUR\"|target 换算成的货币代码|[full_precision] TRUE 保留所有位数，FALSE 或省略时按货币的习惯舍入，如法郎 2 位小数|[triangulation_precision] 两种货币经过欧元换算时，中间的欧元金额保留几位有效数字，不小于 3；省略时不舍入",
        "按欧盟规定的固定汇率，在欧元和被它取代的各国货币之间换算。",
        Call::Each(euro::convert),
    ),
    func(
        "EVEN",
        Math,
        "number 要舍入的数",
        "把数字向远离零的方向舍入到最接近的偶数。",
        Call::Each(|a| rounding::even(a, false)),
    ),
    func(
        "EXP",
        Math,
        "number 指数，底数是 e",
        "返回 e 的乘幂。",
        Call::Each(|a| trig::of(a, libm::exp)),
    ),
    func(
        "FACT",
        Math,
        "number 不小于 0 的数，小数部分舍去，最大 170",
        "返回数字的阶乘，即 1×2×3×…×number。",
        Call::Each(counting::fact),
    ),
    func(
        "FACTDOUBLE",
        Math,
        "number 不小于 -1 的数，小数部分舍去，最大 300",
        "返回数字的双倍阶乘，即隔一个数乘一个：6 的是 6×4×2。",
        Call::Each(counting::fact_double),
    )
    .with(NO_RANGES),
    func(
        "FLOOR",
        Compatibility,
        "number 要舍入的数|significance 要舍入到它的倍数；number 是正数时不能是负数",
        "把数字向零的方向舍入到最接近的倍数；number 为负而 significance 为正时向远离零的方向舍入。",
        Call::Each(rounding::floor),
    ),
    func(
        "FLOOR.MATH",
        Math,
        "number 要舍入的数|[significance] 要舍入到它的倍数，不计正负号，省略为 1|[mode] 负数往哪边舍入：0 或省略为远离零，其他数字为向零",
        "把数字向下舍入到最接近的整数或倍数，可以选负数的方向。",
        Call::Each(|a| rounding::math(a, f64::floor, f64::ceil)),
    )
    .with(NEW),
    func(
        "FLOOR.PRECISE",
        Math,
        "number 要舍入的数|[significance] 要舍入到它的倍数，不计正负号，省略为 1",
        "把数字向下舍入到最接近的整数或倍数，正数负数都往小的方向。",
        Call::Each(|a| rounding::precise(a, f64::floor)),
    )
    .with(NEW),
    func(
        "GCD",
        Math,
        "number1 不小于 0 的数或区域，小数部分舍去|[number2] 更多的数或区域|...",
        "返回几个整数的最大公约数。",
        Call::Mixed("r", counting::gcd),
    ),
    func(
        "INT",
        Math,
        "number 要取整的数",
        "把数字向下取整到最接近的整数。",
        Call::Each(|a| trig::of(a, f64::floor)),
    ),
    func(
        "ISO.CEILING",
        Math,
        "number 要舍入的数|[significance] 要舍入到它的倍数，不计正负号，省略为 1",
        "把数字向上舍入到最接近的整数或倍数，和 CEILING.PRECISE 相同。",
        Call::Each(|a| rounding::precise(a, f64::ceil)),
    ),
    func(
        "LCM",
        Math,
        "number1 不小于 0 的数或区域，小数部分舍去|[number2] 更多的数或区域|...",
        "返回几个整数的最小公倍数。",
        Call::Mixed("r", counting::lcm),
    ),
    func(
        "LN",
        Math,
        "number 要求对数的数，大于 0",
        "返回数字的自然对数，底数是 e。",
        Call::Each(trig::ln),
    ),
    func(
        "LOG",
        Math,
        "number 要求对数的数，大于 0|[base] 底数，省略为 10",
        "返回数字以给定数为底的对数。",
        Call::Each(trig::log),
    ),
    func(
        "LOG10",
        Math,
        "number 要求对数的数，大于 0",
        "返回数字以 10 为底的对数。",
        Call::Each(trig::log10),
    ),
    func(
        "MDETERM",
        Math,
        "array 行数和列数相等的数组，每格都要是数字",
        "返回矩阵的行列式的值。",
        Call::Mixed("r", matrix::mdeterm),
    ),
    func(
        "MINVERSE",
        Math,
        "array 行数和列数相等的数组，每格都要是数字",
        "返回矩阵的逆矩阵；行列式为 0 的矩阵没有逆矩阵。",
        Call::Mixed("r", matrix::minverse),
    ),
    func(
        "MMULT",
        Math,
        "array1 第一个矩阵，每格都要是数字|array2 第二个矩阵，行数要等于 array1 的列数",
        "返回两个矩阵的乘积。",
        Call::Mixed("r", matrix::mmult),
    ),
    func(
        "MOD",
        Math,
        "number 被除数|divisor 除数",
        "返回两数相除的余数，正负号和除数相同。",
        Call::Each(rounding::modulo),
    ),
    func(
        "MROUND",
        Math,
        "number 要舍入的数|multiple 要舍入到它的倍数，正负号要和 number 相同",
        "把数字四舍五入到最接近的倍数。",
        Call::Each(rounding::mround),
    )
    .with(NO_RANGES),
    func(
        "MULTINOMIAL",
        Math,
        "number1 不小于 0 的数或区域，小数部分舍去|[number2] 更多的数或区域|...",
        "返回各数之和的阶乘与各数阶乘之积的比。",
        Call::Mixed("r", counting::multinomial),
    ),
    func(
        "MUNIT",
        Math,
        "dimension 单位矩阵的行数，也是列数，不小于 1",
        "返回给定大小的单位矩阵：对角线上是 1，其他地方是 0。",
        Call::Mixed("v", matrix::munit),
    )
    .with(NEW),
    func(
        "ODD",
        Math,
        "number 要舍入的数",
        "把数字向远离零的方向舍入到最接近的奇数。",
        Call::Each(|a| rounding::even(a, true)),
    ),
    func(
        "PERCENTOF",
        Math,
        "data_subset 部分的数据|data_all 全部的数据",
        "返回一部分数据的和占全部数据之和的比例。",
        Call::Mixed("r", |calc, a| Val::from(sums::share(calc, a))),
    )
    .with(NEW),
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
        Call::Mixed("r", |calc, a| of_all(calc, a, order::product)),
    ),
    func(
        "QUOTIENT",
        Math,
        "numerator 被除数|denominator 除数",
        "返回两数相除的整数部分，舍去余数。",
        Call::Each(rounding::quotient),
    )
    .with(NO_RANGES),
    func(
        "RADIANS",
        Math,
        "angle 用度表示的角度",
        "把度转换成弧度。",
        Call::Each(|a| trig::of(a, f64::to_radians)),
    ),
    func(
        "RAND",
        Math,
        "",
        "返回大于等于 0 且小于 1 的随机数，每次重新计算都会改变。",
        Call::EachIn(|calc, _| Ok(calc.random().into())),
    )
    .with(VOLATILE),
    func(
        "RANDARRAY",
        Math,
        "[rows] 行数，省略为 1|[columns] 列数，省略为 1|[min] 最小的数，省略为 0|[max] 最大的数，省略为 1|[whole_number] TRUE 返回整数，FALSE 或省略时返回小数",
        "返回一组随机数，可以指定行数、列数、最小和最大的数、是否取整数。",
        Call::Mixed("v", |calc, a| Val::from(made::rand_array(calc, a))),
    )
    .with(NEW | VOLATILE),
    func(
        "RANDBETWEEN",
        Math,
        "bottom 最小的整数|top 最大的整数",
        "返回两个数之间的一个随机整数，每次重新计算都会改变。",
        Call::EachIn(made::rand_between),
    )
    .with(NO_RANGES | VOLATILE),
    func(
        "ROMAN",
        Math,
        "number 要转换的数，0 到 3999，小数部分舍去|[form] 写法：0、TRUE 或省略为古典，1 到 3 一级比一级简明，4 或 FALSE 为最简",
        "把阿拉伯数字转换成罗马数字的文本。",
        Call::Each(numerals::to_roman),
    ),
    func(
        "ROUND",
        Math,
        "number 要舍入的数|num_digits 保留几位小数，负数表示舍入到小数点左边",
        "按指定的位数把数字四舍五入。",
        Call::Each(|a| rounding::at(a, Way::Nearest)),
    ),
    func(
        "ROUNDDOWN",
        Math,
        "number 要舍去尾数的数|num_digits 保留几位小数，负数表示舍去到小数点左边",
        "按指定的位数向零的方向舍去。",
        Call::Each(|a| rounding::at(a, Way::Down)),
    ),
    func(
        "ROUNDUP",
        Math,
        "number 要进位的数|num_digits 保留几位小数，负数表示进位到小数点左边",
        "按指定的位数向远离零的方向进位。",
        Call::Each(|a| rounding::at(a, Way::Up)),
    ),
    func(
        "SEC",
        Math,
        "number 角度，用弧度表示，绝对值要小于 2^27",
        "返回角度的正割值。",
        Call::Each(|a| trig::angle(a, trig::sec)),
    )
    .with(NEW),
    func(
        "SECH",
        Math,
        "number 任意数字，绝对值要小于 2^27",
        "返回数字的双曲正割值。",
        Call::Each(|a| trig::angle(a, trig::sech)),
    )
    .with(NEW),
    func(
        "SEQUENCE",
        Math,
        "rows 行数，在逗号之间省略时为 1|[columns] 列数，省略为 1|[start] 第一个数，省略为 1|[step] 每个数比前一个大多少，省略为 1",
        "返回一组逐个递增的数，如 1、2、3、4，先排满一行再排下一行。",
        Call::Mixed("v", |_, a| Val::from(made::sequence(a))),
    )
    .with(NEW),
    func(
        "SERIESSUM",
        Math,
        "x 幂级数的自变量|n x 的第一个指数|m 每一项的指数比前一项大多少|coefficients 各项的系数，有几个就算几项",
        "返回幂级数的和。",
        Call::Mixed("vvvr", |calc, a| Val::from(sums::series(calc, a))),
    ),
    func(
        "SIGN",
        Math,
        "number 任意数字",
        "返回数字的符号：正数为 1，零为 0，负数为 -1。",
        Call::Each(|a| trig::of(a, |x| if x == 0.0 { 0.0 } else { x.signum() })),
    ),
    func(
        "SIN",
        Math,
        "number 角度，用弧度表示，绝对值要小于 2^27",
        "返回角度的正弦值。",
        Call::Each(|a| trig::angle(a, libm::sin)),
    ),
    func(
        "SINH",
        Math,
        "number 任意数字",
        "返回数字的双曲正弦值。",
        Call::Each(|a| trig::of(a, libm::sinh)),
    ),
    func(
        "SQRT",
        Math,
        "number 要开平方的数，不能是负数",
        "返回数字的平方根。",
        Call::Each(|a| trig::of(a, libm::sqrt)),
    ),
    func(
        "SQRTPI",
        Math,
        "number 要和 π 相乘的数，不能是负数",
        "返回数字与 π 之积的平方根。",
        Call::Each(|a| Ok(number(trig::sqrt_pi(num(a, 0)?)))),
    )
    .with(NO_RANGES),
    func(
        "SUBTOTAL",
        Math,
        "function_num 汇总方式：1 平均值，2 计数，3 非空计数，4 最大值，5 最小值，6 乘积，7 样本标准偏差，8 总体标准偏差，9 求和，10 样本方差，11 总体方差；加上 100（如 109）时还忽略手动隐藏的行|ref1 要汇总的区域|[ref2] 更多要汇总的区域|...",
        "对列表做分类汇总，忽略筛选掉的行和区域里其他的分类汇总。",
        Call::Mixed("vr", subtotal::subtotal),
    )
    .with(BY_ROWS_SHOWN),
    func(
        "SUM",
        Math,
        "number1 要相加的数或区域|[number2] 更多要相加的数或区域|...",
        "计算单元格区域中所有数值的和。",
        Call::Mixed("r", |calc, a| {
            match calc.totals(a) {
                Some(total) => total.error.map_or(Ok(number(total.sum)), Err).into(),
                None => of_all(calc, a, order::sum),
            }
        }),
    ),
    func(
        "SUMIF",
        Math,
        "range 要检查条件的区域|criteria 条件，如 5、\">5\"、\"苹果*\"|[sum_range] 要相加的区域，省略时就加 range",
        "对满足条件的单元格求和。",
        Call::Mixed("rvr", |calc, a| Val::from(sum_if(calc, a).map(|n| number(order::sum(&n))))),
    ),
    func(
        "SUMIFS",
        Math,
        "sum_range 要相加的区域|criteria_range1 要检查第一个条件的区域|criteria1 第一个条件|[criteria_range2] 要检查下一个条件的区域|[criteria2] 下一个条件|...",
        "对同时满足多组条件的单元格求和。",
        Call::Mixed("r|rv", |calc, a| Val::from(sum_ifs(calc, a).map(|n| number(order::sum(&n))))),
    ),
    func(
        "SUMPRODUCT",
        Math,
        "array1 第一个数组|[array2] 要和它对应相乘的数组|...",
        "返回几个区域对应数值的乘积之和。",
        Call::Mixed("r", |calc, a| Val::from(sums::sum_product(calc, a))),
    ),
    func(
        "SUMSQ",
        Math,
        "number1 要平方的数或区域|[number2] 更多要平方的数或区域|...",
        "返回所有参数的平方和。",
        Call::Mixed("r", |calc, a| of_all(calc, a, |n| n.iter().map(|x| x * x).sum())),
    ),
    func(
        "SUMX2MY2",
        Math,
        "array_x 第一个数组或区域|array_y 第二个数组或区域，数值的个数要和第一个相同",
        "返回两个数组对应数值的平方差之和，即 x²-y² 的和。",
        Call::Mixed("r", |calc, a| sums::of_pairs(calc, a, |x, y| x * x - y * y)),
    ),
    func(
        "SUMX2PY2",
        Math,
        "array_x 第一个数组或区域|array_y 第二个数组或区域，数值的个数要和第一个相同",
        "返回两个数组对应数值的平方和之和，即 x²+y² 的和。",
        Call::Mixed("r", |calc, a| sums::of_pairs(calc, a, |x, y| x * x + y * y)),
    ),
    func(
        "SUMXMY2",
        Math,
        "array_x 第一个数组或区域|array_y 第二个数组或区域，数值的个数要和第一个相同",
        "返回两个数组对应数值之差的平方和，即 (x-y)² 的和。",
        Call::Mixed("r", |calc, a| sums::of_pairs(calc, a, |x, y| (x - y) * (x - y))),
    ),
    func(
        "TAN",
        Math,
        "number 角度，用弧度表示，绝对值要小于 2^27",
        "返回角度的正切值。",
        Call::Each(|a| trig::angle(a, libm::tan)),
    ),
    func(
        "TANH",
        Math,
        "number 任意数字",
        "返回数字的双曲正切值。",
        Call::Each(|a| trig::of(a, libm::tanh)),
    ),
    func(
        "TRUNC",
        Math,
        "number 要截去尾数的数|[num_digits] 保留几位小数，省略为 0",
        "把数字的小数部分截去，或截到指定的位数，不做舍入。",
        Call::Each(rounding::trunc),
    ),
];

/// A function of all the numbers of the arguments.
fn of_all(calc: &mut Calc, args: &[Val], f: fn(&[f64]) -> f64) -> Val {
    Val::from(calc.numbers(args).map(|numbers| number(f(&numbers))))
}
