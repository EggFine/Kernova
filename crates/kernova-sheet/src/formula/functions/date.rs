//! 日期与时间.

use super::{Args, Call, Category::*, Func, func};
use crate::format::{date_to_serial, serial_to_date};
use crate::formula::value::Res;
use crate::{CellError, Value};

pub(super) const FUNCS: &[Func] = &[
    func(
        "DATE",
        DateTime,
        "year 年|month 月，可以超过 12 或小于 1|day 日，可以超过当月天数或小于 1",
        "由年、月、日返回代表这个日期的序列号。",
        Call::Each(date),
    ),
    func(
        "DAY",
        DateTime,
        "serial_number 日期",
        "返回日期是一个月中的第几天，1 到 31。",
        Call::Each(|a| Ok(f64::from(parts(a.num(0)?)?.2).into())),
    ),
    func(
        "MONTH",
        DateTime,
        "serial_number 日期",
        "返回日期的月份，1（一月）到 12（十二月）。",
        Call::Each(|a| Ok(f64::from(parts(a.num(0)?)?.1).into())),
    ),
    func(
        "YEAR",
        DateTime,
        "serial_number 日期",
        "返回日期的年份，1900 到 9999。",
        Call::Each(|a| Ok((parts(a.num(0)?)?.0 as f64).into())),
    ),
];

/// The year, month and day of a serial number.
fn parts(serial: f64) -> Res<(i64, u32, u32)> {
    serial_to_date(serial).ok_or(CellError::Num)
}

fn date(a: &Args) -> Res<Value> {
    let (year, month, day) = (a.int(0)?, a.int(1)?, a.int(2)?);
    if [year, month, day].iter().any(|n| n.abs() > 1e8) {
        return Err(CellError::Num);
    }
    let mut year = year as i64;
    if (0..1900).contains(&year) {
        year += 1900;
    }
    if !(1900..10_000).contains(&year) {
        return Err(CellError::Num);
    }
    let months = year * 12 + month as i64 - 1;
    let (y, m) = (months.div_euclid(12), months.rem_euclid(12) + 1);
    // Days are counted on from the first of the month, the day that never
    // was (1900-02-29) included.
    let first = if y < 1900 {
        // Before the calendar begins; enough days may still lead into it.
        -((1900 - y) as f64 * 365.0 + ((1900 - y) / 4) as f64) + (m as f64 - 1.0) * 30.4
    } else {
        date_to_serial(y, m, 1).ok_or(CellError::Num)?
    };
    let serial = first + day - 1.0;
    if !(0.0..=2_958_465.0).contains(&serial) || (y < 1900 && day < 28.0) {
        return Err(CellError::Num);
    }
    Ok(serial.floor().into())
}
