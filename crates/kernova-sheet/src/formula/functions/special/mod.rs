//! The special functions behind the statistical ones: the normal, gamma
//! and beta distributions, their tails and their inverses, and the
//! discrete distributions made of them.
//!
//! Everything here is right to 13 digits or more, the far tails included,
//! for parameters from 1e-6 to 1e7 and beyond, and takes some microseconds,
//! or half a millisecond where the arguments are absurd. A tail is always worked out itself
//! and never as what the other one leaves of 1, which is why functions
//! give both as [`Tails`]. What an argument is worked out from, like the
//! `x / 2` of a chi-squared distribution, is passed on as a [`Dd`] where
//! rounding it would show in the answer.
//!
//! Functions are taken from `libm` rather than the standard library, whose
//! last digits differ from system to system.

mod beta;
mod dd;
mod discrete;
mod gamma;
mod inverse;
mod normal;
mod tail;

pub(super) use beta::{beta_growth, beta_inverse, beta_tails, student_peak};
pub(super) use dd::Dd;
pub(super) use discrete::{
    Draw, binomial_between, binomial_inverse, binomial_tails, binomial_weight, hypergeometric_tail,
    hypergeometric_weight, negative_binomial_tail, negative_binomial_weight,
};
pub(super) use gamma::{gamma_inverse, gamma_tails, poisson_weight};
pub(super) use normal::{normal_density, normal_from_middle, normal_inverse, normal_tails};

/// The two parts a distribution is cut into at a point, each right to all
/// its digits however small it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tails {
    pub lower: f64,
    pub upper: f64,
}

impl Tails {
    fn from_lower(lower: f64) -> Tails {
        Tails {
            lower,
            upper: 1.0 - lower,
        }
    }

    fn from_upper(upper: f64) -> Tails {
        Tails {
            lower: 1.0 - upper,
            upper,
        }
    }

    fn swapped(self) -> Tails {
        Tails {
            lower: self.upper,
            upper: self.lower,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a line of `points.tsv` asks for.
    fn answers(name: &str, x: &[f64]) -> Vec<f64> {
        let both = |tails: Tails| vec![tails.lower, tails.upper];
        let parts = |lower: f64, upper: f64| Tails { lower, upper };
        match name {
            "gamma" => both(gamma_tails(x[0], Dd::from(x[1]))),
            "gamma inverse" => vec![gamma_inverse(x[0], parts(x[1], x[2]))],
            "poisson" => vec![poisson_weight(x[0], Dd::from(x[1]))],
            "beta" => both(beta_tails(
                x[0],
                x[1],
                Dd::ratio(x[2], x[3]),
                Dd::sum(x[3], -x[2]) / Dd::from(x[3]),
            )),
            "beta inverse" => vec![beta_inverse(x[0], x[1], parts(x[2], x[3]))],
            "beta density" => {
                let y = Dd::sum(1.0, -x[2]);
                vec![beta_growth(x[0], x[1], Dd::from(x[2]), y) / (x[2] * y.value())]
            }
            "normal" => both(normal_tails(Dd::from(x[0]))),
            "normal inverse" => vec![normal_inverse(parts(x[0], x[1]))],
            "binomial" => vec![binomial_weight(x[0], x[1], x[2])],
            "binomial tails" => both(binomial_tails(x[0], x[1], x[2])),
            "binomial between" => vec![binomial_between(x[0], x[1], x[2], x[3])],
            "binomial inverse" => vec![binomial_inverse(x[0], x[1], x[2])],
            "hypergeometric" => {
                let draw = Draw {
                    sample: x[1],
                    successes: x[2],
                    population: x[3],
                };
                vec![
                    hypergeometric_weight(x[0], draw),
                    hypergeometric_tail(x[0], draw),
                ]
            }
            other => panic!("{other}"),
        }
    }

    /// Reference values worked out with 50 digits or more by
    /// `tools/excel-answers/special_points.py`.
    #[test]
    fn right_to_thirteen_digits() {
        let more = std::env::var("KERNOVA_POINTS")
            .ok()
            .map(|path| std::fs::read_to_string(path).unwrap());
        let text = more.as_deref().unwrap_or(include_str!("points.tsv"));
        let mut worst: Vec<(f64, String)> = Vec::new();
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            let (name, rest) = line.split_once('\t').unwrap();
            let (given, wanted) = rest.split_once("\t=\t").unwrap();
            let read =
                |text: &str| -> Vec<f64> { text.split('\t').map(|n| n.parse().unwrap()).collect() };
            let start = std::time::Instant::now();
            let answers = answers(name, &read(given));
            let time = start.elapsed().as_micros();
            for (answer, wanted) in answers.iter().zip(read(wanted)) {
                // Below this a number has fewer digits to be right to.
                let off = if wanted.abs() < 1e-300 {
                    (answer - wanted).abs() / 1e-300
                } else {
                    ((answer - wanted) / wanted).abs()
                };
                worst.push((
                    if off.is_nan() { f64::INFINITY } else { off },
                    format!("{time} µs {line}: {answer:e} not {wanted:e}"),
                ));
            }
        }
        worst.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (off, line) in worst.iter().take(5) {
            println!("{off:.1e} {line}");
        }
        assert!(worst.len() > 500);
        assert!(worst[0].0 < 1e-13, "{:e} {}", worst[0].0, worst[0].1);
    }
}
