//! Finding where a distribution is cut into given parts.

use super::Tails;

/// A distribution at a point, along the logarithm of what is looked for.
pub(super) struct Curve {
    pub tails: Tails,
    /// How fast the lower part grows.
    pub density: f64,
    /// How fast the logarithm of the density grows.
    pub bend: f64,
}

/// The positive number at which `curve` has the parts wanted, starting
/// from a guess.
///
/// Along the logarithm of the number, the logarithm of either part bends
/// downwards all the way for the distributions here. Newton's method on it
/// therefore reaches the answer from anywhere, and with Halley's correction
/// it takes two or three steps from a fair guess.
pub(super) fn solve(start: f64, wanted: Tails, curve: impl Fn(f64) -> Curve) -> f64 {
    let lower = wanted.lower <= wanted.upper;
    let mut x = start;
    for _ in 0..200 {
        let at = curve(x);
        let (part, aim, sign) = if lower {
            (at.tails.lower, wanted.lower, 1.0)
        } else {
            (at.tails.upper, wanted.upper, -1.0)
        };
        if part == aim {
            break;
        }
        if part <= 0.0 || at.density <= 0.0 {
            // Too far out, or too far in, for Newton's method: walk towards
            // the side the part wanted lies on.
            x *= if lower == (part < aim) { 4.0 } else { 0.25 };
            if !(x > 0.0 && x.is_finite()) {
                break;
            }
            continue;
        }
        let ratio = part / aim;
        let log = if (0.5..2.0).contains(&ratio) {
            libm::log1p((part - aim) / aim)
        } else {
            libm::log(part) - libm::log(aim)
        };
        let slope = sign * at.density / part;
        let newton = log / slope;
        let halley = 1.0 - 0.5 * newton * (at.bend - slope);
        let step = (newton / halley.clamp(0.5, 2.0)).clamp(-60.0, 60.0);
        x *= libm::exp(-step);
        // What Halley's step leaves is about the cube of what was there.
        if !(x > 0.0 && x.is_finite()) || log.abs() < 1e-6 || step.abs() < 1e-16 {
            break;
        }
    }
    x
}
