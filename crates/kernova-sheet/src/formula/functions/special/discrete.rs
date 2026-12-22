//! Distributions of counts. The counts are whole numbers.

use super::beta::beta_tails;
use super::gamma::stirling_error;
use super::normal::normal_inverse;
use super::tail::integral;
use super::{Dd, Tails};
use std::f64::consts::PI;

/// The chance of `k` successes in `n` trials that each succeed with the
/// chance `p`, `q` being `1 - p`.
fn binomial(k: f64, n: f64, p: Dd, q: Dd) -> f64 {
    if p.hi <= 0.0 {
        return if k == 0.0 { 1.0 } else { 0.0 };
    }
    if q.hi <= 0.0 {
        return if k == n { 1.0 } else { 0.0 };
    }
    let rest = n - k;
    if k == 0.0 {
        return (q.ln() * n).exp();
    }
    if rest == 0.0 {
        return (p.ln() * n).exp();
    }
    // Loader's way; see `poisson_weight`. The integral in `outwards` asks
    // for counts between the whole ones, where `rest` is rounded.
    let exact = Dd::sum(n, -k);
    let deviance = (Dd::from(k) / (p * n)).ln() * k + (exact / (q * n)).ln() * exact;
    let errors = stirling_error(n) - stirling_error(k) - stirling_error(rest);
    (-deviance + errors).exp() * (n / (2.0 * PI * k * rest)).sqrt()
}

/// The chance of `k` successes in `n` trials.
pub(crate) fn binomial_weight(k: f64, n: f64, p: f64) -> f64 {
    binomial(k, n, Dd::from(p), Dd::sum(1.0, -p))
}

/// The chances of at most `k` successes in `n` trials and of more.
pub(crate) fn binomial_tails(k: f64, n: f64, p: f64) -> Tails {
    if k < 0.0 {
        return Tails::from_lower(0.0);
    }
    if k >= n {
        return Tails::from_upper(0.0);
    }
    beta_tails(k + 1.0, n - k, Dd::from(p), Dd::sum(1.0, -p)).swapped()
}

/// The chance of `from` to `to` successes in `n` trials.
pub(crate) fn binomial_between(from: f64, to: f64, n: f64, p: f64) -> f64 {
    if p <= 0.0 || p >= 1.0 || to - from > 500.0 {
        let below = binomial_tails(from - 1.0, n, p);
        let up_to = binomial_tails(to, n, p);
        // The difference of the smaller parts loses the least.
        return if up_to.lower <= below.upper {
            up_to.lower - below.lower
        } else {
            below.upper - up_to.upper
        };
    }
    // From the most likely of them on outwards, each from the one before.
    let peak = ((n + 1.0) * p).floor().clamp(from, to);
    let odds = p / (1.0 - p);
    let mut sum = 1.0;
    let (mut term, mut k) = (1.0, peak);
    while k < to && term > 1e-18 {
        term *= (n - k) / (k + 1.0) * odds;
        k += 1.0;
        sum += term;
    }
    (term, k) = (1.0, peak);
    while k > from && term > 1e-18 {
        term *= k / ((n - k + 1.0) * odds);
        k -= 1.0;
        sum += term;
    }
    (sum * binomial_weight(peak, n, p)).min(1.0)
}

/// The fewest successes in `n` trials whose chance, or that of fewer, is
/// at least `alpha`.
pub(crate) fn binomial_inverse(n: f64, p: f64, alpha: f64) -> f64 {
    if p <= 0.0 || n <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return n;
    }
    let upper = 1.0 - alpha;
    // Chances that are `alpha` but for the last digits count as `alpha`.
    let enough = |k: f64| {
        let tails = binomial_tails(k, n, p);
        if alpha <= 0.5 {
            tails.lower >= alpha * (1.0 - 1e-14)
        } else {
            tails.upper <= upper * (1.0 + 1e-14)
        }
    };
    // As if normally distributed, with a correction for the skew.
    let z = normal_inverse(Tails {
        lower: alpha,
        upper,
    });
    let spread = (n * p * (1.0 - p)).sqrt();
    let skew = (1.0 - 2.0 * p) / 6.0 * (z * z - 1.0);
    let guess = (n * p + z * spread + skew).round().clamp(0.0, n);
    // Steps that double until the answer is between two counts, then halve.
    let (mut low, mut high, mut step) = (-1.0, n, 1.0);
    if enough(guess) {
        high = guess;
        while high - step > low {
            if enough(high - step) {
                high -= step;
                step *= 2.0;
            } else {
                low = high - step;
            }
        }
    } else {
        low = guess;
        while low + step < high {
            if enough(low + step) {
                high = low + step;
            } else {
                low += step;
                step *= 2.0;
            }
        }
    }
    while high - low > 1.0 {
        let middle = ((low + high) / 2.0).floor();
        if middle <= low || middle >= high {
            break;
        }
        if enough(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

/// The chance of `failures` before the `successes`th success.
pub(crate) fn negative_binomial_weight(failures: f64, successes: f64, p: f64) -> f64 {
    let trials = failures + successes;
    successes / trials * binomial_weight(successes, trials, p)
}

/// The chance of at most `failures` before the `successes`th success.
pub(crate) fn negative_binomial_tail(failures: f64, successes: f64, p: f64) -> f64 {
    beta_tails(successes, failures + 1.0, Dd::from(p), Dd::sum(1.0, -p)).lower
}

/// How many of a sample are to be found: the counts of a hypergeometric
/// distribution.
#[derive(Clone, Copy)]
pub(crate) struct Draw {
    pub sample: f64,
    pub successes: f64,
    pub population: f64,
}

impl Draw {
    /// The least and the most successes a sample can hold.
    fn bounds(self) -> (f64, f64) {
        (
            (self.sample + self.successes - self.population).max(0.0),
            self.sample.min(self.successes),
        )
    }
}

/// The chance of `k` successes in a sample drawn from a population.
pub(crate) fn hypergeometric_weight(k: f64, draw: Draw) -> f64 {
    let Draw {
        sample,
        successes,
        population,
    } = draw;
    let (least, most) = draw.bounds();
    if k < least || k > most {
        return 0.0;
    }
    if sample == population {
        return 1.0;
    }
    // As three binomial distributions of the same chance, any chance: with
    // the sample's share of the population none of them is far out.
    let p = Dd::ratio(sample, population);
    let q = Dd::ratio(population - sample, population);
    let failures = population - successes;
    binomial(k, successes, p, q) * binomial(sample - k, failures, p, q)
        / binomial(sample, population, p, q)
}

/// The chance of at most `k` successes in a sample.
pub(crate) fn hypergeometric_tail(k: f64, draw: Draw) -> f64 {
    let (least, most) = draw.bounds();
    if k < least {
        return 0.0;
    }
    if k >= most {
        return 1.0;
    }
    let mean = draw.sample * (draw.successes / draw.population);
    if k < mean {
        outwards(k, draw).min(1.0)
    } else {
        // More than `k` successes are fewer than `successes - k` among
        // what the sample leaves.
        let rest = Draw {
            sample: draw.population - draw.sample,
            ..draw
        };
        1.0 - outwards(draw.successes - k - 1.0, rest).min(1.0)
    }
}

/// The chance of at most `k` successes, for a `k` below the mean.
fn outwards(k: f64, draw: Draw) -> f64 {
    let (least, _) = draw.bounds();
    let failures = draw.population - draw.successes;
    // The chance of one success fewer, as a part of that of `k`.
    let fewer = |k: f64| {
        k / (draw.successes - k + 1.0) * ((failures - draw.sample + k) / (draw.sample - k + 1.0))
    };
    let first = hypergeometric_weight(k, draw);
    // How fast the chances fall and how fast that changes, at `k` itself
    // rather than from it to the next.
    let bend = libm::log(fewer(k)) - libm::log(fewer(k - 1.0));
    let slope = -libm::log(fewer(k)) - bend / 2.0;
    // How many of them count, if they lie as normally distributed ones.
    let count = 80.0 / (slope + (slope * slope + 80.0 * bend.max(0.0)).sqrt());
    if count.min(k - least) > 10_000.0 {
        // Too many to add up: the integral over them and the first terms
        // of what it differs by (Euler and Maclaurin, DLMF 2.10.1).
        // Counts between the whole ones are taken only as fine as every
        // number of the draw can be told apart, and the little that is off
        // is made up for.
        let grain = libm::exp2(f64::from(libm::ilogb(draw.population) - 50));
        let whole = integral(
            |s| {
                let near = (s / grain).round() * grain;
                if k - near <= least + 1.0 {
                    return f64::NEG_INFINITY;
                }
                let at = libm::log(hypergeometric_weight(k - near, draw) / first);
                at - (slope + bend * near) * (s - near)
            },
            slope,
            bend,
        );
        let third = 3.0 * bend * slope - slope.powi(3);
        return first * (whole + 0.5 + slope / 12.0 + third / 720.0);
    }
    let (mut term, mut sum, mut at) = (1.0, 1.0, k);
    while at > least && term > 1e-18 {
        term *= fewer(at);
        at -= 1.0;
        sum += term;
    }
    first * sum
}
