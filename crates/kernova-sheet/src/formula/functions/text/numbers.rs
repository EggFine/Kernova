//! Numbers written as text, and read from it.

use super::text;
use crate::format::{Numerals, digit_string, fixed, number_string, round15};
use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};

/// The places an argument asks for after the point, which left out are 2.
fn places(a: &Args) -> Res<i32> {
    let places = a.int_or(1, 2.0)?;
    if places > 127.0 {
        return Err(CellError::Value);
    }
    Ok(places.max(-400.0) as i32)
}

pub(super) fn fixed_text(a: &Args) -> Res<Value> {
    let (x, places, plain) = (a.num(0)?, places(a)?, a.truth_or(2, false)?);
    let mut out = String::new();
    if fixed(x, places, !plain, &mut out) {
        out.insert(0, '-');
    }
    text(out)
}

/// An amount in yuan, as Excel for China writes it.
pub(super) fn yuan(a: &Args) -> Res<Value> {
    let (x, places) = (a.num(0)?, places(a)?);
    let mut out = String::new();
    let sign = if fixed(x, places, true, &mut out) {
        "¥-"
    } else {
        "¥"
    };
    text(format!("{sign}{out}"))
}

/// An amount in dollars, with a negative one in brackets.
pub(super) fn dollars(a: &Args) -> Res<Value> {
    let (x, places) = (a.num(0)?, places(a)?);
    let mut out = String::new();
    text(if fixed(x, places, true, &mut out) {
        format!("(${out})")
    } else {
        format!("${out}")
    })
}

/// NUMBERSTRING: 一百二十三, 壹佰贰拾叁 or 一二三.
pub(super) fn chinese_number(a: &Args) -> Res<Value> {
    let (x, form) = (round15(a.num(0)?), a.int(1)?);
    if x < 0.0 {
        return Err(CellError::Num);
    }
    text(match form {
        1.0 => number_string(x, Numerals::Small),
        2.0 => number_string(x, Numerals::Formal),
        3.0 => digit_string(x, Numerals::Small),
        _ => return Err(CellError::Num),
    })
}

/// NUMBERVALUE: a number with separators of its own.
pub(super) fn number_value(a: &Args) -> Res<Value> {
    let from = a.text(0)?;
    let separator = |i, default| Ok(a.text_or(i, default)?.chars().next());
    let point: char = separator(1, ".")?.ok_or(CellError::Value)?;
    let group: char = separator(2, ",")?.ok_or(CellError::Value)?;
    if point == group {
        return Err(CellError::Value);
    }
    let mut plain = String::new();
    let mut pointed = false;
    for c in from.chars() {
        if c == point {
            if std::mem::replace(&mut pointed, true) {
                return Err(CellError::Value);
            }
            plain.push('.');
        } else if c == group {
            // They may stand anywhere, but not after the point.
            if pointed {
                return Err(CellError::Value);
            }
        } else if !c.is_whitespace() {
            plain.push(c);
        }
    }
    let digits = plain.trim_end_matches('%');
    // Each per cent sign divides by a hundred once more.
    let percent = plain.len() - digits.len();
    if plain.is_empty() {
        return Ok(0.0.into());
    }
    let (negative, digits) = match digits.strip_prefix('(') {
        Some(inner) => (true, inner.strip_suffix(')').ok_or(CellError::Value)?),
        None => (false, digits),
    };
    let is_number = digits.bytes().any(|b| b.is_ascii_digit())
        && digits
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-' | b'e' | b'E'))
        && !(negative && digits.starts_with(['+', '-']));
    let x: f64 = digits
        .parse()
        .ok()
        .filter(|_| is_number)
        .ok_or(CellError::Value)?;
    let x = round15(x) / 100f64.powi(percent.min(1000) as i32);
    if x.abs() >= 1e308 {
        return Err(CellError::Value);
    }
    Ok(round15(if negative { -x } else { x }).into())
}

const THAI_DIGITS: [&str; 10] = [
    "ศูนย์",
    "หนึ่ง",
    "สอง",
    "สาม",
    "สี่",
    "ห้า",
    "หก",
    "เจ็ด",
    "แปด",
    "เก้า",
];
const THAI_UNITS: [&str; 6] = ["", "สิบ", "ร้อย", "พัน", "หมื่น", "แสน"];
const MILLION: &str = "ล้าน";

/// A number of at most six digits in Thai words.
fn thai_block(digits: &[u8], out: &mut String) {
    let count = digits.len();
    for (i, digit) in digits.iter().enumerate() {
        let place = count - 1 - i;
        let tens = i.checked_sub(1).map_or(0, |i| digits[i]);
        match (digit, place) {
            (0, _) => continue,
            // Ten is not "one ten", and twenty has its own two.
            (1, 1) => {}
            (2, 1) => out.push_str("ยี่"),
            // After tens, one has another name.
            (1, 0) if tens > 0 => {
                out.push_str("เอ็ด");
                continue;
            }
            _ => out.push_str(THAI_DIGITS[usize::from(*digit)]),
        }
        out.push_str(THAI_UNITS[place.min(5)]);
    }
}

/// BAHTTEXT: an amount in Thai words.
pub(super) fn baht_text(a: &Args) -> Res<Value> {
    let x = a.num(0)?;
    let mut written = String::new();
    let negative = fixed(x, 2, false, &mut written);
    let (baht, satang) = written.split_once('.').ok_or(CellError::Value)?;
    let digits = |text: &str| -> Vec<u8> { text.bytes().map(|b| b - b'0').collect() };
    let (baht, satang) = (digits(baht), digits(satang));
    let (no_baht, no_satang) = (baht == [0], satang == [0, 0]);
    let mut out = String::new();
    if negative {
        out.push_str("ลบ");
    }
    if no_baht && no_satang {
        out.push_str(THAI_DIGITS[0]);
    }
    if !no_baht {
        // Read in sixes, with a "million" after each but the last.
        for (i, block) in baht.rchunks(6).rev().enumerate() {
            if i > 0 {
                out.push_str(MILLION);
            }
            thai_block(block, &mut out);
        }
    }
    if !no_baht || no_satang {
        out.push_str("บาท");
    }
    if no_satang {
        out.push_str("ถ้วน");
    } else {
        thai_block(&satang, &mut out);
        out.push_str("สตางค์");
    }
    text(out)
}
