//! Numbers of about 32 digits, each the sum of two `f64`s.
//!
//! The densities and tails in this folder all come down to `exp` of a
//! number that can be several hundred and is what is left of terms far
//! bigger still. Worked out in `f64` it would be wrong by some units of its
//! last place, and `exp` makes of that as many wrong digits; worked out
//! here it is right to all the digits of the answer.
//!
//! The ways to add and multiply are those of T. J. Dekker, "A
//! floating-point technique for extending the available precision",
//! Numerische Mathematik 18 (1971).

use std::ops::{Add, Div, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dd {
    pub hi: f64,
    pub lo: f64,
}

/// ln 2.
const LN_2: Dd = Dd {
    hi: std::f64::consts::LN_2,
    lo: 2.319_046_813_846_299_6e-17,
};

impl Dd {
    pub const ZERO: Dd = Dd { hi: 0.0, lo: 0.0 };
    pub const ONE: Dd = Dd { hi: 1.0, lo: 0.0 };

    /// The sum of two numbers of which the first is not the smaller.
    fn joined(hi: f64, lo: f64) -> Dd {
        let sum = hi + lo;
        Dd {
            hi: sum,
            lo: lo - (sum - hi),
        }
    }

    /// `x + y`, exactly.
    pub fn sum(x: f64, y: f64) -> Dd {
        let hi = x + y;
        let part = hi - x;
        Dd {
            hi,
            lo: (x - (hi - part)) + (y - part),
        }
    }

    /// `x y`, exactly unless it overflows or underflows.
    pub fn product(x: f64, y: f64) -> Dd {
        let hi = x * y;
        Dd {
            hi,
            lo: x.mul_add(y, -hi),
        }
    }

    /// `x / y` to about 32 digits.
    pub fn ratio(x: f64, y: f64) -> Dd {
        Dd::from(x) / Dd::from(y)
    }

    pub fn value(self) -> f64 {
        self.hi + self.lo
    }

    /// Times a power of two, exactly.
    fn scaled(self, factor: f64) -> Dd {
        Dd {
            hi: self.hi * factor,
            lo: self.lo * factor,
        }
    }

    /// The natural logarithm of a positive number, right to about 30
    /// digits after the point.
    pub fn ln(self) -> Dd {
        let (part, mut two) = libm::frexp(self.hi);
        if part < std::f64::consts::FRAC_1_SQRT_2 {
            two -= 1;
        }
        // In two steps, as a power of two may itself be too big or small.
        let half = two / 2;
        let m = self
            .scaled(libm::exp2(-f64::from(half)))
            .scaled(libm::exp2(-f64::from(two - half)));
        // ln m = 2 atanh s, with s at most 0.172.
        let s = (m - Dd::ONE) / (m + Dd::ONE);
        let square = s * s;
        let mut power = s;
        let mut sum = s;
        let mut n = 1.0;
        for _ in 0..24 {
            power = power * square;
            n += 2.0;
            let term = power / n;
            sum = sum + term;
            if term.hi.abs() < 1e-33 {
                break;
            }
        }
        sum.scaled(2.0) + LN_2 * f64::from(two)
    }

    /// The natural logarithm of the ratio of two positive numbers, also
    /// where the ratio itself would be too big or too small a number.
    pub fn ln_ratio(self, other: Dd) -> Dd {
        let near = self.hi / other.hi;
        if (1e-280..1e280).contains(&near) {
            (self / other).ln()
        } else {
            self.ln() - other.ln()
        }
    }

    /// `e` to this power.
    pub fn exp(self) -> f64 {
        // The far part is a correction of a few units in the last place.
        libm::exp(self.hi) * (1.0 + self.lo)
    }
}

impl From<f64> for Dd {
    fn from(hi: f64) -> Dd {
        Dd { hi, lo: 0.0 }
    }
}

impl Neg for Dd {
    type Output = Dd;
    fn neg(self) -> Dd {
        Dd {
            hi: -self.hi,
            lo: -self.lo,
        }
    }
}

impl Add for Dd {
    type Output = Dd;
    fn add(self, other: Dd) -> Dd {
        let hi = Dd::sum(self.hi, other.hi);
        let lo = Dd::sum(self.lo, other.lo);
        let first = Dd::joined(hi.hi, hi.lo + lo.hi);
        Dd::joined(first.hi, first.lo + lo.lo)
    }
}

impl Sub for Dd {
    type Output = Dd;
    fn sub(self, other: Dd) -> Dd {
        self + -other
    }
}

impl Mul for Dd {
    type Output = Dd;
    fn mul(self, other: Dd) -> Dd {
        let p = Dd::product(self.hi, other.hi);
        Dd::joined(p.hi, p.lo + (self.hi * other.lo + self.lo * other.hi))
    }
}

impl Div for Dd {
    type Output = Dd;
    fn div(self, other: Dd) -> Dd {
        let first = self.hi / other.hi;
        if !first.is_finite() || first == 0.0 {
            return Dd::from(first);
        }
        let rest = self - other * first;
        let second = rest.hi / other.hi;
        let rest = rest - other * second;
        Dd::joined(first, second) + Dd::from(rest.hi / other.hi)
    }
}

impl Add<f64> for Dd {
    type Output = Dd;
    fn add(self, other: f64) -> Dd {
        self + Dd::from(other)
    }
}

impl Sub<f64> for Dd {
    type Output = Dd;
    fn sub(self, other: f64) -> Dd {
        self + Dd::from(-other)
    }
}

impl Mul<f64> for Dd {
    type Output = Dd;
    fn mul(self, other: f64) -> Dd {
        self * Dd::from(other)
    }
}

impl Div<f64> for Dd {
    type Output = Dd;
    fn div(self, other: f64) -> Dd {
        self / Dd::from(other)
    }
}
