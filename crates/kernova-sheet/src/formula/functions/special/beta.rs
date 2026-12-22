//! The beta distribution, from which the binomial, F and t distributions
//! come.

use super::gamma::{log_gamma_step, stirling_error};
use super::inverse::{Curve, solve};
use super::normal::normal_inverse;
use super::tail::{integral, log1p_less};
use super::{Dd, Tails};
use std::f64::consts::PI;

/// With both parameters from this on, tails are integrated.
const BIG: f64 = 40.0;

/// `ln(Γ(a + b) / (Γ(a + 1) Γ(b)))` for `a` up to 1, with all its digits
/// even where `a` is next to nothing.
fn log_small(a: f64, b: f64) -> f64 {
    log_gamma_step(a, b) - log_gamma_step(a, 1.0)
}

/// `x^a y^b / (a B(a, b))`, where `y` is `1 - x`.
fn beta_weight(a: f64, b: f64, x: Dd, y: Dd) -> f64 {
    if x.hi <= 0.0 || y.hi <= 0.0 {
        return 0.0;
    }
    if a < 0.5 || b < 0.5 {
        let power = x.ln() * a + y.ln() * b;
        return if a < 0.5 {
            (power + log_small(a, b)).exp()
        } else {
            (power + log_small(b, a)).exp() * b / a
        };
    }
    // Loader's way, as for the binomial distribution; see `poisson_weight`.
    let n = Dd::sum(a, b);
    let deviance = Dd::from(a).ln_ratio(n * x) * a + Dd::from(b).ln_ratio(n * y) * b;
    let n = n.value();
    let errors = stirling_error(n) - stirling_error(a) - stirling_error(b);
    (-deviance + errors).exp() * (b / (2.0 * PI * a * n)).sqrt()
}

/// How fast the part of the beta distribution below `x` grows along the
/// logarithm of `x / y`, where `y` is `1 - x`. The density along `x` itself
/// is this divided by `x y`.
pub(crate) fn beta_growth(a: f64, b: f64, x: Dd, y: Dd) -> f64 {
    beta_weight(a, b, x, y) * a
}

/// The density of the t distribution at 0:
/// `Γ((freedom + 1) / 2) / (Γ(freedom / 2) √(π freedom))`.
pub(crate) fn student_peak(freedom: f64) -> f64 {
    libm::exp(log_gamma_step(0.5, freedom / 2.0)) / (PI * freedom).sqrt()
}

/// The parts of the beta distribution below and above `x`, known as
/// I_x(a, b) and I_y(b, a), where `y` is `1 - x`. Both are asked for so
/// that no digits are lost where `x` is near 1.
pub(crate) fn beta_tails(a: f64, b: f64, x: Dd, y: Dd) -> Tails {
    if x.hi <= 0.0 {
        return Tails::from_lower(0.0);
    }
    if y.hi <= 0.0 {
        return Tails::from_upper(0.0);
    }
    // How far `x` is below the mean.
    let below = (y * a - x * b).value();
    if a >= BIG && b >= BIG {
        return if below >= 0.0 {
            big(a, b, x, y)
        } else {
            big(b, a, y, x).swapped()
        };
    }
    if x.hi <= 0.6 && (b <= 1.0 || b * x.hi <= 1.0) {
        near_zero(a, b, x, y)
    } else if y.hi <= 0.6 && (a <= 1.0 || a * y.hi <= 1.0) {
        near_zero(b, a, y, x).swapped()
    } else if below >= 0.0 {
        Tails::from_lower(by_fraction(a, b, x, y, below))
    } else {
        Tails::from_lower(by_fraction(b, a, y, x, -below)).swapped()
    }
}

/// Both parts for an `x` so small that the power series is short
/// (DLMF 8.17.7).
fn near_zero(a: f64, b: f64, x: Dd, y: Dd) -> Tails {
    let at = x.value();
    let (mut term, mut sum, mut n) = (1.0, 0.0, 0.0);
    for _ in 0..200 {
        n += 1.0;
        term *= (n - b) * at / n;
        let part = term / (a + n);
        sum += part;
        if part.abs() <= 1e-17 * sum.abs() {
            break;
        }
    }
    // What multiplies the series is x^a / (a B(a, b)).
    let weight = beta_weight(a, b, x, y) * (-(y.ln() * b)).exp();
    let lower = (weight * (1.0 + a * sum)).min(1.0);
    if a < 1.0 && lower > 0.5 {
        let first = (x.ln() * a + log_small(a, b)).value();
        Tails {
            lower,
            upper: -libm::expm1(first) - weight * a * sum,
        }
    } else {
        Tails::from_lower(lower)
    }
}

/// The lower part for an `x` below the mean, by the continued fraction of
/// A. R. DiDonato and A. H. Morris, "Significant digit computation of the
/// incomplete beta function ratios" (1992), equation 9. `below` is how far
/// `x` is under the mean, times `a + b`.
fn by_fraction(a: f64, b: f64, x: Dd, y: Dd, below: f64) -> f64 {
    let weight = beta_weight(a, b, x, y) * a;
    if weight == 0.0 {
        return 0.0;
    }
    let (x, y) = (x.value(), y.value());
    let mut value = a / (a + 1.0) * (below + 1.0);
    let mut c = value;
    let mut d = 0.0;
    for i in 1..200_000 {
        let n = f64::from(i);
        let odd = a + 2.0 * n - 1.0;
        // In an order that keeps a tiny `x` with a huge `b`.
        let over = (a + n - 1.0) * ((a + b + n - 1.0) * x / odd) * (n * (b - n) * x / odd);
        let under =
            n + n * (b - n) * x / odd + (a + n) / (odd + 2.0) * (below + 1.0 + n * (1.0 + y));
        d = 1.0 / (under + over * d);
        c = under + over / c;
        let factor = c * d;
        value *= factor;
        if (factor - 1.0).abs() < 1e-16 {
            break;
        }
    }
    (weight / value).min(1.0)
}

/// Both parts for big parameters and an `x` below the mean.
fn big(a: f64, b: f64, x: Dd, y: Dd) -> Tails {
    let weight = beta_weight(a, b, x, y);
    if weight == 0.0 {
        return Tails::from_lower(0.0);
    }
    let slope = (Dd::from(a - 1.0) / x - Dd::from(b - 1.0) / y).value();
    let (x, y) = (x.value(), y.value());
    let bend = (a - 1.0) / (x * x) + (b - 1.0) / (y * y);
    let part = integral(
        |s| {
            if s >= x {
                return f64::NEG_INFINITY;
            }
            (a - 1.0) * log1p_less(-s / x) + (b - 1.0) * log1p_less(s / y) - s * slope
        },
        slope,
        bend,
    );
    // The density at `x` times the integral, which is relative to it.
    Tails::from_lower((weight * a / (x * y) * part).min(1.0))
}

/// Where the beta distribution is cut into the parts given, as the odds
/// `x / (1 - x)`.
pub(crate) fn beta_inverse(a: f64, b: f64, parts: Tails) -> f64 {
    if parts.lower <= 0.0 {
        return 0.0;
    }
    if parts.upper <= 0.0 {
        return f64::INFINITY;
    }
    let curve = |odds: f64| {
        let whole = Dd::sum(1.0, odds);
        let (x, y) = (Dd::from(odds) / whole, Dd::ONE / whole);
        Curve {
            tails: beta_tails(a, b, x, y),
            density: beta_growth(a, b, x, y),
            bend: (y * a - x * b).value(),
        }
    };
    solve(guess(a, b, parts), parts, curve)
}

fn guess(a: f64, b: f64, parts: Tails) -> f64 {
    // Near 0 the lower part is x^a / (a B(a, b)), and near 1 likewise.
    let near = |a: f64, b: f64, part: f64| {
        let log = if b > 1e6 && b > a {
            -a * libm::log(b + (a - 1.0) / 2.0)
        } else {
            libm::lgamma(b) - libm::lgamma(a + b)
        };
        libm::exp((libm::log(part) + libm::lgamma(a + 1.0) + log) / a)
    };
    let mean = a / (a + b);
    if parts.lower <= parts.upper {
        let x = near(a, b, parts.lower);
        if x < 0.1 * mean || a < 1.0 {
            return x.min(1e300);
        }
    } else {
        let y = near(b, a, parts.upper);
        if y < 0.1 * (1.0 - mean) || b < 1.0 {
            return 1.0 / y.clamp(1e-300, 1e300);
        }
    }
    // The logarithm of the odds is about normally distributed.
    let spread = (1.0 / a + 1.0 / b).sqrt();
    a / b * libm::exp((spread * normal_inverse(parts)).clamp(-50.0, 50.0))
}
