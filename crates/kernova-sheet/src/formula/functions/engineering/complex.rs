//! Complex numbers, which Excel keeps as text: `3+4i`, `-j`, `1.5E-7i`.
//! COMPLEX and the IM functions.

use super::toolpak;
use crate::formula::eval::{Calc, Item};
use crate::formula::functions::Args;
use crate::formula::value::{Res, Val, number_to_text};
use crate::{CellError, Value};
use std::f64::consts::{LN_2, LN_10};

/// Beyond this cosh and sinh are the same, and their squares may be more
/// than a number can hold.
const FAR: f64 = 25.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Complex {
    pub re: f64,
    pub im: f64,
    /// `i` or `j`; none for a real number, which goes with either.
    unit: Option<char>,
}

impl Complex {
    /// A result, written with the unit of what it comes from.
    fn with(self, re: f64, im: f64) -> Complex {
        Complex { re, im, ..self }
    }

    fn real(re: f64) -> Complex {
        Complex {
            re,
            im: 0.0,
            unit: None,
        }
    }

    pub fn abs(self) -> f64 {
        libm::hypot(self.re, self.im)
    }

    /// The angle; there is none for 0.
    pub fn angle(self) -> Res<f64> {
        if self.is_zero() {
            return Err(CellError::Div0);
        }
        Ok(libm::atan2(self.im, self.re))
    }

    fn is_zero(self) -> bool {
        self.re == 0.0 && self.im == 0.0
    }

    /// Reads a number as Excel writes them: a real part, an imaginary part
    /// or both in this order, with no spaces.
    fn parse(text: &str) -> Option<Complex> {
        if text.is_empty() {
            return Some(Complex::real(0.0));
        }
        if let Some((im, unit)) = imaginary(text) {
            return Some(Complex {
                re: 0.0,
                im,
                unit: Some(unit),
            });
        }
        let (re, rest) = leading_number(text)?;
        if rest.is_empty() {
            return Some(Complex::real(re));
        }
        if !rest.starts_with(['+', '-']) {
            return None;
        }
        let (im, unit) = imaginary(rest)?;
        Some(Complex {
            re,
            im,
            unit: Some(unit),
        })
    }

    fn from(value: &Value) -> Res<Complex> {
        match value {
            Value::Number(n) => Ok(Complex::real(*n)),
            Value::Empty => Ok(Complex::real(0.0)),
            Value::Text(text) => Complex::parse(text).ok_or(CellError::Num),
            Value::Bool(_) => Err(CellError::Value),
            Value::Error(error) => Err(*error),
        }
    }

    /// The unit two numbers share; `#VALUE!` for one with `i` and one with
    /// `j`.
    fn unit_with(self, other: Complex) -> Res<Option<char>> {
        match (self.unit, other.unit) {
            (Some(a), Some(b)) if a != b => Err(CellError::Value),
            (a, b) => Ok(a.or(b)),
        }
    }

    pub fn write(self) -> Res<Value> {
        if !self.re.is_finite() || !self.im.is_finite() {
            return Err(CellError::Num);
        }
        if self.im == 0.0 {
            return Ok(number_to_text(self.re).into());
        }
        let mut im = number_to_text(self.im);
        if im == "1" || im == "-1" {
            im.pop();
        }
        im.push(self.unit.unwrap_or('i'));
        if self.re == 0.0 {
            return Ok(im.into());
        }
        let sign = if self.im > 0.0 { "+" } else { "" };
        Ok(format!("{}{sign}{im}", number_to_text(self.re)).into())
    }
}

/// `4i`, `-j`, `+2.5E-3i`: a number, or only its sign, and the unit.
fn imaginary(text: &str) -> Option<(f64, char)> {
    let unit = text.chars().last().filter(|c| matches!(c, 'i' | 'j'))?;
    let im = match &text[..text.len() - 1] {
        "" | "+" => 1.0,
        "-" => -1.0,
        digits => {
            let (im, rest) = leading_number(digits)?;
            if !rest.is_empty() {
                return None;
            }
            im
        }
    };
    Some((im, unit))
}

/// The number a text starts with, and what is after it.
fn leading_number(text: &str) -> Option<(f64, &str)> {
    let bytes = text.as_bytes();
    let digits = |from: usize| {
        let more = bytes[from..].iter().take_while(|b| b.is_ascii_digit());
        from + more.count()
    };
    let start = usize::from(text.starts_with(['+', '-']));
    let whole = digits(start);
    let mut end = whole;
    let mut some = whole > start;
    if bytes.get(end) == Some(&b'.') {
        end = digits(whole + 1);
        some |= end > whole + 1;
    }
    if !some {
        return None;
    }
    // An E only with an exponent after it.
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let signed = end + 1 + usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        if signed <= bytes.len() && digits(signed) > signed {
            end = digits(signed);
        }
    }
    let n: f64 = text[..end].parse().ok()?;
    n.is_finite().then_some((n, &text[end..]))
}

/// ab + cd, rounded once at the end rather than at every step (Kahan's
/// way, with a fused multiply and add).
fn products(a: f64, b: f64, c: f64, d: f64) -> f64 {
    let cd = c * d;
    let lost = c.mul_add(d, -cd);
    a.mul_add(b, cd) + lost
}

fn times(a: Complex, b: Complex) -> Complex {
    a.with(
        products(a.re, b.re, -a.im, b.im),
        products(a.re, b.im, a.im, b.re),
    )
}

/// `#NUM!` for division by 0, as Excel has it here.
fn divided(a: Complex, b: Complex) -> Res<Complex> {
    let size = b.re.abs().max(b.im.abs());
    if size == 0.0 {
        return Err(CellError::Num);
    }
    // Brought near 1 by a power of two, the squares below are in range.
    let scale = libm::scalbn(1.0, -libm::ilogb(size).clamp(-1000, 1000));
    let (c, d) = (b.re * scale, b.im * scale);
    let square = products(c, c, d, d);
    Ok(a.with(
        products(a.re, c, a.im, d) / square * scale,
        products(a.im, c, -a.re, d) / square * scale,
    ))
}

/// The first argument as a complex number.
pub(super) fn argument(a: &Args, i: usize) -> Res<Complex> {
    if i < a.len() && !a.given(i) {
        return Err(CellError::Na);
    }
    Complex::from(a.value(i))
}

/// A function of one complex number that gives another.
pub(super) fn map(a: &Args, f: fn(Complex) -> Res<Complex>) -> Res<Value> {
    f(argument(a, 0)?)?.write()
}

pub(super) fn complex(a: &Args) -> Res<Value> {
    let (re, im) = (toolpak::num(a, 0)?, toolpak::num(a, 1)?);
    let unit = if a.given(2) {
        match toolpak::text(a, 2)?.as_str() {
            "i" | "" => 'i',
            "j" => 'j',
            _ => return Err(CellError::Value),
        }
    } else {
        'i'
    };
    Complex {
        re,
        im,
        unit: Some(unit),
    }
    .write()
}

pub(super) fn div(a: &Args) -> Res<Value> {
    let (x, y) = (argument(a, 0)?, argument(a, 1)?);
    let unit = x.unit_with(y)?;
    let result = divided(x, y)?;
    Complex { unit, ..result }.write()
}

pub(super) fn sub(a: &Args) -> Res<Value> {
    let (x, y) = (argument(a, 0)?, argument(a, 1)?);
    Complex {
        re: x.re - y.re,
        im: x.im - y.im,
        unit: x.unit_with(y)?,
    }
    .write()
}

/// IMSUM and IMPRODUCT: goes through every number of the arguments.
fn over_all(
    calc: &mut Calc,
    args: &[Val],
    start: f64,
    f: fn(Complex, Complex) -> Complex,
) -> Res<Value> {
    if args.iter().any(Val::is_missing) {
        return Err(CellError::Na);
    }
    let mut result = Complex::real(start);
    calc.go_through(args, &mut |item| {
        let (Item::Held(value) | Item::Given(value)) = item;
        if matches!(item, Item::Held(Value::Empty)) {
            return Ok(());
        }
        let next = Complex::from(value)?;
        let unit = result.unit_with(next)?;
        result = Complex {
            unit,
            ..f(result, next)
        };
        Ok(())
    })?;
    result.write()
}

pub(super) fn sum(calc: &mut Calc, args: &[Val]) -> Val {
    let plus = |a: Complex, b: Complex| a.with(a.re + b.re, a.im + b.im);
    Val::from(over_all(calc, args, 0.0, plus))
}

pub(super) fn product(calc: &mut Calc, args: &[Val]) -> Val {
    Val::from(over_all(calc, args, 1.0, times))
}

pub(super) fn conjugate(z: Complex) -> Res<Complex> {
    Ok(z.with(z.re, -z.im))
}

pub(super) fn exp(z: Complex) -> Res<Complex> {
    let size = libm::exp(z.re);
    Ok(z.with(size * libm::cos(z.im), size * libm::sin(z.im)))
}

/// The natural logarithm of the distance from 0.
fn ln_abs(z: Complex) -> f64 {
    let size = z.abs();
    if !(0.7..1.5).contains(&size) {
        return libm::log(size);
    }
    // Near 1 the logarithm is as small as the distance to 1, which |z| has
    // no digits left for: it is taken from |z|² − 1, to the last bit.
    let (big, small) = (z.re.abs().max(z.im.abs()), z.re.abs().min(z.im.abs()));
    let (big2, small2) = (big * big, small * small);
    let lost = big.mul_add(big, -big2) + small.mul_add(small, -small2);
    0.5 * libm::log1p((big2 - 1.0) + small2 + lost)
}

pub(super) fn ln(z: Complex) -> Res<Complex> {
    if z.is_zero() {
        return Err(CellError::Num);
    }
    Ok(z.with(ln_abs(z), z.angle()?))
}

/// The logarithm to a base whose own logarithm is `base`; `real` gives it
/// exactly for the powers of the base.
fn log(z: Complex, base: f64, real: fn(f64) -> f64) -> Res<Complex> {
    let result = ln(z)?;
    let size = z.abs();
    let re = if (0.7..1.5).contains(&size) {
        result.re / base
    } else {
        real(size)
    };
    Ok(z.with(re, result.im / base))
}

pub(super) fn log10(z: Complex) -> Res<Complex> {
    log(z, LN_10, libm::log10)
}

pub(super) fn log2(z: Complex) -> Res<Complex> {
    log(z, LN_2, libm::log2)
}

pub(super) fn power(a: &Args) -> Res<Value> {
    let (z, n) = (argument(a, 0)?, toolpak::num(a, 1)?);
    if z.is_zero() {
        if n <= 0.0 {
            return Err(CellError::Num);
        }
        return z.write();
    }
    if n.fract() == 0.0 && n.abs() <= 1024.0 {
        return whole_power(z, n)?.write();
    }
    let size = libm::pow(z.abs(), n);
    let angle = z.angle()? * n;
    z.with(size * libm::cos(angle), size * libm::sin(angle))
        .write()
}

/// By squaring, so that small whole numbers stay whole: (2+3i)³ is −46+9i.
fn whole_power(z: Complex, n: f64) -> Res<Complex> {
    let mut left = n.abs() as u32;
    let mut square = z;
    let mut result = z.with(1.0, 0.0);
    while left > 0 {
        if left & 1 == 1 {
            result = times(result, square);
        }
        left >>= 1;
        if left > 0 {
            square = times(square, square);
        }
    }
    if n < 0.0 {
        divided(z.with(1.0, 0.0), result)
    } else {
        Ok(result)
    }
}

pub(super) fn sqrt(z: Complex) -> Res<Complex> {
    if z.is_zero() {
        return Ok(z);
    }
    let half = libm::sqrt((z.re.abs() + z.abs()) / 2.0);
    let other = z.im.abs() / (2.0 * half);
    let (re, im) = if z.re >= 0.0 {
        (half, other)
    } else {
        (other, half)
    };
    Ok(z.with(re, if z.im < 0.0 { -im } else { im }))
}

pub(super) fn sin(z: Complex) -> Res<Complex> {
    let (s, c) = libm::sincos(z.re);
    Ok(z.with(s * libm::cosh(z.im), c * libm::sinh(z.im)))
}

pub(super) fn cos(z: Complex) -> Res<Complex> {
    let (s, c) = libm::sincos(z.re);
    Ok(z.with(c * libm::cosh(z.im), -s * libm::sinh(z.im)))
}

pub(super) fn sinh(z: Complex) -> Res<Complex> {
    let (s, c) = libm::sincos(z.im);
    Ok(z.with(libm::sinh(z.re) * c, libm::cosh(z.re) * s))
}

pub(super) fn cosh(z: Complex) -> Res<Complex> {
    let (s, c) = libm::sincos(z.im);
    Ok(z.with(libm::cosh(z.re) * c, libm::sinh(z.re) * s))
}

pub(super) fn tan(z: Complex) -> Res<Complex> {
    // tan(x+iy) is (sin 2x + i sinh 2y) / 2(cos² x + sinh² y).
    let y = z.im;
    if y.abs() > FAR {
        return Ok(z.with(
            2.0 * libm::sin(2.0 * z.re) * libm::exp(-2.0 * y.abs()),
            y.signum(),
        ));
    }
    let (c, sinh) = (libm::cos(z.re), libm::sinh(y));
    let below = products(c, c, sinh, sinh);
    Ok(z.with(
        libm::sin(2.0 * z.re) / 2.0 / below,
        libm::sinh(2.0 * y) / 2.0 / below,
    ))
}

pub(super) fn cot(z: Complex) -> Res<Complex> {
    if z.is_zero() {
        return Err(CellError::Num);
    }
    let y = z.im;
    if y.abs() > FAR {
        return Ok(z.with(
            2.0 * libm::sin(2.0 * z.re) * libm::exp(-2.0 * y.abs()),
            -y.signum(),
        ));
    }
    let (s, sinh) = (libm::sin(z.re), libm::sinh(y));
    let below = products(s, s, sinh, sinh);
    Ok(z.with(
        libm::sin(2.0 * z.re) / 2.0 / below,
        -libm::sinh(2.0 * y) / 2.0 / below,
    ))
}

/// One over a number whose parts are `(a cosh y, b sinh y)`, where a² and
/// b² make 1: the shape of the four sines and cosines. `#NUM!` for one
/// over 0.
fn one_over(z: Complex, a: f64, b: f64, y: f64) -> Res<Complex> {
    if y.abs() > FAR {
        let decay = 2.0 * libm::exp(-y.abs());
        return Ok(z.with(a * decay, -b * y.signum() * decay));
    }
    let sinh = libm::sinh(y);
    // |…|² is a² cosh² y + b² sinh² y = a² + sinh² y.
    let below = products(a, a, sinh, sinh);
    if below == 0.0 {
        return Err(CellError::Num);
    }
    Ok(z.with(a * libm::cosh(y) / below, -b * sinh / below))
}

pub(super) fn sec(z: Complex) -> Res<Complex> {
    let (s, c) = libm::sincos(z.re);
    one_over(z, c, -s, z.im)
}

pub(super) fn csc(z: Complex) -> Res<Complex> {
    let (s, c) = libm::sincos(z.re);
    one_over(z, s, c, z.im)
}

pub(super) fn sech(z: Complex) -> Res<Complex> {
    let (s, c) = libm::sincos(z.im);
    one_over(z, c, s, z.re)
}

pub(super) fn csch(z: Complex) -> Res<Complex> {
    // sinh z is (sinh x cos y, cosh x sin y): i times such a shape.
    let (s, c) = libm::sincos(z.im);
    let turned = one_over(z, s, -c, z.re)?;
    Ok(z.with(turned.im, -turned.re))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complex_numbers_are_read_as_excel_writes_them() {
        let read = |text: &str| Complex::parse(text).map(|z| (z.re, z.im, z.unit));
        assert_eq!(read("3+4i"), Some((3.0, 4.0, Some('i'))));
        assert_eq!(read("-1.5E-3-2e+2j"), Some((-0.0015, -200.0, Some('j'))));
        assert_eq!(read("-i"), Some((0.0, -1.0, Some('i'))));
        assert_eq!(read("7-j"), Some((7.0, -1.0, Some('j'))));
        assert_eq!(read(".5i"), Some((0.0, 0.5, Some('i'))));
        assert_eq!(read("12"), Some((12.0, 0.0, None)));
        for text in [
            "4i+3", "3+4", "3 + 4i", "3+4I", "i3", "3++4i", "1e+i", "x", "+", ".i", "3i4i",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
