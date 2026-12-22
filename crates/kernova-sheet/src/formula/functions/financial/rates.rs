//! Compound interest, worked out so that small rates lose no digits, and
//! finding the rate at which something is worth a given amount.

/// `(1+rate)^periods`.
///
/// `1+rate` cannot hold every digit of a small rate, and over hundreds of
/// periods what it drops adds up, so that is put back afterwards.
pub(super) fn growth(rate: f64, periods: f64) -> f64 {
    let base = 1.0 + rate;
    let dropped = if rate.abs() <= 1.0 {
        rate - (base - 1.0)
    } else {
        1.0 - (base - rate)
    };
    let power = base.powf(periods);
    if dropped == 0.0 || base <= 0.0 || power == 0.0 || power.is_infinite() {
        return power;
    }
    power * (periods * (dropped / base).ln_1p()).exp()
}

/// `(1+rate)^periods - 1`, exact even where that is close to 0.
pub(super) fn gain(rate: f64, periods: f64) -> f64 {
    let log = periods * rate.ln_1p();
    if log.abs() < 0.1 {
        log.exp_m1()
    } else {
        growth(rate, periods) - 1.0
    }
}

/// The logarithm of `to/from`, exact even where the two are close.
pub(super) fn log_ratio(from: f64, to: f64) -> f64 {
    let ratio = to / from;
    if (0.5..2.0).contains(&ratio) {
        ((to - from) / from).ln_1p()
    } else {
        ratio.ln()
    }
}

/// The rate per period at which `from` grows to `to`.
pub(super) fn growth_rate(from: f64, to: f64, periods: f64) -> f64 {
    let log = log_ratio(from, to) / periods;
    if log.abs() < 0.1 {
        log.exp_m1()
    } else {
        (to / from).powf(1.0 / periods) - 1.0
    }
}

/// What payments of 1 at the end of each period have come to after the
/// last.
pub(super) fn saved(rate: f64, periods: f64) -> f64 {
    if rate == 0.0 {
        periods
    } else {
        gain(rate, periods) / rate
    }
}

/// What payments of 1 at the end of each period are worth a period before
/// the first.
pub(super) fn present(rate: f64, periods: f64) -> f64 {
    if rate == 0.0 {
        periods
    } else {
        -gain(rate, -periods) / rate
    }
}

/// Payments one period apart, as a loan or a bond makes them.
pub(super) struct Payments {
    /// Periods until the first payment.
    pub wait: f64,
    pub first: f64,
    /// The payments after the first, and how many there are.
    pub regular: f64,
    pub count: f64,
    /// A sum paid at the end, and the periods between the first payment
    /// and it.
    pub last: f64,
    pub end: f64,
}

impl Payments {
    /// What they are worth today at a rate per period.
    pub fn worth(&self, rate: f64) -> f64 {
        let later = self.regular * present(rate, self.count);
        growth(rate, -self.wait) * (self.first + later + self.last * growth(rate, -self.end))
    }

    /// The rate per period at which they are worth `price`.
    pub fn rate(&self, price: f64, guess: f64) -> Option<f64> {
        root(guess, |rate| self.excess(price, rate))
    }

    /// What they are worth above `price` at a rate, and how fast that
    /// changes with the rate. Below 0, where the worth of the last
    /// payments has no bounds, both are what they come to at the end.
    fn excess(&self, price: f64, rate: f64) -> (f64, f64) {
        let Payments {
            wait,
            first,
            regular,
            count,
            last,
            end,
        } = *self;
        let base = 1.0 + rate;
        // The slope of `present` where its formula would lose all digits.
        let flat = (rate * count).abs() < 1e-4;
        if rate >= 0.0 {
            let now = growth(rate, -wait);
            let each = present(rate, count);
            let each_slope = if flat {
                -count * (count + 1.0) / 2.0
            } else {
                (count * growth(rate, -count) / base - each) / rate
            };
            let sum = last * growth(rate, -end);
            let worth = now * (first + regular * each + sum);
            let slope = now * (regular * each_slope - sum * end / base) - worth * wait / base;
            (worth - price, slope)
        } else {
            let after = growth(rate, end - count);
            let each = saved(rate, count) * after;
            let each_slope = if flat {
                -count * (count + 1.0) / 2.0
            } else {
                (count / base * after - each) / rate
            };
            let worth = first * growth(rate, end) + regular * each + last;
            let slope = regular * each_slope - last * end / base - worth * wait / base;
            (worth - price * growth(rate, wait + end), slope)
        }
    }
}

/// `ln(1+rate)` beyond which rates are not looked for: below, `1+rate` is
/// 0 to the last digit, and above it is past the greatest number.
const LOGS: (f64, f64) = (-36.0, 709.0);

/// A rate above -1 at which a function is 0. `f` gives the function's
/// value and its slope, both times any positive number.
///
/// Newton's method starting from the guess, as Excel has it, decides which
/// of several roots is found, but goes on until no digit changes any more.
/// Where it gets lost, the root nearest to the guess is taken.
pub(super) fn root(guess: f64, f: impl Fn(f64) -> (f64, f64)) -> Option<f64> {
    let rate = newton(guess, &f).or_else(|| {
        let near = search(guess, &f)?;
        // The search stops a few digits short.
        newton(near, &f)
            .filter(|rate| (rate - near).abs() <= 1e-6 * (1.0 + near))
            .or(Some(near))
    })?;
    // A rate of nothing is 0, not the rounding error next to it.
    let nothing = rate.abs() < 1e-9 && f(0.0).0 == 0.0;
    Some(if nothing { 0.0 } else { rate })
}

fn newton(guess: f64, f: &impl Fn(f64) -> (f64, f64)) -> Option<f64> {
    let mut rate = guess;
    let mut before = f64::INFINITY;
    for _ in 0..60 {
        let (value, slope) = f(rate);
        if value == 0.0 {
            return Some(rate);
        }
        let step = value / slope;
        let next = rate - step;
        if !next.is_finite() || next <= -1.0 {
            return None;
        }
        let size = step.abs();
        // Close to the root the steps shrink until they are only the error
        // of rounding.
        let close = size <= 1e-7 * (1.0 + next);
        if close && size * 1.5 >= before {
            return Some(rate);
        }
        if size <= f64::EPSILON * next.abs() {
            return Some(next);
        }
        before = size;
        rate = next;
    }
    None
}

/// A place in the search: the logarithm of `1+rate`, and what the function
/// gives there.
#[derive(Clone, Copy)]
struct Place {
    log: f64,
    value: f64,
    slope: f64,
}

impl Place {
    fn new(log: f64, f: &impl Fn(f64) -> (f64, f64)) -> Place {
        let (value, slope) = f(log.exp_m1());
        Place { log, value, slope }
    }

    fn is_across_from(&self, other: &Place) -> bool {
        self.value * other.value < 0.0
    }

    /// Whether the function comes closer to 0 for greater rates.
    fn comes_closer(&self) -> bool {
        self.value * self.slope < 0.0
    }
}

/// The change of sign nearest to the guess, closed in on.
fn search(guess: f64, f: &impl Fn(f64) -> (f64, f64)) -> Option<f64> {
    let mut low = Place::new(guess.ln_1p().clamp(LOGS.0, LOGS.1), f);
    let mut high = low;
    let mut width = 0.01;
    while low.log > LOGS.0 || high.log < LOGS.1 {
        let above = Place::new((high.log + width).min(LOGS.1), f);
        let below = Place::new((low.log - width).max(LOGS.0), f);
        let found = between(high, above, f).or_else(|| between(below, low, f));
        if found.is_some() {
            return found;
        }
        for (side, next) in [(&mut high, above), (&mut low, below)] {
            // Where the function is exactly 0, the sign it had before is
            // kept, so that the root there is found at the next place.
            if next.value != 0.0 {
                *side = next;
            } else {
                side.log = next.log;
            }
        }
        width *= 1.1;
    }
    None
}

/// A root between two places, if there is a change of sign or, where the
/// function turns back, one can be found at the turn.
fn between(low: Place, high: Place, f: &impl Fn(f64) -> (f64, f64)) -> Option<f64> {
    if low.is_across_from(&high) {
        return Some(close_in(low, high, f));
    }
    let (mut from, mut to) = (low, high);
    for _ in 0..50 {
        if !from.comes_closer() || to.comes_closer() {
            return None;
        }
        let turn = Place::new((from.log + to.log) / 2.0, f);
        if low.is_across_from(&turn) {
            return Some(close_in(low, turn, f));
        }
        if turn.comes_closer() {
            from = turn;
        } else {
            to = turn;
        }
    }
    None
}

/// The root between two places at which the function has opposite signs.
fn close_in(mut low: Place, mut high: Place, f: &impl Fn(f64) -> (f64, f64)) -> f64 {
    let mut log = (low.log + high.log) / 2.0;
    let mut before = high.log - low.log;
    for _ in 0..200 {
        let place = Place::new(log, f);
        if place.value == 0.0 {
            break;
        }
        if low.is_across_from(&place) {
            high = place;
        } else {
            low = place;
        }
        // The slope is one by the rate, and `d rate = (1+rate) d log`.
        let step = place.value / (place.slope * log.exp());
        let mut next = log - step;
        if !(next > low.log && next < high.log) || step.abs() * 2.0 > before {
            next = (low.log + high.log) / 2.0;
        }
        before = (next - log).abs();
        log = next;
        if before <= 1e-12 * log.abs().max(1e-3) {
            break;
        }
    }
    log.exp_m1()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_rates_keep_their_digits() {
        // By 50 digits with mpmath.
        let close = |a: f64, b: f64| assert!((a / b - 1.0).abs() < 1e-14, "{a} {b}");
        close(growth(0.01 / 365.0, 36500.0), 2.718_244_592_656_814);
        close(gain(1e-10, 12.0), 1.200_000_000_66e-9);
        close(saved(1e-9, 360.0), 360.000_064_620_007_7);
        close(present(1e-9, 360.0), 359.999_935_020_007_8);
        assert_eq!(growth(1.0, 3.0), 8.0);
        assert_eq!(growth(-1.5, 3.0), -0.125);
        assert_eq!(gain(0.5, 1.0), 0.5);
    }

    #[test]
    fn finds_two_roots_close_together() {
        // (rate-5)(rate-5.001), from where Newton's method leaves the
        // range.
        let f = |r: f64| (((r - 5.0) * (r - 5.001)), 2.0 * r - 10.001);
        let guess = |r: f64| (f(r).0, if r < 0.2 { 1e-9 } else { f(r).1 });
        assert!((search(0.1, &f).unwrap() - 5.0).abs() < 2e-3);
        assert!((root(0.1, guess).unwrap() - 5.0).abs() < 2e-3);
    }

    #[test]
    fn finds_the_root_the_guess_leads_to() {
        // (rate-0.1)(rate-2)
        let f = |r: f64| ((r - 0.1) * (r - 2.0), 2.0 * r - 2.1);
        assert_eq!(root(0.0, f), Some(0.1));
        assert_eq!(root(3.0, f), Some(2.0));
        assert_eq!(root(0.0, |r| (r * r + 1.0, 2.0 * r)), None);
        // Newton's method goes back and forth here.
        let f = |r: f64| ((r - 1e8).cbrt(), (r - 1e8).cbrt().powi(-2) / 3.0);
        assert!((root(0.1, f).unwrap() / 1e8 - 1.0).abs() < 1e-9);
    }
}
