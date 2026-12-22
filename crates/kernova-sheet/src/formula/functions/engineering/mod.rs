//! 工程.
//!
//! Most of these come from the old Analysis ToolPak and keep its ways of
//! reading arguments, which are in [`toolpak`].

mod bases;
mod bessel;
mod bits;
mod complex;
mod convert;
pub(super) mod toolpak;

use super::{Args, Call, Category::*, Func, NEW, NO_RANGES, func};
use crate::Value;
use crate::formula::value::{Res, number};
use bases::Base::{Bin, Hex, Oct};
use complex::argument;
use toolpak::{num, num_or};

pub(super) const FUNCS: &[Func] = &[
    func(
        "BESSELI",
        Engineering,
        "x 要计算的数值|n 阶数，不小于 0 的整数，小数部分舍去",
        "返回修正的贝塞尔函数 In(x) 的值。",
        Call::Each(bessel::i),
    )
    .with(NO_RANGES),
    func(
        "BESSELJ",
        Engineering,
        "x 要计算的数值|n 阶数，不小于 0 的整数，小数部分舍去",
        "返回第一类贝塞尔函数 Jn(x) 的值。",
        Call::Each(bessel::j),
    )
    .with(NO_RANGES),
    func(
        "BESSELK",
        Engineering,
        "x 要计算的数值，大于 0|n 阶数，不小于 0 的整数，小数部分舍去",
        "返回修正的贝塞尔函数 Kn(x) 的值。",
        Call::Each(bessel::k),
    )
    .with(NO_RANGES),
    func(
        "BESSELY",
        Engineering,
        "x 要计算的数值，大于 0|n 阶数，不小于 0 的整数，小数部分舍去",
        "返回第二类贝塞尔函数 Yn(x) 的值，也叫诺依曼函数。",
        Call::Each(bessel::y),
    )
    .with(NO_RANGES),
    func(
        "BIN2DEC",
        Engineering,
        "number 要转换的二进制数，最多 10 位，第一位是符号位，负数用补码",
        "把二进制数转换成十进制数。",
        Call::Each(|a| bases::convert(a, Some(Bin), None)),
    )
    .with(NO_RANGES),
    func(
        "BIN2HEX",
        Engineering,
        "number 要转换的二进制数，最多 10 位，第一位是符号位，负数用补码|[places] 结果的位数，不足时前面补 0；省略时用最少的位数；负数总是 10 位",
        "把二进制数转换成十六进制数。",
        Call::Each(|a| bases::convert(a, Some(Bin), Some(Hex))),
    )
    .with(NO_RANGES),
    func(
        "BIN2OCT",
        Engineering,
        "number 要转换的二进制数，最多 10 位，第一位是符号位，负数用补码|[places] 结果的位数，不足时前面补 0；省略时用最少的位数；负数总是 10 位",
        "把二进制数转换成八进制数。",
        Call::Each(|a| bases::convert(a, Some(Bin), Some(Oct))),
    )
    .with(NO_RANGES),
    func(
        "BITAND",
        Engineering,
        "number1 第一个数，不小于 0 且小于 2^48 的整数|number2 第二个数，不小于 0 且小于 2^48 的整数",
        "把两个数按二进制逐位做“与”运算：两个数的同一位都是 1，结果的这一位才是 1。",
        Call::Each(|a| bits::with(a, |x, y| x & y)),
    )
    .with(NEW),
    func(
        "BITLSHIFT",
        Engineering,
        "number 要移位的数，不小于 0 且小于 2^48 的整数|shift_amount 左移的位数，负数表示右移，绝对值不超过 53",
        "把数字的二进制位向左移动指定的位数，每移一位等于乘以 2。",
        Call::Each(|a| bits::shift(a, 1.0)),
    )
    .with(NEW),
    func(
        "BITOR",
        Engineering,
        "number1 第一个数，不小于 0 且小于 2^48 的整数|number2 第二个数，不小于 0 且小于 2^48 的整数",
        "把两个数按二进制逐位做“或”运算：两个数的同一位有一个是 1，结果的这一位就是 1。",
        Call::Each(|a| bits::with(a, |x, y| x | y)),
    )
    .with(NEW),
    func(
        "BITRSHIFT",
        Engineering,
        "number 要移位的数，不小于 0 且小于 2^48 的整数|shift_amount 右移的位数，负数表示左移，绝对值不超过 53",
        "把数字的二进制位向右移动指定的位数，移出去的位舍去。",
        Call::Each(|a| bits::shift(a, -1.0)),
    )
    .with(NEW),
    func(
        "BITXOR",
        Engineering,
        "number1 第一个数，不小于 0 且小于 2^48 的整数|number2 第二个数，不小于 0 且小于 2^48 的整数",
        "把两个数按二进制逐位做“异或”运算：两个数的同一位不相同，结果的这一位才是 1。",
        Call::Each(|a| bits::with(a, |x, y| x ^ y)),
    )
    .with(NEW),
    func(
        "COMPLEX",
        Engineering,
        "real_num 实部|i_num 虚部|[suffix] 虚数单位，小写的 \"i\" 或 \"j\"，省略为 \"i\"",
        "把实部和虚部合成一个复数，写成 x+yi 或 x+yj 的文本。",
        Call::Each(complex::complex),
    )
    .with(NO_RANGES),
    func(
        "CONVERT",
        Engineering,
        "number 要换算的数值|from_unit 原来的单位，如 \"km\"、\"lbm\"、\"C\"，区分大小写|to_unit 换算成的单位，要和原来的单位属于同一类",
        "把数值从一种度量单位换算成另一种，如英里换成千米。",
        Call::Each(convert::convert),
    )
    .with(NO_RANGES),
    func(
        "DEC2BIN",
        Engineering,
        "number 要转换的十进制整数，-512 到 511，小数部分舍去|[places] 结果的位数，不足时前面补 0；省略时用最少的位数；负数总是 10 位",
        "把十进制数转换成二进制数。",
        Call::Each(|a| bases::convert(a, None, Some(Bin))),
    )
    .with(NO_RANGES),
    func(
        "DEC2HEX",
        Engineering,
        "number 要转换的十进制整数，-549755813888 到 549755813887，小数部分舍去|[places] 结果的位数，不足时前面补 0；省略时用最少的位数；负数总是 10 位",
        "把十进制数转换成十六进制数。",
        Call::Each(|a| bases::convert(a, None, Some(Hex))),
    )
    .with(NO_RANGES),
    func(
        "DEC2OCT",
        Engineering,
        "number 要转换的十进制整数，-536870912 到 536870911，小数部分舍去|[places] 结果的位数，不足时前面补 0；省略时用最少的位数；负数总是 10 位",
        "把十进制数转换成八进制数。",
        Call::Each(|a| bases::convert(a, None, Some(Oct))),
    )
    .with(NO_RANGES),
    func(
        "DELTA",
        Engineering,
        "number1 第一个数|[number2] 第二个数，省略为 0",
        "检验两个数是否相等：相等返回 1，不相等返回 0。",
        Call::Each(|a| truth(num(a, 0)? == num_or(a, 1, 0.0)?)),
    )
    .with(NO_RANGES),
    func(
        "ERF",
        Engineering,
        "lower_limit 积分的下限|[upper_limit] 积分的上限，省略时从 0 积到 lower_limit",
        "返回误差函数在两个界限之间的积分。",
        Call::Each(erf),
    )
    .with(NO_RANGES),
    func(
        "ERF.PRECISE",
        Engineering,
        "x 积分的上限，下限是 0",
        "返回误差函数从 0 到 x 的积分。",
        Call::Each(|a| Ok(number(libm::erf(num(a, 0)?)))),
    )
    .with(NEW),
    func(
        "ERFC",
        Engineering,
        "x 积分的下限，上限是无穷大",
        "返回从 x 到无穷大积分的余误差函数。",
        Call::Each(|a| Ok(number(libm::erfc(num(a, 0)?)))),
    )
    .with(NO_RANGES),
    func(
        "ERFC.PRECISE",
        Engineering,
        "x 积分的下限，上限是无穷大",
        "返回从 x 到无穷大积分的余误差函数，和 ERFC 相同。",
        Call::Each(|a| Ok(number(libm::erfc(num(a, 0)?)))),
    )
    .with(NEW),
    func(
        "GESTEP",
        Engineering,
        "number 要检验的数|[step] 阈值，省略为 0",
        "检验数字是否大于或等于阈值：是返回 1，否返回 0。",
        Call::Each(|a| truth(num(a, 0)? >= num_or(a, 1, 0.0)?)),
    )
    .with(NO_RANGES),
    func(
        "HEX2BIN",
        Engineering,
        "number 要转换的十六进制数，最多 10 位，不分大小写，负数用补码|[places] 结果的位数，不足时前面补 0；省略时用最少的位数；负数总是 10 位",
        "把十六进制数转换成二进制数。",
        Call::Each(|a| bases::convert(a, Some(Hex), Some(Bin))),
    )
    .with(NO_RANGES),
    func(
        "HEX2DEC",
        Engineering,
        "number 要转换的十六进制数，最多 10 位，不分大小写，负数用补码",
        "把十六进制数转换成十进制数。",
        Call::Each(|a| bases::convert(a, Some(Hex), None)),
    )
    .with(NO_RANGES),
    func(
        "HEX2OCT",
        Engineering,
        "number 要转换的十六进制数，最多 10 位，不分大小写，负数用补码|[places] 结果的位数，不足时前面补 0；省略时用最少的位数；负数总是 10 位",
        "把十六进制数转换成八进制数。",
        Call::Each(|a| bases::convert(a, Some(Hex), Some(Oct))),
    )
    .with(NO_RANGES),
    func(
        "IMABS",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的绝对值，也叫模。",
        Call::Each(|a| Ok(number(argument(a, 0)?.abs()))),
    )
    .with(NO_RANGES),
    func(
        "IMAGINARY",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的虚部。",
        Call::Each(|a| Ok(number(argument(a, 0)?.im))),
    )
    .with(NO_RANGES),
    func(
        "IMARGUMENT",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的辐角，用弧度表示。",
        Call::Each(|a| Ok(number(argument(a, 0)?.angle()?))),
    )
    .with(NO_RANGES),
    func(
        "IMCONJUGATE",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的共轭复数，即虚部变号。",
        Call::Each(|a| complex::map(a, complex::conjugate)),
    )
    .with(NO_RANGES),
    func(
        "IMCOS",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的余弦值。",
        Call::Each(|a| complex::map(a, complex::cos)),
    )
    .with(NO_RANGES),
    func(
        "IMCOSH",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的双曲余弦值。",
        Call::Each(|a| complex::map(a, complex::cosh)),
    )
    .with(NEW),
    func(
        "IMCOT",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的余切值。",
        Call::Each(|a| complex::map(a, complex::cot)),
    )
    .with(NEW),
    func(
        "IMCSC",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的余割值。",
        Call::Each(|a| complex::map(a, complex::csc)),
    )
    .with(NEW),
    func(
        "IMCSCH",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的双曲余割值。",
        Call::Each(|a| complex::map(a, complex::csch)),
    )
    .with(NEW),
    func(
        "IMDIV",
        Engineering,
        "inumber1 被除的复数|inumber2 除数，也是复数",
        "返回两个复数的商。",
        Call::Each(complex::div),
    )
    .with(NO_RANGES),
    func(
        "IMEXP",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回 e 的复数次幂。",
        Call::Each(|a| complex::map(a, complex::exp)),
    )
    .with(NO_RANGES),
    func(
        "IMLN",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的自然对数。",
        Call::Each(|a| complex::map(a, complex::ln)),
    )
    .with(NO_RANGES),
    func(
        "IMLOG10",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数以 10 为底的对数。",
        Call::Each(|a| complex::map(a, complex::log10)),
    )
    .with(NO_RANGES),
    func(
        "IMLOG2",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数以 2 为底的对数。",
        Call::Each(|a| complex::map(a, complex::log2)),
    )
    .with(NO_RANGES),
    func(
        "IMPOWER",
        Engineering,
        "inumber 底数，是复数|number 指数，可以是小数或负数",
        "返回复数的乘幂。",
        Call::Each(complex::power),
    )
    .with(NO_RANGES),
    func(
        "IMPRODUCT",
        Engineering,
        "inumber1 要相乘的复数或区域|[inumber2] 更多要相乘的复数或区域|...",
        "返回所有复数的乘积。",
        Call::Mixed("r", complex::product),
    ),
    func(
        "IMREAL",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的实部。",
        Call::Each(|a| Ok(number(argument(a, 0)?.re))),
    )
    .with(NO_RANGES),
    func(
        "IMSEC",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的正割值。",
        Call::Each(|a| complex::map(a, complex::sec)),
    )
    .with(NEW),
    func(
        "IMSECH",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的双曲正割值。",
        Call::Each(|a| complex::map(a, complex::sech)),
    )
    .with(NEW),
    func(
        "IMSIN",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的正弦值。",
        Call::Each(|a| complex::map(a, complex::sin)),
    )
    .with(NO_RANGES),
    func(
        "IMSINH",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的双曲正弦值。",
        Call::Each(|a| complex::map(a, complex::sinh)),
    )
    .with(NEW),
    func(
        "IMSQRT",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的平方根。",
        Call::Each(|a| complex::map(a, complex::sqrt)),
    )
    .with(NO_RANGES),
    func(
        "IMSUB",
        Engineering,
        "inumber1 被减的复数|inumber2 减去的复数",
        "返回两个复数的差。",
        Call::Each(complex::sub),
    )
    .with(NO_RANGES),
    func(
        "IMSUM",
        Engineering,
        "inumber1 要相加的复数或区域|[inumber2] 更多要相加的复数或区域|...",
        "返回所有复数的和。",
        Call::Mixed("r", complex::sum),
    ),
    func(
        "IMTAN",
        Engineering,
        "inumber 复数，如 \"3+4i\"，虚数单位用 i 或 j 都行",
        "返回复数的正切值。",
        Call::Each(|a| complex::map(a, complex::tan)),
    )
    .with(NEW),
    func(
        "OCT2BIN",
        Engineering,
        "number 要转换的八进制数，最多 10 位，负数用补码|[places] 结果的位数，不足时前面补 0；省略时用最少的位数；负数总是 10 位",
        "把八进制数转换成二进制数。",
        Call::Each(|a| bases::convert(a, Some(Oct), Some(Bin))),
    )
    .with(NO_RANGES),
    func(
        "OCT2DEC",
        Engineering,
        "number 要转换的八进制数，最多 10 位，负数用补码",
        "把八进制数转换成十进制数。",
        Call::Each(|a| bases::convert(a, Some(Oct), None)),
    )
    .with(NO_RANGES),
    func(
        "OCT2HEX",
        Engineering,
        "number 要转换的八进制数，最多 10 位，负数用补码|[places] 结果的位数，不足时前面补 0；省略时用最少的位数；负数总是 10 位",
        "把八进制数转换成十六进制数。",
        Call::Each(|a| bases::convert(a, Some(Oct), Some(Hex))),
    )
    .with(NO_RANGES),
];

fn truth(is: bool) -> Res<Value> {
    Ok(Value::Number(f64::from(u8::from(is))))
}

fn erf(a: &Args) -> Res<Value> {
    let from = num(a, 0)?;
    Ok(number(if a.given(1) {
        bessel::erf_between(from, num(a, 1)?)
    } else {
        libm::erf(from)
    }))
}
