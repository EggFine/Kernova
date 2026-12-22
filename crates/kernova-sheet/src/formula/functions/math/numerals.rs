//! Numbers written in other ways: Roman numerals, and digits to any base
//! up to 36.

use crate::formula::functions::Args;
use crate::formula::value::{Res, number};
use crate::{CellError, Value};

const SYMBOLS: [(char, u32); 7] = [
    ('M', 1000),
    ('D', 500),
    ('C', 100),
    ('L', 50),
    ('X', 10),
    ('V', 5),
    ('I', 1),
];

/// A number up to 3999 as a Roman numeral. A 4 or a 9 is written as a
/// smaller symbol before a bigger one. In the classic form that is always
/// the 1, 10 or 100 next below, and each `form` after it may go one symbol
/// further down as long as that does not say too much: 499 is CDXCIX,
/// LDVLIV, XDIX, VDIV and ID.
fn roman(n: u32, form: usize) -> String {
    let mut text = String::new();
    let mut left = n;
    for place in [0, 2, 4, 6] {
        let (symbol, value) = SYMBOLS[place];
        let digit = left / value;
        if digit % 5 == 4 && place >= 2 {
            let (big, big_value) = SYMBOLS[if digit == 4 { place - 1 } else { place - 2 }];
            let lowest = (place + form).min(SYMBOLS.len() - 1);
            let (small, small_value) = SYMBOLS[place..=lowest]
                .iter()
                .copied()
                .rfind(|(_, small)| big_value - small <= left)
                .unwrap_or((symbol, value));
            text.push(small);
            text.push(big);
            left -= big_value - small_value;
        } else {
            if digit >= 5 {
                text.push(SYMBOLS[place - 1].0);
            }
            for _ in 0..digit % 5 {
                text.push(symbol);
            }
            left %= value;
        }
    }
    text
}

pub(super) fn to_roman(a: &Args) -> Res<Value> {
    let n = a.num(0)?;
    let form = match a.value(1) {
        // TRUE is the classic form, FALSE the simplest.
        Value::Bool(classic) => {
            if *classic {
                0.0
            } else {
                4.0
            }
        }
        _ => a.int_or(1, 0.0)?,
    };
    if !(0.0..4000.0).contains(&n) || !(0.0..=4.0).contains(&form) {
        return Err(CellError::Value);
    }
    Ok(roman(n as u32, form as usize).into())
}

/// ARABIC: a symbol before a bigger one is taken away, and any other
/// added. Excel takes numerals no Roman would write too: 255 times M.
pub(super) fn from_roman(a: &Args) -> Res<Value> {
    let text = a.text(0)?;
    let text = text.trim();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, text),
    };
    if digits.len() > 255 || digits.is_empty() && !text.is_empty() {
        return Err(CellError::Value);
    }
    let mut sum = 0i64;
    let mut after = 0;
    for c in digits.chars().rev() {
        let c = c.to_ascii_uppercase();
        let found = SYMBOLS.iter().find(|(symbol, _)| *symbol == c);
        let value = i64::from(found.ok_or(CellError::Value)?.1);
        sum += if value < after { -value } else { value };
        after = value;
    }
    Ok(Value::Number(sign * sum as f64))
}

/// From 2^53 on not every whole number is an `f64`.
const WHOLE: f64 = 9_007_199_254_740_992.0;

fn radix(a: &Args) -> Res<u32> {
    let radix = a.int(1)?;
    if !(2.0..=36.0).contains(&radix) {
        return Err(CellError::Num);
    }
    Ok(radix as u32)
}

pub(super) fn to_base(a: &Args) -> Res<Value> {
    let n = a.num(0)?;
    let radix = radix(a)?;
    let least = a.int_or(2, 0.0)?;
    if !(0.0..WHOLE).contains(&n) || !(0.0..=255.0).contains(&least) {
        return Err(CellError::Num);
    }
    let mut left = n as u64;
    let mut digits = Vec::new();
    while left > 0 || digits.is_empty() {
        let digit = (left % u64::from(radix)) as u32;
        digits.push(char::from_digit(digit, radix).unwrap_or('0'));
        left /= u64::from(radix);
    }
    while digits.len() < least as usize {
        digits.push('0');
    }
    let text: String = digits.iter().rev().collect();
    Ok(text.to_ascii_uppercase().into())
}

pub(super) fn from_base(a: &Args) -> Res<Value> {
    let text = a.text(0)?;
    let radix = radix(a)?;
    if text.len() > 255 {
        return Err(CellError::Value);
    }
    let mut n = 0.0;
    for c in text.chars() {
        let digit = c.to_digit(radix).ok_or(CellError::Num)?;
        n = n * f64::from(radix) + f64::from(digit);
    }
    Ok(number(n))
}
