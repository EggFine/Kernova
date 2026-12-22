//! The arithmetic of trendlines, error bars, histograms and box plots.

use crate::model::{BinBy, Bins, Trend};

/// A line fitted to points.
#[derive(Clone, Debug, PartialEq)]
pub enum Fit {
    /// The coefficients of 1, x, x² and so on.
    Polynomial(Vec<f64>),
    /// a·e^(bx)
    Exponential(f64, f64),
    /// a·ln(x) + b
    Logarithmic(f64, f64),
    /// a·x^b
    Power(f64, f64),
}

impl Fit {
    pub fn at(&self, x: f64) -> Option<f64> {
        let y = match self {
            Fit::Polynomial(terms) => terms.iter().rev().fold(0.0, |sum, term| sum * x + term),
            Fit::Exponential(a, b) => a * (b * x).exp(),
            Fit::Logarithmic(a, b) if x > 0.0 => a * x.ln() + b,
            Fit::Power(a, b) if x > 0.0 => a * x.powf(*b),
            _ => return None,
        };
        y.is_finite().then_some(y)
    }

    /// As Excel writes it: `y = 2.5x + 1`, numbers written by `number`.
    pub fn equation(&self, number: &dyn Fn(f64) -> String) -> String {
        const RAISED: [&str; 7] = ["", "", "²", "³", "⁴", "⁵", "⁶"];
        match self {
            Fit::Polynomial(terms) => {
                let mut text = String::from("y =");
                let mut first = true;
                for (power, term) in terms.iter().enumerate().rev() {
                    if *term == 0.0 && terms.len() > 1 {
                        continue;
                    }
                    let sign = match (first, *term < 0.0) {
                        (true, false) => " ",
                        (true, true) => " -",
                        (false, false) => " + ",
                        (false, true) => " - ",
                    };
                    text.push_str(sign);
                    text.push_str(&number(term.abs()));
                    if power > 0 {
                        text.push('x');
                        text.push_str(RAISED.get(power).copied().unwrap_or(""));
                    }
                    first = false;
                }
                if first {
                    text.push_str(" 0");
                }
                text
            }
            Fit::Exponential(a, b) => format!("y = {}e^({}x)", number(*a), number(*b)),
            Fit::Logarithmic(a, b) => {
                let sign = if *b < 0.0 { '-' } else { '+' };
                format!("y = {}ln(x) {sign} {}", number(*a), number(b.abs()))
            }
            Fit::Power(a, b) => format!("y = {}x^({})", number(*a), number(*b)),
        }
    }
}

/// Fits a trend to points by least squares, and how well it fits: R².
/// `None` for a moving average, and where there are too few points or they
/// have no logarithm.
pub fn fit(trend: Trend, intercept: Option<f64>, points: &[(f64, f64)]) -> Option<(Fit, f64)> {
    let logs = |x: bool, y: bool| -> Option<Vec<(f64, f64)>> {
        points
            .iter()
            .map(|&(a, b)| {
                ((!x || a > 0.0) && (!y || b > 0.0))
                    .then(|| (if x { a.ln() } else { a }, if y { b.ln() } else { b }))
            })
            .collect()
    };
    let (fit, terms, fitted) = match trend {
        Trend::Linear => {
            let terms = polynomial(1, intercept, points)?;
            (Fit::Polynomial(terms.clone()), terms, points.to_vec())
        }
        Trend::Polynomial(order) => {
            let order = (order.clamp(2, 6) as usize).min(points.len().saturating_sub(1));
            let terms = polynomial(order, intercept, points)?;
            (Fit::Polynomial(terms.clone()), terms, points.to_vec())
        }
        Trend::Exponential => {
            let logs = logs(false, true)?;
            let fixed = intercept.filter(|a| *a > 0.0).map(f64::ln);
            let terms = polynomial(1, fixed, &logs)?;
            (Fit::Exponential(terms[0].exp(), terms[1]), terms, logs)
        }
        Trend::Logarithmic => {
            let logs = logs(true, false)?;
            let terms = polynomial(1, None, &logs)?;
            (Fit::Logarithmic(terms[1], terms[0]), terms, logs)
        }
        Trend::Power => {
            let logs = logs(true, true)?;
            let terms = polynomial(1, None, &logs)?;
            (Fit::Power(terms[0].exp(), terms[1]), terms, logs)
        }
        Trend::MovingAverage(_) => return None,
    };
    // How well it fits is said of what was fitted, logarithms and all.
    let mean = fitted.iter().map(|(_, y)| y).sum::<f64>() / fitted.len() as f64;
    let line = Fit::Polynomial(terms);
    let (mut off, mut spread) = (0.0, 0.0);
    for (x, y) in &fitted {
        off += (y - line.at(*x)?).powi(2);
        spread += (y - mean).powi(2);
    }
    let r_squared = if spread > 0.0 {
        1.0 - off / spread
    } else {
        1.0
    };
    Some((fit, r_squared))
}

/// The polynomial of an order nearest to points; `None` when they do not
/// determine one.
fn polynomial(order: usize, constant: Option<f64>, points: &[(f64, f64)]) -> Option<Vec<f64>> {
    let first = usize::from(constant.is_some());
    let unknown = order + 1 - first;
    if points.len() < unknown.max(2 - first) {
        return None;
    }
    // Worked out about the middle and in the points' own measure, or high
    // powers of years would leave nothing of the differences.
    let (middle, spread) = if first == 1 {
        let most = points.iter().map(|(x, _)| x.abs()).fold(0.0, f64::max);
        (0.0, most)
    } else {
        let low = points.iter().map(|(x, _)| *x).fold(f64::INFINITY, f64::min);
        let high = points
            .iter()
            .map(|(x, _)| *x)
            .fold(f64::NEG_INFINITY, f64::max);
        ((low + high) / 2.0, (high - low) / 2.0)
    };
    if !(spread > 0.0 && spread.is_finite()) {
        return None;
    }
    let mut rows = vec![vec![0.0; unknown + 1]; unknown];
    for (x, y) in points {
        let t = (x - middle) / spread;
        let powers: Vec<f64> = (first..=order).map(|power| t.powi(power as i32)).collect();
        for (row, a) in rows.iter_mut().zip(&powers) {
            for (cell, b) in row.iter_mut().zip(&powers) {
                *cell += a * b;
            }
            row[unknown] += a * (y - constant.unwrap_or(0.0));
        }
    }
    let solved = solve(rows)?;
    let mut scaled = vec![constant.unwrap_or(0.0)];
    if first == 0 {
        scaled.clear();
    }
    scaled.extend(solved);
    // Back from t to x: each power of (x - middle) / spread multiplied out.
    let mut terms = vec![0.0; order + 1];
    let mut power = vec![1.0];
    for coefficient in scaled {
        for (term, share) in terms.iter_mut().zip(&power) {
            *term += coefficient * share;
        }
        let mut raised = vec![0.0; power.len() + 1];
        for (i, share) in power.iter().enumerate() {
            raised[i] -= share * middle / spread;
            raised[i + 1] += share / spread;
        }
        power = raised;
    }
    terms.iter().all(|term| term.is_finite()).then_some(terms)
}

/// Solves linear equations, each row's last number what it comes to.
fn solve(mut rows: Vec<Vec<f64>>) -> Option<Vec<f64>> {
    let count = rows.len();
    for column in 0..count {
        let best = (column..count)
            .max_by(|a, b| rows[*a][column].abs().total_cmp(&rows[*b][column].abs()))?;
        rows.swap(column, best);
        let pivot = rows[column][column];
        if pivot.abs() < 1e-12 {
            return None;
        }
        for row in 0..count {
            if row == column {
                continue;
            }
            let share = rows[row][column] / pivot;
            let from = rows[column].clone();
            for (cell, value) in rows[row].iter_mut().zip(from) {
                *cell -= share * value;
            }
        }
    }
    Some((0..count).map(|i| rows[i][count] / rows[i][i]).collect())
}

/// The averages of each `period` points in a row, at the last of them.
pub fn moving_average(period: u32, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let period = (period.max(2)) as usize;
    points
        .windows(period)
        .map(|window| {
            let sum: f64 = window.iter().map(|(_, y)| y).sum();
            (window[period - 1].0, sum / period as f64)
        })
        .collect()
}

pub fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

/// The standard deviation of a sample.
pub fn deviation(values: &[f64]) -> f64 {
    let Some(mean) = mean(values).filter(|_| values.len() > 1) else {
        return 0.0;
    };
    let sum: f64 = values.iter().map(|value| (value - mean).powi(2)).sum();
    (sum / (values.len() - 1) as f64).sqrt()
}

/// The five numbers of a box plot, its mean and what lies outside.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxOf {
    pub low: f64,
    pub first: f64,
    pub median: f64,
    pub third: f64,
    pub high: f64,
    pub mean: f64,
    pub outliers: Vec<f64>,
    pub inside: Vec<f64>,
}

/// Gathers values into a box: whiskers reach the furthest values no more
/// than one and a half times the box's height away from it.
pub fn box_of(values: &[f64], inclusive: bool) -> Option<BoxOf> {
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    sorted.sort_by(f64::total_cmp);
    let count = sorted.len();
    if count == 0 {
        return None;
    }
    // Excel's QUARTILE.INC and QUARTILE.EXC.
    let quartile = |share: f64| {
        let at = if inclusive {
            share * (count - 1) as f64
        } else {
            share * (count + 1) as f64 - 1.0
        }
        .clamp(0.0, (count - 1) as f64);
        let below = at.floor() as usize;
        let above = (below + 1).min(count - 1);
        sorted[below] + (sorted[above] - sorted[below]) * at.fract()
    };
    let (first, median, third) = (quartile(0.25), quartile(0.5), quartile(0.75));
    let reach = 1.5 * (third - first);
    let near = |value: &f64| *value >= first - reach && *value <= third + reach;
    let inside: Vec<f64> = sorted.iter().copied().filter(near).collect();
    let outliers = sorted.iter().copied().filter(|v| !near(v)).collect();
    Some(BoxOf {
        low: inside.first().copied().unwrap_or(first).min(first),
        first,
        median,
        third,
        high: inside.last().copied().unwrap_or(third).max(third),
        mean: mean(&sorted)?,
        outliers,
        inside,
    })
}

/// A bin of a histogram: from, to, and how much is in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bin {
    /// `None` for everything below.
    pub from: Option<f64>,
    /// `None` for everything above.
    pub to: Option<f64>,
    pub count: f64,
}

/// Counts values into bins.
pub fn bins(values: &[f64], how: &Bins) -> Vec<Bin> {
    let known: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    let Some(low) = known.iter().copied().reduce(f64::min) else {
        return Vec::new();
    };
    let high = known.iter().copied().fold(low, f64::max);
    let start = how.underflow.unwrap_or(low);
    let end = how.overflow.unwrap_or(high);
    let spread = (end - start).max(0.0);
    let width = match how.by {
        BinBy::Width(width) if width > 0.0 && width.is_finite() => width,
        BinBy::Count(count) if count > 0 && spread > 0.0 => spread / f64::from(count),
        // Scott's rule, to as many digits as can be read.
        _ => {
            let width = 3.49 * deviation(&known) / (known.len() as f64).cbrt();
            if width > 0.0 {
                let step = 10f64.powf(width.log10().floor() - 1.0);
                (width / step).ceil() * step
            } else {
                1.0
            }
        }
    };
    let count = ((spread / width - 1e-9).ceil().max(1.0) as usize).min(1000);
    let mut bins = Vec::with_capacity(count + 2);
    if how.underflow.is_some() {
        bins.push(Bin {
            from: None,
            to: Some(start),
            count: 0.0,
        });
    }
    for i in 0..count {
        bins.push(Bin {
            from: Some(start + width * i as f64),
            to: Some(start + width * (i + 1) as f64),
            count: 0.0,
        });
    }
    if how.overflow.is_some() {
        if let Some(last) = bins.last_mut() {
            last.to = Some(end);
        }
        bins.push(Bin {
            from: Some(end),
            to: None,
            count: 0.0,
        });
    }
    for value in known {
        // Each edge is in the bin below it, or above when `closed_left`;
        // but the very first and last are never left out.
        let into = bins.iter().position(|bin| match bin.to {
            Some(to) if how.closed_left => value < to,
            Some(to) => value <= to + width * 1e-9,
            None => true,
        });
        let last = bins.len() - 1;
        bins[into.unwrap_or(last)].count += 1.0;
    }
    bins
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6 * b.abs().max(1.0)
    }

    #[test]
    fn trends_find_the_line_the_points_are_on() {
        let points = |f: &dyn Fn(f64) -> f64| -> Vec<(f64, f64)> {
            (1..=8).map(|x| (f64::from(x), f(f64::from(x)))).collect()
        };
        let (line, r) = fit(Trend::Linear, None, &points(&|x| 2.0 * x + 3.0)).unwrap();
        assert!(near(line.at(20.0).unwrap(), 43.0) && near(r, 1.0));
        let cubic = |x: f64| x.powi(3) - 4.0 * x + 0.5;
        let (line, _) = fit(Trend::Polynomial(3), None, &points(&cubic)).unwrap();
        assert!(near(line.at(10.0).unwrap(), cubic(10.0)));
        let (line, _) = fit(Trend::Power, None, &points(&|x| 3.0 * x.powf(1.5))).unwrap();
        assert!(near(line.at(9.0).unwrap(), 81.0));
        let (line, _) = fit(
            Trend::Exponential,
            None,
            &points(&|x| 2.0 * (0.3 * x).exp()),
        )
        .unwrap();
        assert!(near(line.at(0.0).unwrap(), 2.0));
        let (line, _) = fit(Trend::Logarithmic, None, &points(&|x| 4.0 * x.ln() - 1.0)).unwrap();
        assert!(near(line.at(1.0).unwrap(), -1.0));
        // Through a set crossing.
        let (line, _) = fit(Trend::Linear, Some(1.0), &points(&|x| 2.0 * x + 1.0)).unwrap();
        assert!(near(line.at(0.0).unwrap(), 1.0) && near(line.at(3.0).unwrap(), 7.0));
        assert!(fit(Trend::Power, None, &[(0.0, 1.0), (1.0, 2.0)]).is_none());
        assert!(fit(Trend::Linear, None, &[(1.0, 1.0), (1.0, 2.0)]).is_none());
    }

    #[test]
    fn years_do_not_wear_a_polynomial_out() {
        let points: Vec<(f64, f64)> = (2000..2026)
            .map(|year| {
                let t = f64::from(year - 2010);
                (f64::from(year), 5.0 + t * 2.0 - 0.3 * t * t)
            })
            .collect();
        let (line, r) = fit(Trend::Polynomial(2), None, &points).unwrap();
        assert!((line.at(2010.0).unwrap() - 5.0).abs() < 1e-3 && r > 0.999_999);
    }

    #[test]
    fn an_equation_is_written_as_excel_does() {
        let number = |x: f64| format!("{x}");
        let line = Fit::Polynomial(vec![-1.5, 2.0]);
        assert_eq!(line.equation(&number), "y = 2x - 1.5");
        let curve = Fit::Polynomial(vec![1.0, 0.0, -3.0]);
        assert_eq!(curve.equation(&number), "y = -3x² + 1");
    }

    #[test]
    fn a_box_leaves_out_what_is_too_far() {
        let values = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 40.0];
        let made = box_of(&values, false).unwrap();
        assert_eq!((made.first, made.median, made.third), (2.25, 4.5, 6.75));
        assert_eq!((made.low, made.high), (1.0, 7.0));
        assert_eq!(made.outliers, [40.0]);
        let inclusive = box_of(&values, true).unwrap();
        assert_eq!((inclusive.first, inclusive.third), (2.75, 6.25));
        assert!(box_of(&[], false).is_none());
        assert_eq!(box_of(&[2.0], false).unwrap().median, 2.0);
    }

    #[test]
    fn bins_hold_every_value_once() {
        let values: Vec<f64> = (0..=20).map(f64::from).collect();
        for how in [
            Bins::default(),
            Bins {
                by: BinBy::Width(5.0),
                ..Bins::default()
            },
            Bins {
                by: BinBy::Count(4),
                closed_left: true,
                ..Bins::default()
            },
            Bins {
                by: BinBy::Width(4.0),
                underflow: Some(3.0),
                overflow: Some(15.0),
                ..Bins::default()
            },
        ] {
            let made = bins(&values, &how);
            assert_eq!(made.iter().map(|bin| bin.count).sum::<f64>(), 21.0);
        }
        let made = bins(
            &values,
            &Bins {
                by: BinBy::Width(5.0),
                ..Bins::default()
            },
        );
        let counts: Vec<f64> = made.iter().map(|bin| bin.count).collect();
        assert_eq!(counts, [6.0, 5.0, 5.0, 5.0]);
    }
}
