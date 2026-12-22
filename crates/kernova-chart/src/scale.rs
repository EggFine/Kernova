//! Axes as numbers: where they start and end, their steps, and where on
//! them a value is.

use crate::dates;
use crate::model::TimeUnit;

/// The most ticks an axis is given, however small a step a file asks for.
const MOST_TICKS: usize = 2000;

/// What an axis's settings fix; the rest is worked out from the data.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wanted {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub major: Option<f64>,
    pub minor: Option<f64>,
    pub log: Option<f64>,
    pub reversed: bool,
}

/// A value axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub min: f64,
    pub max: f64,
    pub major: f64,
    pub minor: f64,
    pub log: Option<f64>,
    pub reversed: bool,
}

/// The least of 1, 2 or 5 times a power of ten that is at least `size`.
fn nice(size: f64) -> f64 {
    if !(size.is_finite() && size > 0.0) {
        return 1.0;
    }
    let power = 10f64.powf(size.log10().floor());
    for step in [1.0, 2.0, 5.0, 10.0] {
        if step * power >= size * (1.0 - 1e-9) {
            return step * power;
        }
    }
    10.0 * power
}

/// The next larger nice step.
fn next(step: f64) -> f64 {
    nice(step * 1.5)
}

/// `value` as a whole number of `step`s, without the noise of dividing.
fn steps(value: f64, step: f64) -> f64 {
    let steps = value / step;
    if (steps - steps.round()).abs() < 1e-6 {
        steps.round()
    } else {
        steps
    }
}

impl Scale {
    /// The axis for data between `low` and `high`, with room for at most
    /// `most` steps, as Excel chooses it:
    ///
    /// - it starts at zero unless the data differ by less than a sixth of
    ///   the largest, and then half their difference before the least;
    /// - it ends with the first step a twentieth past the largest;
    /// - steps are 1, 2 or 5 times a power of ten.
    ///
    /// `whole` is for stacks of 100%: just from 0 to 1.
    pub fn of(data: Option<(f64, f64)>, wanted: &Wanted, most: f64, whole: bool) -> Scale {
        if let Some(base) = wanted.log.filter(|base| *base > 1.0) {
            return Scale::logarithmic(data, wanted, base);
        }
        let (low, high) = match data {
            Some((low, high)) if low.is_finite() && high.is_finite() => (low, high),
            _ => (0.0, 1.0),
        };
        let most = most.clamp(1.0, 100.0);
        // The ends before they are rounded out to whole steps.
        let (from, to) = if whole {
            (if low < 0.0 { -1.0 } else { 0.0 }, 1.0)
        } else if low >= 0.0 {
            let narrow = high > 0.0 && low < high && (high - low) / high < 1.0 / 6.0;
            let from = if narrow {
                low - (high - low) / 2.0
            } else {
                0.0
            };
            (from, high + (high - from) * 0.05)
        } else if high <= 0.0 {
            let narrow = low < high && (high - low) / -low < 1.0 / 6.0;
            let to = if narrow {
                high + (high - low) / 2.0
            } else {
                0.0
            };
            (low - (to - low) * 0.05, to)
        } else {
            let room = (high - low) * 0.05;
            (low - room, high + room)
        };
        let (from, to) = if to > from {
            (from, to)
        } else {
            (from, from + 1.0)
        };
        let start = wanted.min.unwrap_or(from);
        let mut end = wanted.max.unwrap_or(to);
        let mut start = start;
        if end <= start {
            // Nonsense, or data all on the wrong side of an end that is
            // fixed.
            if wanted.max.is_none() {
                end = start + (to - from).max(f64::MIN_POSITIVE);
            } else {
                start = end - (to - from).max(f64::MIN_POSITIVE);
            }
        }
        let round_out = |major: f64| {
            let min = match wanted.min {
                Some(_) => start,
                None => steps(start, major).floor() * major,
            };
            let max = match wanted.max {
                Some(_) => end,
                None => steps(end, major).ceil() * major,
            };
            (min, max)
        };
        let fixed = wanted
            .major
            .filter(|major| *major > 0.0 && major.is_finite());
        let major = fixed.unwrap_or_else(|| {
            let mut major = nice((end - start) / most);
            // Rounding out can add a step too many.
            for _ in 0..4 {
                let (min, max) = round_out(major);
                if steps(max - min, major) <= most + 1e-6 {
                    break;
                }
                major = next(major);
            }
            major
        });
        let (min, max) = round_out(major);
        Scale {
            min,
            max: if max > min { max } else { min + major },
            major,
            minor: wanted
                .minor
                .filter(|minor| *minor > 0.0 && *minor <= major)
                .unwrap_or(major / 5.0),
            log: None,
            reversed: wanted.reversed,
        }
    }

    fn logarithmic(data: Option<(f64, f64)>, wanted: &Wanted, base: f64) -> Scale {
        let positive = |value: Option<f64>| value.filter(|value| *value > 0.0 && value.is_finite());
        let (low, high) = data.unwrap_or((1.0, base));
        let low = positive(Some(low)).unwrap_or(1.0);
        let high = positive(Some(high)).unwrap_or(base).max(low);
        let power = |value: f64, up: bool| {
            let exponent = steps(value.ln(), base.ln());
            base.powf(if up {
                exponent.ceil()
            } else {
                exponent.floor()
            })
        };
        let min = positive(wanted.min).unwrap_or_else(|| power(low, false).min(1.0));
        let mut max = positive(wanted.max).unwrap_or_else(|| power(high, true));
        if max <= min {
            max = min * base;
        }
        Scale {
            min,
            max,
            major: wanted.major.filter(|major| *major > 1.0).unwrap_or(base),
            minor: wanted.minor.filter(|minor| *minor > 0.0).unwrap_or(base),
            log: Some(base),
            reversed: wanted.reversed,
        }
    }

    /// Where a value is, from 0 at the axis's start (left or bottom) to 1
    /// at its end; outside that for values off the axis. `None` where a
    /// logarithm is not to be had.
    pub fn share(&self, value: f64) -> Option<f64> {
        let share = match self.log {
            Some(_) if value > 0.0 => {
                (value.ln() - self.min.ln()) / (self.max.ln() - self.min.ln())
            }
            Some(_) => return None,
            None => (value - self.min) / (self.max - self.min),
        };
        share
            .is_finite()
            .then_some(if self.reversed { 1.0 - share } else { share })
    }

    /// The same, never off the axis.
    pub fn share_within(&self, value: f64) -> f64 {
        self.share(value)
            .unwrap_or(if self.reversed { 1.0 } else { 0.0 })
            .clamp(0.0, 1.0)
    }

    /// The value at a share of the way along.
    pub fn at(&self, share: f64) -> f64 {
        let share = if self.reversed { 1.0 - share } else { share };
        match self.log {
            Some(_) => (self.min.ln() + (self.max.ln() - self.min.ln()) * share).exp(),
            None => self.min + (self.max - self.min) * share,
        }
    }

    /// The value nearest zero on the axis: where bars stand, and where the
    /// other axis crosses by itself.
    pub fn base(&self) -> f64 {
        if self.log.is_some() {
            self.min
        } else {
            0f64.clamp(self.min, self.max)
        }
    }

    /// The values that have a label and a tick.
    pub fn ticks(&self) -> Vec<f64> {
        self.every(self.major)
    }

    /// The values between those that have a small tick.
    pub fn minor_ticks(&self) -> Vec<f64> {
        if self.log.is_some() {
            // The whole multiples between two powers.
            let mut ticks = Vec::new();
            for power in self.ticks() {
                let mut value = power * 2.0;
                while value < power * self.major * (1.0 - 1e-9)
                    && value <= self.max
                    && ticks.len() < MOST_TICKS
                {
                    ticks.push(value);
                    value += power;
                }
            }
            return ticks;
        }
        let major = steps(self.major, self.minor);
        self.every(self.minor)
            .into_iter()
            .enumerate()
            .filter(|(i, _)| major.fract() != 0.0 || i % (major as usize).max(1) != 0)
            .map(|(_, value)| value)
            .collect()
    }

    fn every(&self, step: f64) -> Vec<f64> {
        if self.log.is_some() {
            let mut ticks = Vec::new();
            let mut value = self.min;
            while value <= self.max * (1.0 + 1e-9) && ticks.len() < MOST_TICKS {
                ticks.push(value);
                value *= step;
            }
            return ticks;
        }
        let count = (steps(self.max - self.min, step).floor() as usize).min(MOST_TICKS);
        // Counted from the start, so that 0.1 thrice is 0.3; and what is
        // left of a rounding error at zero is nothing.
        (0..=count)
            .map(|i| {
                let value = self.min + step * i as f64;
                if value.abs() < step * 1e-9 {
                    0.0
                } else {
                    value
                }
            })
            .collect()
    }
}

/// The axis categories are on: names one after another, or dates.
#[derive(Clone, Debug, PartialEq)]
pub struct Bands {
    /// How many places it has.
    pub count: usize,
    /// Points in the middle of their places, rather than the first and the
    /// last on the ends.
    pub between: bool,
    pub reversed: bool,
    /// For dates: the first place's step, each point's step from it, and
    /// what a step is.
    pub dates: Option<DateSteps>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DateSteps {
    pub unit: TimeUnit,
    pub first: i64,
    pub of_points: Vec<Option<i64>>,
}

impl Bands {
    pub fn new(count: usize, between: bool, reversed: bool) -> Self {
        Bands {
            count: count.max(1),
            between,
            reversed,
            dates: None,
        }
    }

    /// An axis of dates: from the first to the last, or from one set date
    /// to another. The unit is the smallest the dates differ by, when none
    /// is given.
    pub fn of_dates(
        serials: &[Option<f64>],
        unit: Option<TimeUnit>,
        ends: (Option<f64>, Option<f64>),
        between: bool,
        reversed: bool,
        date1904: bool,
    ) -> Option<Self> {
        let known: Vec<f64> = serials.iter().copied().flatten().collect();
        let low = known.iter().copied().reduce(f64::min)?;
        let high = known.iter().copied().reduce(f64::max)?;
        let unit = unit.unwrap_or_else(|| smallest_unit(&known, date1904));
        let step = |serial: f64| dates::step(serial, unit, date1904);
        let first = step(ends.0.unwrap_or(low));
        let last = step(ends.1.unwrap_or(high)).max(first);
        Some(Bands {
            count: usize::try_from(last - first + 1)
                .unwrap_or(1)
                .min(1_000_000),
            between,
            reversed,
            dates: Some(DateSteps {
                unit,
                first,
                of_points: serials
                    .iter()
                    .map(|serial| serial.map(|serial| step(serial) - first))
                    .collect(),
            }),
        })
    }

    /// Where the middle of a place is, from 0 to 1.
    pub fn center(&self, place: f64) -> f64 {
        let share = if self.between {
            (place + 0.5) / self.count as f64
        } else if self.count > 1 {
            place / (self.count - 1) as f64
        } else {
            0.5
        };
        if self.reversed { 1.0 - share } else { share }
    }

    /// Where a point is, by its index in its series.
    pub fn of_point(&self, index: usize) -> Option<f64> {
        let place = match &self.dates {
            Some(dates) => (*dates.of_points.get(index)?)?,
            None => index as i64,
        };
        // A point off an axis with set ends is not drawn.
        (place >= 0 && place < self.count as i64).then(|| self.center(place as f64))
    }

    /// How wide a place is, as a share of the axis.
    pub fn width(&self) -> f64 {
        if self.between {
            1.0 / self.count as f64
        } else {
            1.0 / (self.count.max(2) - 1) as f64
        }
    }

    /// The edge before a place: where ticks between categories are.
    pub fn edge(&self, place: usize) -> f64 {
        let share = if self.between {
            place as f64 / self.count as f64
        } else if self.count > 1 {
            place as f64 / (self.count - 1) as f64
        } else {
            0.5
        };
        if self.reversed { 1.0 - share } else { share }
    }
}

fn smallest_unit(serials: &[f64], date1904: bool) -> TimeUnit {
    let distinct = |unit: TimeUnit| {
        let mut steps: Vec<i64> = serials
            .iter()
            .map(|serial| dates::step(*serial, unit, date1904))
            .collect();
        steps.sort_unstable();
        let mut days: Vec<i64> = serials.iter().map(|serial| serial.floor() as i64).collect();
        days.sort_unstable();
        days.dedup();
        let all = days.len();
        steps.dedup();
        steps.len() == all
    };
    if serials.len() < 2 {
        TimeUnit::Days
    } else if distinct(TimeUnit::Years) {
        TimeUnit::Years
    } else if distinct(TimeUnit::Months) {
        TimeUnit::Months
    } else {
        TimeUnit::Days
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(low: f64, high: f64, most: f64) -> Scale {
        Scale::of(Some((low, high)), &Wanted::default(), most, false)
    }

    fn ends(scale: &Scale) -> (f64, f64, f64) {
        (scale.min, scale.max, scale.major)
    }

    #[test]
    fn the_ends_are_those_excel_chooses() {
        // The chart Office starts from: 1.8 to 5.
        assert_eq!(ends(&auto(1.8, 5.0, 9.0)), (0.0, 6.0, 1.0));
        assert_eq!(ends(&auto(10.0, 100.0, 10.0)), (0.0, 120.0, 20.0));
        assert_eq!(ends(&auto(10.0, 45.0, 10.0)), (0.0, 50.0, 5.0));
        // Close together, away from zero.
        assert_eq!(ends(&auto(95.0, 100.0, 10.0)), (92.0, 101.0, 1.0));
        assert_eq!(ends(&auto(-30.0, 80.0, 10.0)), (-40.0, 100.0, 20.0));
        assert_eq!(ends(&auto(-45.0, -10.0, 10.0)), (-50.0, 0.0, 5.0));
        // Nothing to go by.
        assert_eq!(ends(&auto(5.0, 5.0, 10.0)), (0.0, 6.0, 1.0));
        let none = Scale::of(None, &Wanted::default(), 10.0, false);
        assert!(none.min == 0.0 && none.max > 0.0);
    }

    #[test]
    fn set_ends_and_steps_are_kept() {
        let wanted = Wanted {
            min: Some(3.0),
            max: Some(17.0),
            major: Some(4.0),
            ..Wanted::default()
        };
        let scale = Scale::of(Some((0.0, 100.0)), &wanted, 10.0, false);
        assert_eq!(scale.ticks(), [3.0, 7.0, 11.0, 15.0]);
        assert_eq!(scale.share(10.0), Some(0.5));
        // The wrong way round, it is still an axis.
        let wanted = Wanted {
            max: Some(-5.0),
            ..Wanted::default()
        };
        let scale = Scale::of(Some((1.0, 9.0)), &wanted, 10.0, false);
        assert!(scale.max == -5.0 && scale.min < scale.max);
    }

    #[test]
    fn ticks_are_the_numbers_they_say() {
        let scale = auto(0.02, 0.28, 10.0);
        assert_eq!(scale.major, 0.05);
        let written: Vec<String> = scale.ticks().iter().map(|t| format!("{t:.2}")).collect();
        assert_eq!(
            written,
            ["0.00", "0.05", "0.10", "0.15", "0.20", "0.25", "0.30"]
        );
        assert_eq!(auto(-30.0, 80.0, 10.0).ticks()[2], 0.0);
        assert_eq!(auto(1.8, 5.0, 9.0).minor_ticks().len(), 24);
    }

    #[test]
    fn a_logarithmic_axis_goes_in_powers() {
        let wanted = Wanted {
            log: Some(10.0),
            ..Wanted::default()
        };
        let scale = Scale::of(Some((3.0, 4200.0)), &wanted, 10.0, false);
        assert_eq!(scale.ticks(), [1.0, 10.0, 100.0, 1000.0, 10_000.0]);
        assert!((scale.share(100.0).unwrap() - 0.5).abs() < 1e-12);
        assert_eq!(scale.share(0.0), None);
        assert_eq!(scale.minor_ticks().len(), 32);
        assert_eq!(scale.base(), 1.0);
        let small = Scale::of(Some((0.02, 3.0)), &wanted, 10.0, false);
        assert!((small.min - 0.01).abs() < 1e-12);
    }

    #[test]
    fn a_reversed_axis_runs_backwards() {
        let wanted = Wanted {
            reversed: true,
            ..Wanted::default()
        };
        let scale = Scale::of(Some((0.0, 9.0)), &wanted, 10.0, false);
        assert_eq!(scale.share(0.0), Some(1.0));
        assert_eq!(scale.at(1.0), 0.0);
    }

    #[test]
    fn dates_keep_their_distances() {
        let day = |y, m, d| Some(dates::serial(y, m, d, false));
        let months = [day(2026, 1, 1), day(2026, 2, 1), day(2026, 6, 1)];
        let bands = Bands::of_dates(&months, None, (None, None), true, false, false).unwrap();
        assert_eq!(bands.count, 6);
        assert_eq!(bands.dates.as_ref().unwrap().unit, TimeUnit::Months);
        assert_eq!(bands.of_point(2), Some(bands.center(5.0)));
        let days = [day(2026, 1, 1), day(2026, 1, 3)];
        let bands = Bands::of_dates(&days, None, (None, None), true, false, false).unwrap();
        assert_eq!(bands.count, 3);
    }
}
