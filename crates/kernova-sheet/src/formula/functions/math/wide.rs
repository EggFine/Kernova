//! Numbers of about 32 digits, each the sum of two `f64`s, for products
//! and sums that would lose their last digits one step at a time.

use std::ops::{Add, Mul, Neg, Sub};

/// `hi` is the number to the nearest `f64`, and `lo` what is left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Wide {
    pub hi: f64,
    lo: f64,
}

/// The sum of two numbers and what rounding took from it (Knuth's TwoSum).
fn sum(a: f64, b: f64) -> Wide {
    let hi = a + b;
    let part = hi - a;
    Wide {
        hi,
        lo: (a - (hi - part)) + (b - part),
    }
}

/// The same for `a` no smaller than `b`.
fn near(a: f64, b: f64) -> Wide {
    let hi = a + b;
    Wide {
        hi,
        lo: b - (hi - a),
    }
}

impl Wide {
    pub fn new(hi: f64) -> Wide {
        Wide { hi, lo: 0.0 }
    }

    /// The product of two numbers, exactly.
    pub fn product(a: f64, b: f64) -> Wide {
        let hi = a * b;
        Wide {
            hi,
            lo: a.mul_add(b, -hi),
        }
    }

    pub fn over(self, by: Wide) -> Wide {
        let first = self.hi / by.hi;
        let rest = self - by * Wide::new(first);
        let second = rest.hi / by.hi;
        let rest = rest - by * Wide::new(second);
        near(first, second) + Wide::new(rest.hi / by.hi)
    }
}

impl From<i128> for Wide {
    fn from(n: i128) -> Wide {
        let hi = n as f64;
        // A whole number this big is far inside what an i128 holds.
        let lo = n.saturating_sub(hi as i128) as f64;
        near(hi, lo)
    }
}

impl Add for Wide {
    type Output = Wide;

    fn add(self, other: Wide) -> Wide {
        let high = sum(self.hi, other.hi);
        let low = sum(self.lo, other.lo);
        let high = near(high.hi, high.lo + low.hi);
        near(high.hi, high.lo + low.lo)
    }
}

impl Neg for Wide {
    type Output = Wide;

    fn neg(self) -> Wide {
        Wide {
            hi: -self.hi,
            lo: -self.lo,
        }
    }
}

impl Sub for Wide {
    type Output = Wide;

    fn sub(self, other: Wide) -> Wide {
        self + -other
    }
}

impl Mul for Wide {
    type Output = Wide;

    fn mul(self, other: Wide) -> Wide {
        let exact = Wide::product(self.hi, other.hi);
        let crossed = self.hi.mul_add(other.lo, self.lo * other.hi);
        near(exact.hi, exact.lo + crossed)
    }
}
