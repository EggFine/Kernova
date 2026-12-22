//! 日期与时间.

mod spans;
mod weeks;

use super::{Args, Call, Category::*, Func, HIDDEN, NEW, NO_RANGES, VOLATILE, func};
use crate::format::{LAST_DAY, clock, days_in_month, month_start, serial_to_date};
use crate::formula::text_value::date_in;
use crate::formula::value::Res;
use crate::{CellError, Value};

pub(super) const FUNCS: &[Func] = &[
    func(
        "DATE",
        DateTime,
        "year 年，小于 1900 时会加上 1900|month 月，可以超过 12 或小于 1|day 日，可以超过当月天数或小于 1",
        "由年、月、日返回代表这个日期的序列号。",
        Call::Each(date),
    ),
    func(
        "DATEDIF",
        DateTime,
        "start_date 开始日期|end_date 结束日期，不能早于开始日期|unit 要算什么：\"Y\" 整年数，\"M\" 整月数，\"D\" 天数，\"YM\" 不计年的整月数，\"YD\" 不计年的天数，\"MD\" 不计年和月的天数",
        "计算两个日期之间相隔的整年数、整月数或天数。",
        Call::Each(spans::datedif),
    ),
    func(
        "DATESTRING",
        DateTime,
        "serial_number 日期",
        "把日期写成“24年01月15日”这样的文本。",
        Call::Each(|a| {
            let (year, month, day) = parts(a, 0)?;
            Ok(format!("{:02}年{month:02}月{day:02}日", year % 100).into())
        }),
    )
    .with(HIDDEN),
    func(
        "DATEVALUE",
        DateTime,
        "date_text 写成文本的日期，如 \"2024/1/15\"、\"2024年1月15日\"；没有写年时算今年",
        "把写成文本的日期换成序列号，不计其中的时间。",
        Call::Each(|a| Ok(written_date(a)?.floor().into())),
    ),
    func(
        "DAY",
        DateTime,
        "serial_number 日期",
        "返回日期是一个月中的第几天，1 到 31。",
        Call::Each(|a| Ok(f64::from(parts(a, 0)?.2).into())),
    ),
    func(
        "DAYS",
        DateTime,
        "end_date 结束日期|start_date 开始日期",
        "返回两个日期之间的天数，结束日期较早时是负数。",
        Call::Each(|a| {
            let (end, start) = (a.day(0)?, a.day(1)?);
            Ok((end - start).into())
        }),
    )
    .with(NEW),
    func(
        "DAYS360",
        DateTime,
        "start_date 开始日期|end_date 结束日期|[method] FALSE 或省略用美国算法，TRUE 用欧洲算法",
        "按一年 360 天、每月 30 天，计算两个日期之间的天数。",
        Call::Each(spans::days360),
    ),
    func(
        "EDATE",
        DateTime,
        "start_date 开始日期|months 之后几个月，负数为之前",
        "返回若干个月之前或之后的同一天，那个月没有这一天时是月末。",
        Call::Each(|a| {
            let (year, month, day) = months_from(a)?;
            let day = day.min(days_in_month(year, month));
            in_calendar(month_start(year, month) + f64::from(day) - 1.0)
        }),
    )
    .with(NO_RANGES),
    func(
        "EOMONTH",
        DateTime,
        "start_date 开始日期|months 之后几个月，负数为之前，0 为当月",
        "返回若干个月之前或之后那个月的最后一天。",
        Call::Each(|a| {
            let (year, month, _) = months_from(a)?;
            in_calendar(month_start(year, month) + f64::from(days_in_month(year, month)) - 1.0)
        }),
    )
    .with(NO_RANGES),
    func(
        "HOUR",
        DateTime,
        "serial_number 时间，或带时间的日期",
        "返回时间的小时数，0 到 23。",
        Call::Each(|a| Ok(((seconds(a)? / 3600) as f64).into())),
    ),
    func(
        "ISOWEEKNUM",
        DateTime,
        "date 日期",
        "返回日期在一年中的第几个 ISO 周：星期一开始，有星期四的那一周才算这一年的。",
        Call::Each(|a| Ok(weeks::iso_week(a.day(0)?).into())),
    )
    .with(NEW),
    func(
        "MINUTE",
        DateTime,
        "serial_number 时间，或带时间的日期",
        "返回时间的分钟数，0 到 59。",
        Call::Each(|a| Ok(((seconds(a)? / 60 % 60) as f64).into())),
    ),
    func(
        "MONTH",
        DateTime,
        "serial_number 日期",
        "返回日期的月份，1（一月）到 12（十二月）。",
        Call::Each(|a| Ok(f64::from(parts(a, 0)?.1).into())),
    ),
    func(
        "NETWORKDAYS",
        DateTime,
        "start_date 开始日期|end_date 结束日期|[holidays] 不上班的节假日，一个区域或数组",
        "返回两个日期之间的工作日天数，两头都算，不算星期六、星期日和节假日。",
        Call::Mixed("vvr", weeks::networkdays),
    )
    .with(NO_RANGES),
    func(
        "NETWORKDAYS.INTL",
        DateTime,
        "start_date 开始日期|end_date 结束日期|[weekend] 哪几天是周末：1 或省略为星期六、日，2 为星期日、一，依此到 7 为星期五、六；11 到 17 为只有星期日到只有星期六；或七个 0 和 1 的文本，从星期一起，1 为休息|[holidays] 不上班的节假日，一个区域或数组",
        "返回两个日期之间的工作日天数，周末是哪几天可以自己定。",
        Call::Mixed("vvvr", weeks::networkdays_intl),
    )
    .with(NO_RANGES),
    func(
        "NOW",
        DateTime,
        "",
        "返回现在的日期和时间，每次重新计算时更新。",
        Call::EachIn(|calc, _| Ok(calc.book.now.into())),
    )
    .with(VOLATILE),
    func(
        "SECOND",
        DateTime,
        "serial_number 时间，或带时间的日期",
        "返回时间的秒数，0 到 59。",
        Call::Each(|a| Ok(((seconds(a)? % 60) as f64).into())),
    ),
    func(
        "TIME",
        DateTime,
        "hour 小时，0 到 32767，超过 23 时只留下除以 24 的余数|minute 分钟，0 到 32767|second 秒，0 到 32767",
        "由时、分、秒返回代表这个时间的小数，0 到 0.99998843。",
        Call::Each(time),
    ),
    func(
        "TIMEVALUE",
        DateTime,
        "time_text 写成文本的时间，如 \"8:30\"、\"下午8:30\"",
        "把写成文本的时间换成代表它的小数，不计其中的日期。",
        Call::Each(|a| {
            let serial = written_date(a)?;
            Ok((serial - serial.floor()).into())
        }),
    ),
    func(
        "TODAY",
        DateTime,
        "",
        "返回今天的日期，每次重新计算时更新。",
        Call::EachIn(|calc, _| Ok(calc.book.now.floor().into())),
    )
    .with(VOLATILE),
    func(
        "WEEKDAY",
        DateTime,
        "serial_number 日期|[return_type] 从哪天数起：1 或省略为星期日 1 到星期六 7，2 为星期一 1 到星期日 7，3 为星期一 0 到星期日 6，11 到 17 为星期一到星期日各为第 1 天",
        "返回日期是星期几，用数字表示。",
        Call::Each(weeks::weekday),
    ),
    func(
        "WEEKNUM",
        DateTime,
        "serial_number 日期|[return_type] 一周从哪天开始：1 或省略为星期日，2 为星期一，11 到 17 为星期一到星期日，21 为按 ISO 周",
        "返回日期在一年中的第几周，有 1 月 1 日的那一周是第 1 周。",
        Call::Each(weeks::weeknum),
    )
    .with(NO_RANGES),
    func(
        "WORKDAY",
        DateTime,
        "start_date 开始日期|days 之后几个工作日，负数为之前|[holidays] 不上班的节假日，一个区域或数组",
        "返回若干个工作日之前或之后的日期，不算星期六、星期日和节假日。",
        Call::Mixed("vvr", weeks::workday),
    )
    .with(NO_RANGES),
    func(
        "WORKDAY.INTL",
        DateTime,
        "start_date 开始日期|days 之后几个工作日，负数为之前|[weekend] 哪几天是周末：1 或省略为星期六、日，2 为星期日、一，依此到 7 为星期五、六；11 到 17 为只有星期日到只有星期六；或七个 0 和 1 的文本，从星期一起，1 为休息|[holidays] 不上班的节假日，一个区域或数组",
        "返回若干个工作日之前或之后的日期，周末是哪几天可以自己定。",
        Call::Mixed("vvvr", weeks::workday_intl),
    )
    .with(NO_RANGES),
    func(
        "YEAR",
        DateTime,
        "serial_number 日期",
        "返回日期的年份，1900 到 9999。",
        Call::Each(|a| Ok((parts(a, 0)?.0 as f64).into())),
    ),
    func(
        "YEARFRAC",
        DateTime,
        "start_date 开始日期|end_date 结束日期|[basis] 日计数基准：0 或省略为美国 30/360，1 实际/实际，2 实际/360，3 实际/365，4 欧洲 30/360",
        "返回两个日期之间的天数占一年的几分之几。",
        Call::Each(spans::yearfrac),
    )
    .with(NO_RANGES),
];

/// The day and the second of a date and time, to the nearest second:
/// Excel's DAY and HOUR both take 23:59:59.9 for the next day's midnight.
fn to_the_second(a: &Args, i: usize) -> Res<(f64, u64)> {
    let serial = a.num(i)?;
    serial_to_date(serial).ok_or(CellError::Num)?;
    Ok(clock(serial, 0))
}

/// The year, month and day of an argument.
fn parts(a: &Args, i: usize) -> Res<(i64, u32, u32)> {
    let (day, _) = to_the_second(a, i)?;
    serial_to_date(day).ok_or(CellError::Num)
}

/// The seconds since midnight of the first argument.
fn seconds(a: &Args) -> Res<u64> {
    to_the_second(a, 0).map(|(_, second)| second)
}

/// A day for the functions that came with the Analysis ToolPak, which do
/// not take a logical value for one.
fn plain_day(value: &Value) -> Res<f64> {
    if matches!(value, Value::Bool(_)) {
        return Err(CellError::Value);
    }
    Args::new(std::slice::from_ref(value), 0).day(0)
}

/// A serial number as a result, if the calendar has it.
fn in_calendar(serial: f64) -> Res<Value> {
    if (0.0..=LAST_DAY).contains(&serial) {
        Ok(serial.into())
    } else {
        Err(CellError::Num)
    }
}

/// The furthest from 0 that DATE's months and days, and TIME's parts, are
/// taken.
const FURTHEST: f64 = 32_767.0;

fn date(a: &Args) -> Res<Value> {
    // These are cut down and not towards zero, unlike nearly all others.
    let (mut year, month, mut day) = (a.num(0)?.floor(), a.num(1)?.floor(), a.num(2)?.floor());
    if !(-FURTHEST..FURTHEST).contains(&month) {
        return Err(CellError::Num);
    }
    if year < 1900.0 {
        year += 1900.0;
    }
    // Excel stops counting where its whole numbers end, and wraps below.
    day = if day < -FURTHEST - 1.0 {
        FURTHEST
    } else {
        day.min(FURTHEST)
    };
    let months = year.min(10_000.0) * 12.0 + month - 1.0;
    if months < 12.0 {
        return Err(CellError::Num);
    }
    let months = months as i64;
    in_calendar(month_start(months / 12, (months % 12) as u32 + 1) + day - 1.0)
}

fn time(a: &Args) -> Res<Value> {
    let mut total = 0.0;
    for (i, unit) in [3600.0, 60.0, 1.0].into_iter().enumerate() {
        let part = a.num(i)?.floor();
        if part.abs() > FURTHEST {
            return Err(CellError::Num);
        }
        total += part * unit;
    }
    if total < 0.0 {
        return Err(CellError::Num);
    }
    Ok((total % 86_400.0 / 86_400.0).into())
}

/// The date and time the first argument writes; only text will do.
fn written_date(a: &Args) -> Res<f64> {
    match a.value(0) {
        Value::Text(text) => date_in(text).ok_or(CellError::Value),
        Value::Error(error) => Err(*error),
        _ => Err(CellError::Value),
    }
}

/// The year and month some months after a date, and the date's day.
fn months_from(a: &Args) -> Res<(i64, u32, u32)> {
    let start = plain_day(a.value(0))?;
    let months = a.int(1)?;
    let (year, month, day) = serial_to_date(start).ok_or(CellError::Num)?;
    // No further than the calendar is long.
    if months.abs() > 120_000.0 {
        return Err(CellError::Num);
    }
    let months = year * 12 + i64::from(month) - 1 + months as i64;
    let year = months.div_euclid(12);
    if !(1900..=9999).contains(&year) {
        return Err(CellError::Num);
    }
    Ok((year, months.rem_euclid(12) as u32 + 1, day))
}
