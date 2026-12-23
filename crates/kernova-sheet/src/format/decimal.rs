//! Numbers as decimal digits, and Excel's General format.

use std::io::Write;

/// The most digits Excel keeps of a number.
const DIGITS: usize = 15;

/// A number's digits, rounded to the 15 Excel keeps: the number is
/// `0.d₁d₂d₃… × 10^point`. Every rounding of a format is done on these, so
/// that 2.675 rounds as it reads and not as its binary fraction would.
#[derive(Clone, Copy, Debug)]
pub(super) struct Decimal {
    digits: [u8; DIGITS + 1],
    len: usize,
    /// How many of the digits come before the decimal point; negative for
    /// zeros after it.
    pub point: i32,
}

impl Decimal {
    /// The digits of a finite number, without its sign.
    pub fn new(x: f64) -> Decimal {
        let mut out = Decimal {
            digits: [0; DIGITS + 1],
            len: 0,
            point: 0,
        };
        let x = x.abs();
        if x == 0.0 || !x.is_finite() {
            return out;
        }
        // `d.dddddddddddddde-123`
        let mut text = [0u8; 32];
        let mut rest = &mut text[..];
        let written = write!(rest, "{:.*e}", DIGITS - 1, x).map_or(0, |()| 32 - rest.len());
        let text = &text[..written];
        let e = text.iter().position(|b| *b == b'e').unwrap_or(written);
        for b in text[..e].iter().filter(|b| b.is_ascii_digit()) {
            out.digits[out.len] = b - b'0';
            out.len += 1;
        }
        let exponent: i32 = std::str::from_utf8(text.get(e + 1..).unwrap_or(b"0"))
            .ok()
            .and_then(|e| e.parse().ok())
            .unwrap_or(0);
        out.point = exponent + 1;
        out.trim();
        out
    }

    fn trim(&mut self) {
        while self.len > 0 && self.digits[self.len - 1] == 0 {
            self.len -= 1;
        }
        if self.len == 0 {
            self.point = 0;
        }
    }

    pub fn is_zero(&self) -> bool {
        self.len == 0
    }

    /// The number times `10^places`.
    pub fn shift(&mut self, places: i32) {
        if self.len > 0 {
            self.point += places;
        }
    }

    /// Rounds half up to `places` digits after the point.
    pub fn round(&mut self, places: i32) {
        let keep = self.point + places;
        if keep >= self.len as i32 {
            return;
        }
        if keep < 0 {
            self.len = 0;
            self.point = 0;
            return;
        }
        let keep = keep as usize;
        let up = self.digits[keep] >= 5;
        self.len = keep;
        if up {
            // The nines at the end roll over.
            while self.len > 0 && self.digits[self.len - 1] == 9 {
                self.len -= 1;
            }
            if self.len == 0 {
                self.digits[0] = 1;
                self.len = 1;
                self.point += 1;
            } else {
                self.digits[self.len - 1] += 1;
            }
        }
        self.trim();
    }

    /// The digit worth `10^place`.
    pub fn digit(&self, place: i32) -> u8 {
        let at = self.point - 1 - place;
        if (0..self.len as i32).contains(&at) {
            self.digits[at as usize]
        } else {
            0
        }
    }

    /// How many digits stand before the point.
    pub fn whole(&self) -> i32 {
        self.point.max(0)
    }

    /// How many digits stand after the point.
    pub fn decimals(&self) -> i32 {
        (self.len as i32 - self.point).max(0)
    }

    /// The number written out in full, with a zero before the point if
    /// nothing else is there.
    pub fn write(&self, out: &mut String) {
        for place in (0..self.whole().max(1)).rev() {
            out.push(char::from(b'0' + self.digit(place)));
        }
        if self.decimals() > 0 {
            out.push('.');
            for place in 1..=self.decimals() {
                out.push(char::from(b'0' + self.digit(-place)));
            }
        }
    }
}

/// A number rounded to 15 significant digits, as Excel keeps them.
pub fn round15(x: f64) -> f64 {
    // Whole numbers that have no more need no rounding.
    if !x.is_finite() || (x.abs() < 1e15 && x == x.trunc()) {
        return x;
    }
    format!("{x:.14e}").parse().unwrap_or(x)
}

/// A number as Excel's General format shows it in a standard column: at
/// most 11 characters of digits and point, switching to scientific
/// notation for very large and very small numbers.
pub fn general(x: f64) -> String {
    if !x.is_finite() {
        return "#NUM!".into();
    }
    if x == x.trunc() && x.abs() < 1e11 {
        return format!("{}", x as i64);
    }
    let mut digits = Decimal::new(x);
    // The exponent it would have in scientific notation says how many
    // decimals there is room for.
    match digits.point - 1 {
        exponent @ 0..=10 => digits.round((9 - exponent).max(0)),
        -4..=-1 => digits.round(9),
        // Shown in full or not at all.
        -9..=-5 if digits.decimals() <= 9 => {}
        _ => return scientific(x, 5),
    }
    if digits.point > 11 {
        return scientific(x, 5);
    }
    let mut out = String::with_capacity(12);
    if x < 0.0 {
        out.push('-');
    }
    digits.write(&mut out);
    out
}

/// The same in a column with room for `most` characters: with as many
/// decimals as fit, and with powers of ten where the whole part does not or
/// the number is very small. `None` if there is no room even for that.
pub fn general_in(x: f64, most: usize) -> Option<String> {
    let full = general(x);
    if full.len() <= most {
        return Some(full);
    }
    let sign = usize::from(x < 0.0);
    let mut digits = Decimal::new(x);
    let whole = sign + digits.point.max(1) as usize;
    let small = digits.point <= -4;
    let mut plain = None;
    if !full.contains('E') && whole <= most {
        digits.round((most - whole).saturating_sub(1) as i32);
        let mut out = String::with_capacity(most);
        if x < 0.0 && !digits.is_zero() {
            out.push('-');
        }
        digits.write(&mut out);
        // Rounding can make a digit more of it.
        plain = Some(out).filter(|out| out.len() <= most);
    }
    if plain.is_some() && !small && !digits.is_zero() {
        return plain;
    }
    let mut powers = (0..=5).rev().map(|decimals| scientific(x, decimals));
    powers.find(|text| text.len() <= most).or(plain)
}

/// `1.23457E+11`, with at most `decimals` digits after the point.
pub fn scientific(x: f64, decimals: usize) -> String {
    let mut digits = Decimal::new(x);
    digits.round(decimals as i32 + 1 - digits.point);
    let exponent = if digits.is_zero() {
        0
    } else {
        digits.point - 1
    };
    digits.shift(-exponent);
    let mut out = String::with_capacity(decimals + 8);
    if x < 0.0 {
        out.push('-');
    }
    digits.write(&mut out);
    let sign = if exponent < 0 { '-' } else { '+' };
    out.push_str(&format!("E{sign}{:02}", exponent.abs()));
    out
}

/// A number with exactly `places` digits after the point, or rounded to
/// tens or hundreds if that is negative, as FIXED writes it. Without its
/// sign: gives whether it is negative and has one.
pub(crate) fn fixed(x: f64, places: i32, commas: bool, out: &mut String) -> bool {
    let mut digits = Decimal::new(x);
    digits.round(places);
    for place in (0..digits.whole().max(1)).rev() {
        out.push(char::from(b'0' + digits.digit(place)));
        if commas && place > 0 && place % 3 == 0 {
            out.push(',');
        }
    }
    if places > 0 {
        out.push('.');
        for place in 1..=places {
            out.push(char::from(b'0' + digits.digit(-place)));
        }
    }
    x < 0.0 && !digits.is_zero()
}

/// Rounds half away from zero at `decimals` places, as Excel's ROUND does,
/// after taking the number to 15 significant digits.
pub fn round_half_away(x: f64, decimals: i32) -> f64 {
    let x = round15(x);
    if decimals > 15 {
        return x;
    }
    if decimals < -15 {
        return 0.0;
    }
    let factor = 10f64.powi(decimals.abs());
    let scaled = if decimals >= 0 {
        x * factor
    } else {
        x / factor
    };
    let rounded = round15(scaled).abs().round().copysign(x);
    if decimals >= 0 {
        rounded / factor
    } else {
        rounded * factor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(x: f64, places: i32) -> String {
        let mut digits = Decimal::new(x);
        digits.round(places);
        let mut out = String::new();
        digits.write(&mut out);
        out
    }

    #[test]
    fn digits_round_as_they_read() {
        assert_eq!(written(2.675, 2), "2.68");
        assert_eq!(written(0.995, 2), "1");
        assert_eq!(written(999.96, 1), "1000");
        assert_eq!(written(0.4, 0), "0");
        assert_eq!(written(0.5, 0), "1");
        assert_eq!(written(0.04, 0), "0");
        assert_eq!(written(1234.5, -2), "1200");
        assert_eq!(written(1.0 / 3.0, 20), "0.333333333333333");
        assert_eq!(written(1e20, 0), "100000000000000000000");
    }

    #[test]
    fn general_matches_excel() {
        assert_eq!(general(0.0), "0");
        assert_eq!(general(-0.0), "0");
        assert_eq!(general(1.0), "1");
        assert_eq!(general(-2.5), "-2.5");
        assert_eq!(general(1.0 / 3.0), "0.333333333");
        assert_eq!(general(2.0 / 3.0), "0.666666667");
        assert_eq!(general(0.1 + 0.2), "0.3");
        assert_eq!(general(1234.5678901234), "1234.56789");
        assert_eq!(general(12345678901.0), "12345678901");
        assert_eq!(general(123456789012.0), "1.23457E+11");
        assert_eq!(general(99999999999.7), "1E+11");
        assert_eq!(general(1e-10), "1E-10");
        assert_eq!(general(0.000123456789), "0.000123457");
        assert_eq!(general(0.000012345), "0.000012345");
        assert_eq!(general(0.0000123456), "1.23456E-05");
        // In a standard column of a sheet there is room for eight.
        for (x, shown) in [
            (1.0 / 3.0, "0.333333"),
            (-1.0 / 3.0, "-0.33333"),
            (1234567.891, "1234568"),
            (12345.6789, "12345.68"),
            (99999999.6, "1E+08"),
            (123456789.0, "1.23E+08"),
            (-123456789.0, "-1.2E+08"),
            (0.000012345, "1.23E-05"),
            (0.5, "0.5"),
        ] {
            assert_eq!(general_in(x, 8).as_deref(), Some(shown), "{x}");
        }
        assert_eq!(general_in(0.0123, 4).as_deref(), Some("0.01"));
        assert_eq!(general_in(0.4, 1).as_deref(), Some("0"));
        assert_eq!(general_in(123456.0, 5).as_deref(), Some("1E+05"));
        assert_eq!(general_in(123456.0, 4), None);
    }
}
