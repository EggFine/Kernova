//! The normal distribution.

use super::{Dd, Tails};
use std::f64::consts::PI;

/// 1 / √2 to 32 digits.
const ROOT_HALF: Dd = Dd {
    hi: std::f64::consts::FRAC_1_SQRT_2,
    lo: -4.833_646_656_726_457e-17,
};

/// The density of the standard normal distribution.
pub(crate) fn normal_density(z: Dd) -> f64 {
    if z.hi.abs() > 40.0 {
        return 0.0;
    }
    (z * z * -0.5).exp() / (2.0 * PI).sqrt()
}

/// The parts of the standard normal distribution below and above `z`.
pub(crate) fn normal_tails(z: Dd) -> Tails {
    let t = z * ROOT_HALF;
    // The rounding of `t` shows far out: erfc falls 2t² times as fast as
    // t grows there.
    let turn = -2.0 / PI.sqrt() * libm::exp(-t.hi * t.hi) * t.lo;
    Tails {
        lower: 0.5 * (libm::erfc(-t.hi) - turn),
        upper: 0.5 * (libm::erfc(t.hi) + turn),
    }
}

/// The part of the standard normal distribution between 0 and `z`,
/// negative for a negative `z`.
pub(crate) fn normal_from_middle(z: f64) -> f64 {
    let t = Dd::from(z) * ROOT_HALF;
    0.5 * (libm::erf(t.hi) + 2.0 / PI.sqrt() * libm::exp(-t.hi * t.hi) * t.lo)
}

/// The number that cuts the standard normal distribution into the parts
/// given.
pub(crate) fn normal_inverse(parts: Tails) -> f64 {
    let small = parts.lower.min(parts.upper);
    if small <= 0.0 {
        return if parts.lower <= 0.0 {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    // Abramowitz and Stegun 26.2.23, right to 0.00045.
    let t = (-2.0 * libm::log(small)).sqrt();
    let over = 2.515_517 + t * (0.802_853 + t * 0.010_328);
    let under = 1.0 + t * (1.432_788 + t * (0.189_269 + t * 0.001_308));
    let mut z = t - over / under;
    // Each of Halley's steps cubes the error: 1e-11, then 1e-33.
    for _ in 0..2 {
        let at = Dd::from(z);
        let excess = if small > 0.25 {
            (0.5 - small) - normal_from_middle(z)
        } else {
            normal_tails(at).upper - small
        };
        let step = excess / normal_density(at);
        z += step / (1.0 - 0.5 * z * step);
    }
    if parts.lower <= parts.upper { -z } else { z }
}
