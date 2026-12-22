//! Numbers written to base 2, 8, 10 and 16. The written ones have at most
//! ten digits, and with ten of them the first bit is the sign: negative
//! numbers are in two's complement.

use super::toolpak;
use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};

const DIGITS: usize = 10;

/// A base other than ten, by the bits each of its digits holds.
#[derive(Clone, Copy)]
pub(super) enum Base {
    Bin = 1,
    Oct = 3,
    Hex = 4,
}

impl Base {
    fn radix(self) -> u32 {
        1 << self as u32
    }

    /// One more than the greatest ten digits.
    fn limit(self) -> i64 {
        1 << (self as u32 * DIGITS as u32)
    }

    fn read(self, text: &str) -> Res<i64> {
        if text.len() > DIGITS || !text.chars().all(|c| c.is_digit(self.radix())) {
            return Err(CellError::Num);
        }
        if text.is_empty() {
            return Ok(0);
        }
        let n = i64::from_str_radix(text, self.radix()).map_err(|_| CellError::Num)?;
        Ok(if n >= self.limit() / 2 {
            n - self.limit()
        } else {
            n
        })
    }

    /// Writes a number, with zeros before it to fill `places`. A negative
    /// one has ten digits in any case.
    fn write(self, n: i64, places: Option<usize>) -> Res<String> {
        let half = self.limit() / 2;
        if !(-half..half).contains(&n) {
            return Err(CellError::Num);
        }
        let bits = if n < 0 { n + self.limit() } else { n };
        let text = match self {
            Base::Bin => format!("{bits:b}"),
            Base::Oct => format!("{bits:o}"),
            Base::Hex => format!("{bits:X}"),
        };
        match places {
            Some(places) if n >= 0 => {
                if text.len() > places {
                    return Err(CellError::Num);
                }
                Ok(format!("{text:0>places$}"))
            }
            _ => Ok(text),
        }
    }
}

fn places(a: &Args) -> Res<Option<usize>> {
    if !a.given(1) {
        return Ok(None);
    }
    let places = toolpak::num(a, 1)?.trunc();
    if !(1.0..=DIGITS as f64).contains(&places) {
        return Err(CellError::Num);
    }
    Ok(Some(places as usize))
}

/// BIN2HEX and the like, and with `None` for a base BIN2DEC and DEC2BIN.
pub(super) fn convert(a: &Args, from: Option<Base>, to: Option<Base>) -> Res<Value> {
    let n = match from {
        Some(base) => base.read(&toolpak::text(a, 0)?)?,
        None => {
            if let Value::Error(error) = a.value(0) {
                return Err(*error);
            }
            // Excel looks at the places first: DEC2BIN(TRUE,-1) is #NUM!,
            // not #VALUE!.
            if places(a) == Err(CellError::Num) {
                return Err(CellError::Num);
            }
            let n = toolpak::num(a, 0)?.trunc();
            // More than any base can write, and still a whole number.
            n.clamp(-1e15, 1e15) as i64
        }
    };
    match to {
        Some(base) => {
            let places = places(a)?;
            Ok(Value::Text(base.write(n, places)?))
        }
        None => Ok(Value::Number(n as f64)),
    }
}
