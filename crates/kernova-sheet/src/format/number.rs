//! Showing numbers in a format's digits and fractions.

use super::code::{Bottom, Fraction, Number, Piece, Place, has, places};
use super::decimal::Decimal;
use super::numerals::Numerals;

/// The most digits Excel finds a fraction's bottom with.
const MOST_PLACES: usize = 7;

/// The digits before a point put into their places. Those there is no
/// place for go before the first.
fn whole(
    pieces: &[Piece],
    digits: &Decimal,
    count: i32,
    thousands: bool,
    numerals: Numerals,
    out: &mut String,
) {
    let mut place = places(pieces);
    let mut put = |digit: Option<u8>, place: i32, out: &mut String| {
        match digit {
            Some(digit) => out.push(numerals.digit(digit)),
            None => out.push(' '),
        }
        if thousands && place > 0 && place % 3 == 0 {
            out.push(if digit.is_some() { ',' } else { ' ' });
        }
    };
    let mut first = true;
    for piece in pieces {
        let kind = match piece {
            Piece::Text(text) => {
                out.push_str(text);
                continue;
            }
            Piece::Place(kind) => *kind,
        };
        if std::mem::take(&mut first) {
            for more in (place..count).rev() {
                put(Some(digits.digit(more)), more, out);
            }
        }
        place -= 1;
        match kind {
            _ if place < count => put(Some(digits.digit(place)), place, out),
            Place::Zero => put(Some(0), place, out),
            Place::Space => put(None, place, out),
            Place::Hash => {}
        }
    }
}

/// The digits after a point put into their places.
fn decimals(pieces: &[Piece], digits: &Decimal, numerals: Numerals, out: &mut String) {
    let mut place = 0;
    for piece in pieces {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Place(kind) => {
                place += 1;
                match kind {
                    _ if place <= digits.decimals() => {
                        out.push(numerals.digit(digits.digit(-place)));
                    }
                    Place::Zero => out.push(numerals.digit(0)),
                    Place::Space => out.push(' '),
                    Place::Hash => {}
                }
            }
        }
    }
}

impl Number {
    /// Writes a number without its sign, and tells whether it shows as 0.
    pub fn write(&self, mut digits: Decimal, numerals: Numerals, out: &mut String) -> bool {
        let after = places(&self.decimals);
        let Some(exponent) = &self.exponent else {
            digits.shift(self.shift);
            digits.round(after);
            whole(
                &self.whole,
                &digits,
                digits.whole(),
                self.thousands,
                numerals,
                out,
            );
            if self.point {
                out.push('.');
                decimals(&self.decimals, &digits, numerals, out);
            }
            return digits.is_zero();
        };
        // The exponent goes up in steps of as many as there are places
        // before the point: `##0.0E+0` has one of 3, 6, 9.
        let step = places(&self.whole).max(1);
        let mut power = 0;
        let is_zero = digits.is_zero();
        if !is_zero {
            power = (digits.point - 1).div_euclid(step) * step;
            digits.shift(-power);
            digits.round(after);
            if digits.whole() > step {
                power += step;
                digits.shift(-step);
            }
        }
        // Excel fills every place of a 0 here.
        let count = if is_zero { step } else { digits.whole() };
        whole(&self.whole, &digits, count, self.thousands, numerals, out);
        if self.point {
            out.push('.');
            decimals(&self.decimals, &digits, numerals, out);
        }
        out.push(exponent.letter);
        let sign = match power {
            ..0 => "-",
            _ if exponent.plus => "+",
            _ => "",
        };
        // The sign stands by the first digit, after any text between.
        let first = exponent
            .pieces
            .iter()
            .position(|piece| matches!(piece, Piece::Place(_)))
            .unwrap_or(exponent.pieces.len());
        let (text, rest) = exponent.pieces.split_at(first);
        for piece in text {
            if let Piece::Text(text) = piece {
                out.push_str(text);
            }
        }
        out.push_str(sign);
        let power = Decimal::new(f64::from(power));
        whole(rest, &power, power.whole().max(1), false, numerals, out);
        is_zero
    }
}

/// The nearest fraction to `x`, from 0 to 1, that Excel finds with at most
/// `most` under the bar: the last of the continued fraction's that fits.
/// It is not always the nearest there is: 0.3 in `?/?` is 1/3, not 2/7.
fn nearest(x: f64, most: u32) -> (f64, f64) {
    let most = f64::from(most);
    let (mut p0, mut p1) = (1.0, 0.0);
    let (mut q0, mut q1) = (0.0, 1.0);
    let mut rest = x;
    while rest >= 5e-8 {
        let next = 1.0 / rest;
        let a = next.floor();
        let q = a * q1 + q0;
        if q > most {
            break;
        }
        (p0, p1) = (p1, a * p1 + p0);
        (q0, q1) = (q1, q);
        rest = next - a;
    }
    (p1, q1)
}

impl Fraction {
    /// Writes a number without its sign, and tells whether it shows as 0.
    pub fn write(&self, x: f64, numerals: Numerals, out: &mut String) -> bool {
        let x = super::round15(x * 10f64.powi(self.shift));
        let part = x.fract();
        let (mut top, bottom) = match &self.bottom {
            Bottom::Fixed(under) => ((part * f64::from(*under)).round(), f64::from(*under)),
            Bottom::Places(places) => {
                nearest(part, 10u32.pow(places.len().min(MOST_PLACES) as u32) - 1)
            }
        };
        out.push_str(&self.lead);
        let mut ones = x.trunc();
        let is_zero = ones == 0.0 && top == 0.0;
        if let Some((pieces, between)) = &self.whole {
            if top == bottom {
                ones += 1.0;
                top = 0.0;
            }
            if !self.write_whole(pieces, between, ones, top, numerals, out) {
                out.push_str(&self.tail);
                return is_zero;
            }
        } else {
            top += ones * bottom;
        }
        let over = Decimal::new(top);
        let count = over.whole().max(1);
        // Spaces make both numbers as wide as the longer has places.
        if let Bottom::Places(under) = &self.bottom
            && !has(&self.top, Place::Zero)
            && !has(&self.top, Place::Hash)
            && under.iter().all(|place| *place == Place::Space)
        {
            let wide = (under.len().min(MOST_PLACES) as i32).max(places(&self.top));
            let own = count.max(places(&self.top));
            out.extend((own..wide).map(|_| ' '));
        }
        whole(&self.top, &over, count, false, numerals, out);
        out.push_str(&self.bar);
        self.write_bottom(bottom, numerals, out);
        out.push_str(&self.tail);
        is_zero
    }

    /// The whole part and what is between it and the fraction. Gives
    /// whether the fraction is to be shown: without a `0` over the bar one
    /// that is nothing is not, and leaves spaces if a `?` asks for them.
    fn write_whole(
        &self,
        pieces: &[Piece],
        between: &str,
        ones: f64,
        top: f64,
        numerals: Numerals,
        out: &mut String,
    ) -> bool {
        let digits = Decimal::new(ones);
        let mut put = |count: i32, out: &mut String| {
            whole(pieces, &digits, count, self.thousands, numerals, out);
        };
        let spaces = has(pieces, Place::Space) || has(&self.top, Place::Space);
        if top == 0.0 && !has(&self.top, Place::Zero) {
            put(digits.whole().max(1), out);
            let (under, bottom_spaces) = match &self.bottom {
                Bottom::Fixed(under) => (under.to_string().len(), false),
                Bottom::Places(places) => (places.len(), places.contains(&Place::Space)),
            };
            if spaces || bottom_spaces {
                let width = between.chars().count()
                    + places(&self.top) as usize
                    + self.bar.chars().count()
                    + under;
                out.extend(std::iter::repeat_n(' ', width));
            }
            return false;
        }
        if ones != 0.0 || has(pieces, Place::Zero) {
            put(digits.whole(), out);
            out.push_str(between);
        } else if top == 0.0 && has(pieces, Place::Space) {
            put(1, out);
            out.push_str(between);
        } else {
            // Nothing before the fraction, and nothing to part them.
            put(0, out);
            if spaces {
                out.extend(between.chars().map(|_| ' '));
            }
        }
        true
    }

    fn write_bottom(&self, bottom: f64, numerals: Numerals, out: &mut String) {
        let digits = Decimal::new(bottom);
        let count = digits.whole().max(1);
        let places = match &self.bottom {
            Bottom::Fixed(_) => &[][..],
            Bottom::Places(places) => &places[..places.len().min(MOST_PLACES)],
        };
        let spare = places.len().saturating_sub(count as usize);
        // Set from the left, so that bars line up, unless zeros fill it.
        let zeros = places.contains(&Place::Zero);
        if zeros {
            for place in &places[..spare] {
                match place {
                    Place::Zero => out.push(numerals.digit(0)),
                    Place::Space => out.push(' '),
                    Place::Hash => {}
                }
            }
        }
        for place in (0..count).rev() {
            out.push(numerals.digit(digits.digit(place)));
        }
        if !zeros {
            let after = &places[places.len() - spare..];
            out.extend(after.iter().filter(|p| **p == Place::Space).map(|_| ' '));
        }
    }
}
