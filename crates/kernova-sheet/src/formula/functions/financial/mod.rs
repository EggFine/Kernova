//! 财务.
//!
//! Where Excel's answer does not follow from its help, it was taken from
//! the answers of Excel 2010 that the ExcelFinancialFunctions project
//! recorded for its tests, and from Microsoft's notes on how Office differs
//! from ISO/IEC 29500 (MS-OI29500).

mod annuity;
mod bonds;
mod coupons;
mod days;
mod depreciation;
mod flows;
mod odd;
mod rates;

use super::{Args, Call, Category::*, Func, NEW, NO_RANGES, func};
use crate::formula::value::{Res, Val};
use crate::{CellError, Value};
use days::{Basis, Day};

pub(super) const FUNCS: &[Func] = &[
    func(
        "ACCRINT",
        Financial,
        "issue 发行日|first_interest 首次付息日|settlement 结算日，即买入证券的日期|rate 年票息率|par 票面值，留空为 1000|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360|[calc_method] TRUE 或省略从发行日算起，FALSE 不计中间完整的付息期",
        "返回定期付息证券到结算日为止的应计利息。",
        Call::Each(|a| checked(a, 7, bonds::accrint)),
    )
    .with(NO_RANGES),
    func(
        "ACCRINTM",
        Financial,
        "issue 发行日|settlement 到期日|rate 年票息率|[par] 票面值，省略为 1000|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回到期一次付息的证券的应计利息。",
        Call::Each(|a| checked(a, ALL, bonds::accrintm)),
    )
    .with(NO_RANGES),
    func(
        "AMORDEGRC",
        Financial,
        "cost 资产原值|date_purchased 购买日期|first_period 第一个期间的结束日期|salvage 残值|period 要计算的期间，0 为第一个|rate 年折旧率|[basis] 日计数基准：0 或省略为美国 30/360，1 实际，3 一年 365 天，4 欧洲 30/360",
        "按法国会计制度，用随资产寿命加大的折旧系数计算一个期间的折旧额，结果取整。",
        Call::Each(|a| checked(a, ALL, depreciation::amor_degrc)),
    )
    .with(NO_RANGES),
    func(
        "AMORLINC",
        Financial,
        "cost 资产原值|date_purchased 购买日期|first_period 第一个期间的结束日期|salvage 残值|period 要计算的期间，0 为第一个|rate 年折旧率|[basis] 日计数基准：0 或省略为美国 30/360，1 实际，3 一年 365 天，4 欧洲 30/360",
        "按法国会计制度，用直线法计算一个期间的折旧额，期间中途购买的按天数折算。",
        Call::Each(|a| checked(a, ALL, depreciation::amor_linc)),
    )
    .with(NO_RANGES),
    func(
        "COUPDAYBS",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回从付息期开始到结算日的天数。",
        Call::Each(|a| checked(a, ALL, coupons::coup_day_bs)),
    )
    .with(NO_RANGES),
    func(
        "COUPDAYS",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回结算日所在付息期的天数。",
        Call::Each(|a| checked(a, ALL, coupons::coup_days)),
    )
    .with(NO_RANGES),
    func(
        "COUPDAYSNC",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回从结算日到下一个付息日的天数。",
        Call::Each(|a| checked(a, ALL, coupons::coup_days_nc)),
    )
    .with(NO_RANGES),
    func(
        "COUPNCD",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准，0 到 4，不影响结果",
        "返回结算日之后的下一个付息日。",
        Call::Each(|a| checked(a, ALL, coupons::coup_ncd)),
    )
    .with(NO_RANGES),
    func(
        "COUPNUM",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准，0 到 4，不影响结果",
        "返回结算日之后到到期日为止还要付息的次数。",
        Call::Each(|a| checked(a, ALL, coupons::coup_num)),
    )
    .with(NO_RANGES),
    func(
        "COUPPCD",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准，0 到 4，不影响结果",
        "返回结算日当天或之前最近的一个付息日。",
        Call::Each(|a| checked(a, ALL, coupons::coup_pcd)),
    )
    .with(NO_RANGES),
    func(
        "CUMIPMT",
        Financial,
        "rate 每期利率|nper 付款总期数|pv 贷款额|start_period 从第几期开始，最小为 1|end_period 到第几期为止|type 0 期末付款，1 期初付款",
        "返回一笔贷款在几期之间一共付的利息。",
        Call::Each(|a| checked(a, ALL, annuity::cum_ipmt)),
    )
    .with(NO_RANGES),
    func(
        "CUMPRINC",
        Financial,
        "rate 每期利率|nper 付款总期数|pv 贷款额|start_period 从第几期开始，最小为 1|end_period 到第几期为止|type 0 期末付款，1 期初付款",
        "返回一笔贷款在几期之间一共还的本金。",
        Call::Each(|a| checked(a, ALL, annuity::cum_princ)),
    )
    .with(NO_RANGES),
    func(
        "DB",
        Financial,
        "cost 资产原值|salvage 残值|life 折旧期数，即使用寿命|period 要计算第几期，单位和 life 相同|[month] 第一年的月数，省略为 12",
        "用固定余额递减法计算资产在一个期间的折旧额。",
        Call::Each(depreciation::db),
    ),
    func(
        "DDB",
        Financial,
        "cost 资产原值|salvage 残值，可以是 0|life 折旧期数，即使用寿命|period 要计算第几期，单位和 life 相同|[factor] 余额递减的倍数，省略为 2，即双倍余额递减",
        "用双倍余额递减法或指定倍数的余额递减法计算资产在一个期间的折旧额。",
        Call::Each(depreciation::ddb),
    ),
    func(
        "DISC",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|pr 每 100 元面值的价格|redemption 每 100 元面值的清偿价值|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回贴现证券的贴现率。",
        Call::Each(|a| checked(a, ALL, bonds::disc)),
    )
    .with(NO_RANGES),
    func(
        "DOLLARDE",
        Financial,
        "fractional_dollar 用分数表示的价格，如 1.02 表示 1 又 2/16|fraction 分数的分母，如 16",
        "把用分数表示的价格换算成小数。",
        Call::Each(|a| checked(a, ALL, bonds::dollar_de)),
    )
    .with(NO_RANGES),
    func(
        "DOLLARFR",
        Financial,
        "decimal_dollar 用小数表示的价格|fraction 分数的分母，如 16",
        "把用小数表示的价格换算成分数，如分母为 16 时 1.125 换算成 1.02。",
        Call::Each(|a| checked(a, ALL, bonds::dollar_fr)),
    )
    .with(NO_RANGES),
    func(
        "DURATION",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|coupon 年票息率|yld 年收益率|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回定期付息证券的麦考利久期，单位是年。",
        Call::Each(|a| checked(a, ALL, bonds::duration)),
    )
    .with(NO_RANGES),
    func(
        "EFFECT",
        Financial,
        "nominal_rate 名义年利率|npery 每年计复利的次数",
        "由名义年利率和每年计复利的次数，计算实际年利率。",
        Call::Each(|a| checked(a, ALL, annuity::effect)),
    )
    .with(NO_RANGES),
    func(
        "FV",
        Financial,
        "rate 每期利率|nper 付款总期数|pmt 每期付款额，付出为负|[pv] 现值，省略为 0|[type] 0 或省略为期末付款，1 期初付款",
        "按固定利率和等额分期付款，计算一项投资的未来值。",
        Call::Each(annuity::fv),
    ),
    func(
        "FVSCHEDULE",
        Financial,
        "principal 本金|schedule 各期利率组成的区域或数组，空白格算 0",
        "计算本金按一系列各不相同的利率计复利之后的未来值。",
        Call::Mixed("vr", |calc, a| Val::from(flows::fv_schedule(calc, a))),
    )
    .with(NO_RANGES),
    func(
        "INTRATE",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|investment 投资额|redemption 到期收回的金额|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回一次性投资的证券的年利率。",
        Call::Each(|a| checked(a, ALL, bonds::int_rate)),
    )
    .with(NO_RANGES),
    func(
        "IPMT",
        Financial,
        "rate 每期利率|per 要计算第几期，从 1 到 nper|nper 付款总期数|pv 现值，即贷款额|[fv] 最后一次付款后的余额，省略为 0|[type] 0 或省略为期末付款，1 期初付款",
        "按固定利率和等额分期付款，计算其中一期付的利息。",
        Call::Each(annuity::ipmt),
    ),
    func(
        "IRR",
        Financial,
        "values 按时间顺序的现金流，付出为负、收入为正，至少各有一个|[guess] 对结果的估计，省略为 0.1",
        "返回一系列定期发生的现金流的内部收益率。",
        Call::Mixed("rv", |calc, a| Val::from(flows::irr(calc, a))),
    ),
    func(
        "ISPMT",
        Financial,
        "rate 每期利率|per 要计算第几期，从 0 数起|nper 付款总期数|pv 现值，即贷款额",
        "计算等额还本的贷款在一期中付的利息。",
        Call::Each(annuity::ispmt),
    ),
    func(
        "MDURATION",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|coupon 年票息率|yld 年收益率|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回面值 100 元的证券的修正久期，即收益率变动时价格的敏感程度。",
        Call::Each(|a| checked(a, ALL, bonds::mduration)),
    )
    .with(NO_RANGES),
    func(
        "MIRR",
        Financial,
        "values 按时间顺序的现金流，付出为负、收入为正，至少各有一个|finance_rate 投入资金要付的利率|reinvest_rate 收入再投资得到的利率",
        "返回考虑了融资成本和再投资收益的修正内部收益率。",
        Call::Mixed("rvv", |calc, a| Val::from(flows::mirr(calc, a))),
    ),
    func(
        "NOMINAL",
        Financial,
        "effect_rate 实际年利率|npery 每年计复利的次数",
        "由实际年利率和每年计复利的次数，计算名义年利率。",
        Call::Each(|a| checked(a, ALL, annuity::nominal)),
    )
    .with(NO_RANGES),
    func(
        "NPER",
        Financial,
        "rate 每期利率|pmt 每期付款额|pv 现值，即贷款额|[fv] 最后一次付款后的余额，省略为 0|[type] 0 或省略为期末付款，1 期初付款",
        "按固定利率和等额分期付款，计算需要的期数。",
        Call::Each(annuity::nper),
    ),
    func(
        "NPV",
        Financial,
        "rate 每期贴现率|value1 第 1 期末的现金流，或按时间顺序排列现金流的区域|[value2] 之后各期的现金流|...",
        "按贴现率计算一系列定期发生的现金流的净现值，第一笔算在第 1 期末。",
        Call::Mixed("vr", |calc, a| Val::from(flows::npv(calc, a))),
    ),
    func(
        "ODDFPRICE",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|issue 发行日|first_coupon 首次付息日|rate 年票息率|yld 年收益率|redemption 每 100 元面值的清偿价值|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回首个付息期长短不一的证券每 100 元面值的价格。",
        Call::Each(|a| checked(a, ALL, odd::oddf_price)),
    )
    .with(NO_RANGES),
    func(
        "ODDFYIELD",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|issue 发行日|first_coupon 首次付息日|rate 年票息率|pr 每 100 元面值的价格|redemption 每 100 元面值的清偿价值|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回首个付息期长短不一的证券的年收益率。",
        Call::Each(|a| checked(a, ALL, odd::oddf_yield)),
    )
    .with(NO_RANGES),
    func(
        "ODDLPRICE",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|last_interest 结算日之前的最后付息日|rate 年票息率|yld 年收益率|redemption 每 100 元面值的清偿价值|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回最后一个付息期长短不一的证券每 100 元面值的价格。",
        Call::Each(|a| checked(a, ALL, odd::oddl_price)),
    )
    .with(NO_RANGES),
    func(
        "ODDLYIELD",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|last_interest 结算日之前的最后付息日|rate 年票息率|pr 每 100 元面值的价格|redemption 每 100 元面值的清偿价值|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回最后一个付息期长短不一的证券的年收益率。",
        Call::Each(|a| checked(a, ALL, odd::oddl_yield)),
    )
    .with(NO_RANGES),
    func(
        "PDURATION",
        Financial,
        "rate 每期利率|pv 投资的现值|fv 想达到的未来值",
        "返回一项投资达到指定价值需要的期数。",
        Call::Each(annuity::pduration),
    )
    .with(NEW),
    func(
        "PMT",
        Financial,
        "rate 每期利率|nper 付款总期数|pv 现值，即贷款额|[fv] 最后一次付款后的余额，省略为 0|[type] 0 或省略为期末付款，1 期初付款",
        "按固定利率和等额分期付款，计算贷款每期的付款额。",
        Call::Each(annuity::pmt),
    ),
    func(
        "PPMT",
        Financial,
        "rate 每期利率|per 要计算第几期，从 1 到 nper|nper 付款总期数|pv 现值，即贷款额|[fv] 最后一次付款后的余额，省略为 0|[type] 0 或省略为期末付款，1 期初付款",
        "按固定利率和等额分期付款，计算其中一期还的本金。",
        Call::Each(annuity::ppmt),
    ),
    func(
        "PRICE",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|rate 年票息率|yld 年收益率|redemption 每 100 元面值的清偿价值|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回定期付息证券每 100 元面值的价格，不含应计利息。",
        Call::Each(|a| checked(a, ALL, bonds::price)),
    )
    .with(NO_RANGES),
    func(
        "PRICEDISC",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|discount 贴现率|redemption 每 100 元面值的清偿价值|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回贴现证券每 100 元面值的价格。",
        Call::Each(|a| checked(a, ALL, bonds::price_disc)),
    )
    .with(NO_RANGES),
    func(
        "PRICEMAT",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|issue 发行日|rate 发行时的利率|yld 年收益率|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回到期付息的证券每 100 元面值的价格。",
        Call::Each(|a| checked(a, ALL, bonds::price_mat)),
    )
    .with(NO_RANGES),
    func(
        "PV",
        Financial,
        "rate 每期利率|nper 付款总期数|pmt 每期付款额|[fv] 最后一次付款后的余额，省略为 0|[type] 0 或省略为期末付款，1 期初付款",
        "按固定利率和等额分期付款，计算一项投资或贷款的现值。",
        Call::Each(annuity::pv),
    ),
    func(
        "RATE",
        Financial,
        "nper 付款总期数|pmt 每期付款额|pv 现值，即贷款额|[fv] 最后一次付款后的余额，省略为 0|[type] 0 或省略为期末付款，1 期初付款|[guess] 对结果的估计，省略为 0.1",
        "返回等额分期付款的每期利率。",
        Call::Each(annuity::rate),
    ),
    func(
        "RECEIVED",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|investment 投资额|discount 贴现率|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回一次性投资的证券到期收回的金额。",
        Call::Each(|a| checked(a, ALL, bonds::received)),
    )
    .with(NO_RANGES),
    func(
        "RRI",
        Financial,
        "nper 投资的期数|pv 投资的现值|fv 投资的未来值",
        "返回一项投资从现值增长到未来值的每期等效利率。",
        Call::Each(annuity::rri),
    )
    .with(NEW),
    func(
        "SLN",
        Financial,
        "cost 资产原值|salvage 残值|life 折旧期数，即使用寿命",
        "返回资产用直线法计算的每期折旧额。",
        Call::Each(depreciation::sln),
    ),
    func(
        "SYD",
        Financial,
        "cost 资产原值|salvage 残值|life 折旧期数，即使用寿命|per 要计算第几期，单位和 life 相同",
        "用年数总和法计算资产在一个期间的折旧额。",
        Call::Each(depreciation::syd),
    ),
    func(
        "TBILLEQ",
        Financial,
        "settlement 结算日，即买入国库券的日期|maturity 到期日，不超过结算日之后一年|discount 国库券的贴现率",
        "返回国库券的债券等效收益率。",
        Call::Each(|a| checked(a, ALL, bonds::tbill_eq)),
    )
    .with(NO_RANGES),
    func(
        "TBILLPRICE",
        Financial,
        "settlement 结算日，即买入国库券的日期|maturity 到期日，不超过结算日之后一年|discount 国库券的贴现率",
        "返回国库券每 100 元面值的价格。",
        Call::Each(|a| checked(a, ALL, bonds::tbill_price)),
    )
    .with(NO_RANGES),
    func(
        "TBILLYIELD",
        Financial,
        "settlement 结算日，即买入国库券的日期|maturity 到期日，不超过结算日之后一年|pr 每 100 元面值的价格",
        "返回国库券的收益率。",
        Call::Each(|a| checked(a, ALL, bonds::tbill_yield)),
    )
    .with(NO_RANGES),
    func(
        "VDB",
        Financial,
        "cost 资产原值|salvage 残值，可以是 0|life 折旧期数，即使用寿命|start_period 从何时开始，单位和 life 相同|end_period 到何时为止|[factor] 余额递减的倍数，省略为 2，即双倍余额递减|[no_switch] TRUE 始终用余额递减法，FALSE 或省略在直线法折旧更多时改用直线法",
        "用余额递减法计算资产在任意一段时间内的折旧额，可以不足一期。",
        Call::Each(depreciation::vdb),
    ),
    func(
        "XIRR",
        Financial,
        "values 现金流，付出为负、收入为正，至少各有一个|dates 各笔现金流的日期|[guess] 对结果的估计，省略为 0.1",
        "返回一系列在给定日期发生、不必定期的现金流的内部收益率，按年计。",
        Call::Mixed("rrv", |calc, a| Val::from(flows::xirr(calc, a))),
    )
    .with(NO_RANGES),
    func(
        "XNPV",
        Financial,
        "rate 年贴现率，必须大于 0|values 现金流|dates 各笔现金流的日期，都不早于第一笔",
        "返回一系列在给定日期发生、不必定期的现金流的净现值。",
        Call::Mixed("vrr", |calc, a| Val::from(flows::xnpv(calc, a))),
    )
    .with(NO_RANGES),
    func(
        "YIELD",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|rate 年票息率|pr 每 100 元面值的价格|redemption 每 100 元面值的清偿价值|frequency 每年付息次数：1、2 或 4|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回定期付息证券的年收益率。",
        Call::Each(|a| checked(a, ALL, bonds::yield_)),
    )
    .with(NO_RANGES),
    func(
        "YIELDDISC",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|pr 每 100 元面值的价格|redemption 每 100 元面值的清偿价值|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回贴现证券的年收益率。",
        Call::Each(|a| checked(a, ALL, bonds::yield_disc)),
    )
    .with(NO_RANGES),
    func(
        "YIELDMAT",
        Financial,
        "settlement 结算日，即买入证券的日期|maturity 到期日|issue 发行日|rate 发行时的利率|pr 每 100 元面值的价格|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回到期付息的证券的年收益率。",
        Call::Each(|a| checked(a, ALL, bonds::yield_mat)),
    )
    .with(NO_RANGES),
];

/// For [`checked`]: every argument is a number.
const ALL: usize = usize::MAX;

/// Calls a function of the Analysis ToolPak. These look at their arguments
/// before they calculate anything, so an error or text among them comes
/// before any `#NUM!`; and where a number is due (the first `numbers`
/// arguments) they do not take a logical value for one.
fn checked(a: &Args, numbers: usize, f: fn(&Args) -> Res<Value>) -> Res<Value> {
    for i in 0..a.len() {
        match a.value(i) {
            Value::Error(error) => return Err(*error),
            Value::Bool(_) if i < numbers => return Err(CellError::Value),
            Value::Text(_) if i < numbers => {
                a.num(i)?;
            }
            _ => {}
        }
    }
    f(a)
}

fn day(a: &Args, i: usize) -> Res<Day> {
    Day::new(a.num(i)?)
}

/// Coupons paid each year: 1, 2 or 4.
fn frequency(a: &Args, i: usize) -> Res<f64> {
    let frequency = a.int(i)?;
    if [1.0, 2.0, 4.0].contains(&frequency) {
        Ok(frequency)
    } else {
        Err(CellError::Num)
    }
}

fn basis(a: &Args, i: usize) -> Res<Basis> {
    Basis::new(a.num_or(i, 0.0)?)
}

fn positive(a: &Args, i: usize) -> Res<f64> {
    let x = a.num(i)?;
    if x > 0.0 { Ok(x) } else { Err(CellError::Num) }
}

/// A number above 0, or `default` for an argument left out in any way.
fn positive_or(a: &Args, i: usize, default: f64) -> Res<f64> {
    if a.given(i) {
        positive(a, i)
    } else {
        Ok(default)
    }
}

fn zero_or_more(a: &Args, i: usize) -> Res<f64> {
    let x = a.num(i)?;
    if x >= 0.0 { Ok(x) } else { Err(CellError::Num) }
}
