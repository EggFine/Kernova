//! The gamma distribution, and the Poisson distribution that goes with it.

use super::inverse::{Curve, solve};
use super::tail::{integral, log1p_less};
use super::{Dd, Tails};
use std::f64::consts::PI;

/// From this shape on, tails are integrated.
const BIG: f64 = 40.0;

/// How far Stirling's formula is from ln Γ(a + 1), for `a` from 0.5: what is
/// missing from `(a + 1/2) ln a - a + ln √(2π)`.
pub(super) fn stirling_error(mut a: f64) -> f64 {
    let mut missing = 0.0;
    while a < 16.0 {
        // One step up changes it by atanh(u) / u - 1 with u = 1 / (2a + 1).
        let square = (2.0 * a + 1.0).powi(-2);
        let mut power = square;
        let mut n = 3.0;
        while power / n > 1e-19 {
            missing += power / n;
            power *= square;
            n += 2.0;
        }
        a += 1.0;
    }
    missing + stirling_series(a)
}

/// Stirling's series, for 16 and up (DLMF 5.11.1).
fn stirling_series(a: f64) -> f64 {
    let v = 1.0 / (a * a);
    let terms = [
        1.0 / 156.0,
        -691.0 / 360_360.0,
        1.0 / 1188.0,
        -1.0 / 1680.0,
        1.0 / 1260.0,
        -1.0 / 360.0,
        1.0 / 12.0,
    ];
    terms.iter().fold(0.0, |sum, term| sum * v + term) / a
}

/// `ln(Γ(z + a) / Γ(z))` for `a` from 0 to 1, with all its digits even
/// where `a` is next to nothing.
pub(super) fn log_gamma_step(a: f64, mut z: f64) -> f64 {
    let mut steps = 0.0;
    while z < 16.0 {
        steps += libm::log1p(a / z);
        z += 1.0;
    }
    // The difference of Stirling's series at the two, divided by `a`
    // term by term.
    let (v, w) = (1.0 / z, 1.0 / (z + a));
    let odd = |n: i32| -> f64 { (0..n).map(|i| v.powi(i) * w.powi(n - 1 - i)).sum() };
    let series = 1.0 / 12.0 - odd(3) / 360.0 + odd(5) / 1260.0 - odd(7) / 1680.0 + odd(9) / 1188.0
        - 691.0 * odd(11) / 360_360.0;
    let u = a / z;
    z * log1p_less(u) - 0.5 * libm::log1p(u) + a * libm::log(z + a) - a * v * w * series - steps
}

/// `x^a e^-x / Γ(a + 1)`: for a whole `a`, the chance of `a` events where
/// `x` are to be expected.
pub(crate) fn poisson_weight(a: f64, x: Dd) -> f64 {
    if x.hi <= 0.0 {
        return if a == 0.0 { 1.0 } else { 0.0 };
    }
    if x.hi > 1e300 || !a.is_finite() {
        return 0.0;
    }
    if a < 0.5 {
        let power = x.ln() * a - x;
        return (power - log_gamma_step(a, 1.0)).exp();
    }
    // C. Loader, "Fast and accurate computation of binomial
    // probabilities" (2000): Stirling's formula, with the far bigger rest
    // put as how much `a` deviates from `x`.
    let deviance = Dd::from(a).ln_ratio(x) * a + (x - a);
    (-deviance - stirling_error(a)).exp() / (2.0 * PI * a).sqrt()
}

/// The parts of the gamma distribution of shape `a` below and above `x`,
/// known as P(a, x) and Q(a, x).
pub(crate) fn gamma_tails(a: f64, x: Dd) -> Tails {
    if x.hi <= 0.0 {
        return Tails::from_lower(0.0);
    }
    if x.hi > 1e300 {
        return Tails::from_upper(0.0);
    }
    let weight = poisson_weight(a, x);
    if a >= BIG {
        return big(a, x, weight);
    }
    let x = x.value();
    if x <= a + 1.0 || x <= 1.0 {
        let lower = (weight * series(a, x)).min(1.0);
        return if a < 1.0 && lower > 0.5 {
            Tails {
                lower,
                upper: rest_of_small(a, x),
            }
        } else {
            Tails::from_lower(lower)
        };
    }
    Tails::from_upper((weight * a * fraction(a, x)).min(1.0))
}

/// `1 + x / (a + 1) + x² / ((a + 1)(a + 2)) + …` (DLMF 8.7.1).
fn series(a: f64, x: f64) -> f64 {
    let (mut term, mut sum, mut n) = (1.0, 1.0, a);
    for _ in 0..1000 {
        n += 1.0;
        term *= x / n;
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// The upper part for a small `a` and an `x` up to about 1, where the lower
/// is nearly everything: from DLMF 8.7.1's other form, whose first term is
/// what is left of 1.
fn rest_of_small(a: f64, x: f64) -> f64 {
    let first = a * libm::log(x) - log_gamma_step(a, 1.0);
    let (mut term, mut sum, mut n) = (1.0, 0.0, 0.0);
    for _ in 0..100 {
        n += 1.0;
        term *= -x / n;
        let part = term / (a + n);
        sum += part;
        if part.abs() < 1e-17 * sum.abs() {
            break;
        }
    }
    -libm::expm1(first) - libm::exp(first) * a * sum
}

/// The continued fraction of the upper part (DLMF 8.9.2), by Lentz's way.
fn fraction(a: f64, x: f64) -> f64 {
    let mut b = x + 1.0 - a;
    let mut c = f64::INFINITY;
    let mut d = 1.0 / b;
    let mut value = d;
    for i in 1..2000 {
        let n = f64::from(i);
        let step = -n * (n - a);
        b += 2.0;
        d = 1.0 / (step * d + b);
        c = b + step / c;
        let factor = c * d;
        value *= factor;
        if (factor - 1.0).abs() < 1e-16 {
            break;
        }
    }
    value
}

fn big(a: f64, x: Dd, weight: f64) -> Tails {
    if weight == 0.0 {
        return Tails::from_lower(if x.hi < a { 0.0 } else { 1.0 });
    }
    let at = x.value();
    let less = a - 1.0;
    let bend = less / (at * at);
    // How fast the density falls away from `x`.
    let slope = ((x - less) / x).value();
    let (up, slope) = if at > a { (1.0, slope) } else { (-1.0, -slope) };
    let part = integral(
        |s| {
            if up < 0.0 && s >= at {
                return f64::NEG_INFINITY;
            }
            less * log1p_less(up * s / at) - s * slope
        },
        slope,
        bend,
    );
    let part = (weight * a / at * part).min(1.0);
    if up > 0.0 {
        Tails::from_upper(part)
    } else {
        Tails::from_lower(part)
    }
}

/// The `x` at which the gamma distribution of shape `a` is cut into the
/// parts given.
pub(crate) fn gamma_inverse(a: f64, parts: Tails) -> f64 {
    if parts.lower <= 0.0 {
        return 0.0;
    }
    if parts.upper <= 0.0 {
        return f64::INFINITY;
    }
    // Near 0 the lower part is x^a / Γ(a + 1).
    let small = libm::exp((libm::log(parts.lower) + libm::lgamma(a + 1.0)) / a);
    let start = if a < 1.0 || small < 0.1 * a {
        if small < 0.5 || a >= 1.0 {
            small
        } else {
            // Past 1 the upper part falls nearly as e^-x.
            (-libm::log(parts.upper) - libm::lgamma(a)).max(0.5)
        }
    } else {
        // E. B. Wilson and M. M. Hilferty, "The distribution of
        // chi-square" (1931).
        let z = super::normal::normal_inverse(parts);
        let cube = 1.0 - 1.0 / (9.0 * a) + z / (3.0 * a.sqrt());
        if a > 1e30 {
            // As good as exact, the spread being next to nothing.
            return a * cube.powi(3);
        }
        if cube > 0.2 { a * cube.powi(3) } else { small }
    };
    if start == 0.0 {
        return 0.0;
    }
    solve(start, parts, |x| Curve {
        tails: gamma_tails(a, Dd::from(x)),
        density: a * poisson_weight(a, Dd::from(x)),
        bend: a - x,
    })
}
