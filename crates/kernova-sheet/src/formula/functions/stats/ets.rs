//! 统计: FORECAST.ETS, exponential smoothing with a trend and seasons.
//!
//! Microsoft says which model Excel fits (the AAA version of ETS: errors,
//! trend and seasons that add up) and what its options do, but not how it
//! finds the season's length, where the smoothing starts, or how it picks
//! the three smoothing parameters. Kernova does these as R. J. Hyndman and
//! others do in "Forecasting with Exponential Smoothing" (2008), and gives
//! the parameters in thousandths, as Excel does. Exact lines and exactly
//! repeating seasons go on exactly; for others the forecasts are near
//! Excel's but not the same to the last digit.

use super::super::special::{Tails, normal_inverse};
use super::super::{Call, Category::*, Func, NEW, func};
use super::single;
use crate::format::serial_to_date;
use crate::formula::eval::Calc;
use crate::formula::value::{Array, Res, Val, number};
use crate::{CellError, Value};

pub(in crate::formula::functions) const FUNCS: &[Func] = &[
    func(
        "FORECAST.ETS",
        Statistical,
        "target_date 要预测的日期或时间点，不早于已知数据的最后一个|values 已知的值|timeline 每个值对应的日期或数字，间隔必须相同|[seasonality] 季节长度，1 或省略为自动检测，0 为没有季节性|[data_completion] 缺少的点怎样补：1 或省略用相邻点的平均值，0 当作零|[aggregation] 同一时间有几个值时怎样合并：1 或省略为平均值，2 计数，3 非空计数，4 最大值，5 中位数，6 最小值，7 求和",
        "用带趋势和季节的指数平滑法，根据已有数据预测未来的值。微软没有公布平滑参数的选法，数据有波动时结果和 Excel 略有不同。",
        Call::Mixed("vrrv", |calc, a| {
            Val::from(forecast(calc, a).map(number))
        }),
    )
    .with(NEW),
    func(
        "FORECAST.ETS.CONFINT",
        Statistical,
        "target_date 要预测的日期或时间点，不早于已知数据的最后一个|values 已知的值|timeline 每个值对应的日期或数字，间隔必须相同|[confidence_level] 置信度，在 0 和 1 之间，省略为 0.95|[seasonality] 季节长度，1 或省略为自动检测，0 为没有季节性|[data_completion] 缺少的点怎样补：1 或省略用相邻点的平均值，0 当作零|[aggregation] 同一时间有几个值时怎样合并：1 或省略为平均值，2 计数，3 非空计数，4 最大值，5 中位数，6 最小值，7 求和",
        "返回 FORECAST.ETS 预测值的置信区间的一半宽度。微软没有公布平滑参数的选法，数据有波动时结果和 Excel 略有不同。",
        Call::Mixed("vrrv", |calc, a| {
            Val::from(interval(calc, a).map(number))
        }),
    )
    .with(NEW),
    func(
        "FORECAST.ETS.SEASONALITY",
        Statistical,
        "values 已知的值|timeline 每个值对应的日期或数字，间隔必须相同|[data_completion] 缺少的点怎样补：1 或省略用相邻点的平均值，0 当作零|[aggregation] 同一时间有几个值时怎样合并：1 或省略为平均值，2 计数，3 非空计数，4 最大值，5 中位数，6 最小值，7 求和",
        "返回在数据中检测到的季节长度，没有季节性时为 1。",
        Call::Mixed("rrv", |calc, a| {
            Val::from(
                Series::read(calc, &a[0], &a[1], options(a, 2))
                    .map(|series| Value::Number(season(&series) as f64)),
            )
        }),
    )
    .with(NEW),
    func(
        "FORECAST.ETS.STAT",
        Statistical,
        "values 已知的值|timeline 每个值对应的日期或数字，间隔必须相同|statistic_type 要哪一项：1 Alpha，2 Beta，3 Gamma，4 MASE，5 SMAPE，6 MAE，7 RMSE，8 检测到的步长|[seasonality] 季节长度，1 或省略为自动检测，0 为没有季节性|[data_completion] 缺少的点怎样补：1 或省略用相邻点的平均值，0 当作零|[aggregation] 同一时间有几个值时怎样合并：1 或省略为平均值，2 计数，3 非空计数，4 最大值，5 中位数，6 最小值，7 求和",
        "返回指数平滑预测的一项统计值：平滑参数、误差或时间步长。微软没有公布平滑参数的选法，数据有波动时结果和 Excel 略有不同。",
        Call::Mixed("rrv", |calc, a| {
            Val::from(statistic(calc, a).map(number))
        }),
    )
    .with(NEW),
];

/// The longest season Excel takes: the hours of a year.
const LONGEST_SEASON: usize = 8760;

/// A series with more points than this, those filled in included, is
/// refused.
const MOST_POINTS: f64 = 1_100_000.0;

/// How gaps are filled and values of one time are put together, as Excel
/// numbers it.
#[derive(Clone, Copy)]
struct Options<'a> {
    completion: Option<&'a Val>,
    aggregation: Option<&'a Val>,
}

/// The last two arguments, from `i` on.
fn options(args: &[Val], i: usize) -> Options<'_> {
    Options {
        completion: args.get(i),
        aggregation: args.get(i + 1),
    }
}

/// An optional whole number.
fn whole_or(arg: Option<&Val>, default: f64) -> Res<f64> {
    match arg {
        None | Some(Val::Missing) => Ok(default),
        Some(val) => single(val),
    }
}

/// What one step along the timeline is.
#[derive(Clone, Copy)]
enum Step {
    /// So many of the timeline's units.
    Units(f64),
    /// So many months.
    Months(i64),
}

/// The known values, one for each step.
struct Series {
    ys: Vec<f64>,
    step: Step,
    /// The step in the timeline's units.
    length: f64,
    last: f64,
}

/// A day as months since the year 0.
fn months(serial: f64) -> Option<i64> {
    let (year, month, _) = serial_to_date(serial)?;
    Some(year * 12 + i64::from(month) - 1)
}

/// Whether all are the same day of a month, or all the last ones.
fn monthly(times: &[f64]) -> bool {
    if times.iter().any(|t| *t < 1.0 || t.fract() != 0.0) {
        return false;
    }
    let day = |t: f64| serial_to_date(t).map(|(_, _, day)| day);
    times.iter().all(|t| day(*t).is_some())
        && (times.iter().all(|t| day(*t) == day(times[0]))
            || times.iter().all(|t| day(t + 1.0) == Some(1)))
}

impl Series {
    fn read(calc: &mut Calc, values: &Val, timeline: &Val, options: Options) -> Res<Series> {
        let completion = whole_or(options.completion, 1.0)?;
        let aggregation = whole_or(options.aggregation, 1.0)?;
        let (values, timeline) = (calc.array(values)?, calc.array(timeline)?);
        if values.len() != timeline.len() {
            return Err(CellError::Na);
        }
        if completion != 0.0 && completion != 1.0 {
            return Err(CellError::Num);
        }
        let mut points = points(&values, &timeline)?;
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut times = Vec::new();
        let mut known = Vec::new();
        for same in points.chunk_by(|a, b| a.0 == b.0) {
            times.push(same[0].0);
            known.push(together(same, aggregation)?);
        }
        let (step, length) = steps(&times)?;
        let places = times
            .iter()
            .map(|t| {
                let place = steps_between(step, times[0], *t);
                let near = place.round();
                // A little off is the rounding of times like 1/24.
                if (place - near).abs() > 1e-6 * near.max(1.0) || near > MOST_POINTS {
                    return Err(CellError::Num);
                }
                Ok(near as usize)
            })
            .collect::<Res<Vec<usize>>>()?;
        let count = places.last().map_or(0, |last| last + 1);
        // Excel fills in up to 30% of the points.
        if (count - known.len()) as f64 > 0.3 * count as f64 {
            return Err(CellError::Num);
        }
        let mut ys = vec![0.0; count];
        for (place, y) in places.iter().zip(&known) {
            ys[*place] = *y;
        }
        if completion == 1.0 {
            for (place, y) in places.windows(2).zip(known.windows(2)) {
                let gap = &mut ys[place[0] + 1..place[1]];
                let slope = (y[1] - y[0]) / (gap.len() + 1) as f64;
                for (i, missing) in gap.iter_mut().enumerate() {
                    *missing = y[0] + slope * (i + 1) as f64;
                }
            }
        }
        Ok(Series {
            ys,
            step,
            length,
            last: times[times.len() - 1],
        })
    }

    /// How many steps make the year of months, the week of days or the day
    /// of hours.
    fn calendar(&self) -> Option<usize> {
        let steps = match self.step {
            Step::Months(months) => 12.0 / months as f64,
            Step::Units(1.0) => 7.0,
            Step::Units(length) if (length * 24.0 - 1.0).abs() < 1e-6 => 24.0,
            Step::Units(_) => return None,
        };
        (steps >= 2.0 && steps.fract() == 0.0).then_some(steps as usize)
    }

    /// How many steps a time is past the last known one.
    fn ahead(&self, target: f64) -> Res<f64> {
        if target < self.last {
            return Err(CellError::Num);
        }
        let steps = steps_between(self.step, self.last, target);
        if (steps - steps.round()).abs() < 1e-6 * steps.max(1.0) {
            return Ok(steps.round());
        }
        Ok(steps)
    }
}

/// The times and the values at them. Places empty in both are passed over,
/// and a time without a value is a missing point.
fn points(values: &Array, timeline: &Array) -> Res<Vec<(f64, f64)>> {
    let mut points = Vec::new();
    let held = values.held_values().len().max(timeline.held_values().len());
    let all = |array: &Array| array.held().1 == array.cols();
    let count = if all(values) && all(timeline) && values.cols() == timeline.cols() {
        held
    } else {
        values.len()
    };
    for i in 0..count {
        match (timeline.nth(i), values.nth(i)) {
            (Value::Error(error), _) | (_, Value::Error(error)) => return Err(*error),
            (Value::Number(time), Value::Number(value)) => points.push((*time, *value)),
            (Value::Number(_) | Value::Empty, Value::Empty) => {}
            _ => return Err(CellError::Value),
        }
    }
    Ok(points)
}

/// The values of one time as one.
fn together(same: &[(f64, f64)], aggregation: f64) -> Res<f64> {
    let values = same.iter().map(|(_, value)| *value);
    let count = same.len() as f64;
    Ok(match aggregation {
        0.0 | 1.0 => values.sum::<f64>() / count,
        2.0 | 3.0 => count,
        4.0 => values.fold(f64::NEG_INFINITY, f64::max),
        5.0 => {
            let mut sorted: Vec<f64> = values.collect();
            sorted.sort_unstable_by(f64::total_cmp);
            let half = sorted.len() / 2;
            if sorted.len() % 2 == 1 {
                sorted[half]
            } else {
                sorted[half - 1].midpoint(sorted[half])
            }
        }
        6.0 => values.fold(f64::INFINITY, f64::min),
        7.0 => values.sum(),
        _ => return Err(CellError::Num),
    })
}

/// The step of a timeline in order, and its length in the timeline's units.
fn steps(times: &[f64]) -> Res<(Step, f64)> {
    if times.len() < 2 {
        return Err(CellError::Num);
    }
    let gaps: Vec<f64> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
    if monthly(times) {
        let least = times
            .windows(2)
            .filter_map(|pair| Some(months(pair[1])? - months(pair[0])?))
            .min()
            .unwrap_or(1);
        // Months are not alike; the length is that of most of them.
        let length = gaps
            .iter()
            .copied()
            .max_by_key(|gap| gaps.iter().filter(|other| *other == gap).count())
            .unwrap_or(0.0);
        return Ok((Step::Months(least.max(1)), length));
    }
    let least = gaps.iter().copied().fold(f64::INFINITY, f64::min);
    Ok((Step::Units(least), least))
}

fn steps_between(step: Step, from: f64, to: f64) -> f64 {
    match step {
        Step::Units(length) => (to - from) / length,
        Step::Months(length) => {
            let part = |t: f64| {
                let month = months(t)? as f64;
                // How far into its month a day is, the last days of all
                // months being alike.
                let (_, _, day) = serial_to_date(t)?;
                let (_, _, days) = (0..31)
                    .map(|i| t + f64::from(i))
                    .take_while(|next| months(*next) == months(t))
                    .last()
                    .and_then(serial_to_date)?;
                Some((month, f64::from(day), f64::from(days)))
            };
            match (part(from), part(to)) {
                (Some((m1, d1, n1)), Some((m2, d2, n2))) => {
                    let into = if d1 == n1 {
                        (d2 - n2) / n2
                    } else {
                        (d2 - d1) / n2
                    };
                    (m2 - m1 + into) / length as f64
                }
                _ => f64::NAN,
            }
        }
    }
}

/// The length of the season that the values repeat after, 1 for none: the
/// first at which they go together with themselves nearly as well as at
/// any other, or the calendar's own where that does nearly as well.
fn season(series: &Series) -> usize {
    let ys = &series.ys[series.ys.len().saturating_sub(2 * LONGEST_SEASON)..];
    let n = ys.len();
    if n < 4 {
        return 1;
    }
    let (start, slope) = straight(ys);
    let rest: Vec<f64> = ys
        .iter()
        .enumerate()
        .map(|(i, y)| y - start - slope * (i + 1) as f64)
        .collect();
    let size = ys.iter().map(|y| y.abs()).fold(0.0, f64::max);
    if rest.iter().all(|x| x.abs() <= 1e-9 * size) {
        return 1;
    }
    let together: Vec<f64> = (1..=n / 2)
        .map(|lag| {
            let (mut both, mut early, mut late) = (0.0, 0.0, 0.0);
            for (a, b) in rest.iter().zip(&rest[lag..]) {
                both += a * b;
                early += a * a;
                late += b * b;
            }
            both / (early * late).sqrt()
        })
        .collect();
    // Seasons are at least 2 long and peak: the values go together better
    // there than one step to either side.
    let peak = |lag: usize| {
        let here = together[lag - 1];
        here > together[lag - 2] && together.get(lag).is_none_or(|next| here >= *next)
    };
    // By chance alone values go together this well once in twenty times.
    let chance = |lag: usize| 2.0 / ((n - lag) as f64).sqrt();
    let best = (2..=n / 2)
        .filter(|lag| peak(*lag) && together[lag - 1] > chance(*lag))
        .map(|lag| together[lag - 1])
        .fold(0.0, f64::max);
    if best <= 0.0 {
        return 1;
    }
    if let Some(year) = series.calendar()
        && year <= n / 2
        && together[year - 1] >= 0.8 * best
    {
        return year;
    }
    (2..=n / 2)
        .find(|lag| peak(*lag) && together[lag - 1] >= 0.9 * best)
        .unwrap_or(1)
}

/// The start and slope of the line through values at 1, 2, 3 …
fn straight(ys: &[f64]) -> (f64, f64) {
    let n = ys.len() as f64;
    let middle = (n + 1.0) / 2.0;
    let mean = ys.iter().sum::<f64>() / n;
    let along: f64 = ys
        .iter()
        .enumerate()
        .map(|(i, y)| ((i + 1) as f64 - middle) * (y - mean))
        .sum();
    let slope = if n > 1.0 {
        along * 12.0 / (n * (n * n - 1.0))
    } else {
        0.0
    };
    (mean - slope * middle, slope)
}

/// Where the smoothing starts, or has got to.
#[derive(Clone)]
struct State {
    level: f64,
    trend: f64,
    /// What each place in the season adds, or one 0 without seasons.
    seasons: Vec<f64>,
}

/// The first state, as in section 2.6 of Hyndman's book: the seasons by
/// comparing each value with the mean of the season around it, and the
/// line through the first ten values without them.
fn start(ys: &[f64], period: usize) -> State {
    let n = ys.len();
    let mut seasons = vec![0.0; period];
    if period > 1 {
        // The sums of a season's values, from which the moving means come.
        let mut sums = vec![0.0];
        let mean = ys.iter().sum::<f64>() / n as f64;
        for y in ys {
            sums.push(sums[sums.len() - 1] + (y - mean));
        }
        let half = period / 2;
        let mut counts = vec![0u32; period];
        for i in half..n - half {
            let around = if period % 2 == 1 {
                sums[i + half + 1] - sums[i - half]
            } else {
                // The two ends of an even season count half each.
                let (low, high) = (i - half, i + half);
                (sums[high] - sums[low] + sums[high + 1] - sums[low + 1]) / 2.0
            };
            seasons[i % period] += ys[i] - mean - around / period as f64;
            counts[i % period] += 1;
        }
        for (season, count) in seasons.iter_mut().zip(&counts) {
            *season /= f64::from((*count).max(1));
        }
        let off = seasons.iter().sum::<f64>() / period as f64;
        for season in &mut seasons {
            *season -= off;
        }
    }
    let first: Vec<f64> = ys
        .iter()
        .take(10)
        .enumerate()
        .map(|(i, y)| y - seasons[i % period])
        .collect();
    let (level, trend) = straight(&first);
    State {
        level,
        trend,
        seasons,
    }
}

/// The smoothing parameters: how much of an error goes to the level, how
/// much of that to the trend, and how much of the rest to the season.
#[derive(Clone, Copy, PartialEq)]
struct Weights([f64; 3]);

/// Goes along the values, giving each and what was expected of it to
/// `seen`; the state after the last is what the forecasts start from.
fn smooth(ys: &[f64], first: &State, weights: Weights, mut seen: impl FnMut(f64, f64)) -> State {
    let Weights([alpha, beta, gamma]) = weights;
    let mut state = first.clone();
    let mut place = 0;
    for y in ys {
        let expected = state.level + state.trend + state.seasons[place];
        seen(*y, expected);
        let error = y - expected;
        state.level += state.trend + alpha * error;
        state.trend += alpha * beta * error;
        state.seasons[place] += gamma * (1.0 - alpha) * error;
        place += 1;
        if place == state.seasons.len() {
            place = 0;
        }
    }
    state
}

/// A model fitted to a series.
struct Model<'a> {
    ys: &'a [f64],
    first: State,
    weights: Weights,
    /// After the last value.
    end: State,
    /// The mean square of the errors.
    square: f64,
}

impl Model<'_> {
    fn fit(ys: &[f64], period: usize) -> Model<'_> {
        let first = start(ys, period);
        let error = |weights: Weights| {
            let mut sum = 0.0;
            smooth(ys, &first, weights, |y, expected| {
                sum += (y - expected) * (y - expected);
            });
            sum
        };
        let weights = least(period > 1, error);
        let mut sum = 0.0;
        let end = smooth(ys, &first, weights, |y, expected| {
            sum += (y - expected) * (y - expected);
        });
        Model {
            ys,
            first,
            weights,
            end,
            square: sum / ys.len() as f64,
        }
    }

    /// The forecast so many whole steps ahead; 0 is what the last value was
    /// taken to be.
    fn ahead(&self, steps: f64) -> f64 {
        let period = self.end.seasons.len();
        let place = (self.ys.len() + period - 1 + (steps % period as f64) as usize) % period;
        self.end.level + steps * self.end.trend + self.end.seasons[place]
    }

    /// How far a forecast so many whole steps ahead is off on average (its
    /// variance), as in Hyndman's book, table 6.1.
    fn variance(&self, steps: f64) -> f64 {
        let Weights([alpha, beta, gamma]) = self.weights;
        let (trend, season) = (alpha * beta, gamma * (1.0 - alpha));
        let period = self.end.seasons.len() as f64;
        // The errors 1 to `n` steps back each add the square of
        // alpha + trend j, and every season's length back `season` more.
        let n = (steps - 1.0).max(0.0);
        let mut sum = 1.0
            + n * alpha * alpha
            + alpha * trend * n * (n + 1.0)
            + trend * trend * n * (n + 1.0) * (2.0 * n + 1.0) / 6.0;
        if period > 1.0 {
            let turns = (n / period).floor();
            sum += turns * season * (2.0 * alpha + season)
                + season * trend * period * turns * (turns + 1.0);
        }
        self.square * sum
    }
}

/// The weights with the least error: the best of a coarse grid, moved step
/// by step until no thousandth more or less is better.
fn least(seasonal: bool, error: impl Fn(Weights) -> f64) -> Weights {
    const COARSE: [f64; 5] = [0.05, 0.2, 0.4, 0.65, 0.9];
    let mut starts = Vec::new();
    for alpha in COARSE {
        for beta in COARSE {
            for gamma in if seasonal { &COARSE[..] } else { &[0.0][..] } {
                let weights = Weights([alpha, beta, *gamma]);
                starts.push((error(weights), weights));
            }
        }
    }
    starts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let sides = if seasonal { 3 } else { 2 };
    let mut best = starts[0];
    for start in starts.into_iter().take(3) {
        let mut here = start;
        for step in [0.1, 0.05, 0.02, 0.01, 0.005, 0.002, 0.001] {
            // Each step is short, so this many are enough to cross over.
            for _ in 0..40 {
                let before = here.0;
                for side in 0..sides {
                    for by in [step, -step] {
                        let mut weights = here.1;
                        let moved = weights.0[side] + by;
                        weights.0[side] = ((moved * 1000.0).round() / 1000.0).clamp(0.0, 1.0);
                        let off = error(weights);
                        if off < here.0 {
                            here = (off, weights);
                        }
                    }
                }
                if here.0 >= before {
                    break;
                }
            }
        }
        if here.0 < best.0 {
            best = here;
        }
    }
    best.1
}

/// The season's length asked for, or found.
fn period(arg: Option<&Val>, series: &Series) -> Res<usize> {
    let asked = whole_or(arg, 1.0)?;
    if asked < 0.0 || asked.fract() != 0.0 || asked > LONGEST_SEASON as f64 {
        return Err(CellError::Num);
    }
    match asked as usize {
        0 => Ok(1),
        1 => Ok(season(series)),
        // Fewer than two seasons show nothing that repeats.
        asked if 2 * asked > series.ys.len() => Err(CellError::Num),
        asked => Ok(asked),
    }
}

/// A number of steps as the whole ones around it, and how far between.
fn around(steps: f64) -> (f64, f64) {
    (steps.floor(), steps - steps.floor())
}

fn forecast(calc: &mut Calc, args: &[Val]) -> Res<f64> {
    let target = single(&args[0])?;
    let series = Series::read(calc, &args[1], &args[2], options(args, 4))?;
    let period = period(args.get(3), &series)?;
    let (whole, part) = around(series.ahead(target)?);
    let model = Model::fit(&series.ys, period);
    let near = model.ahead(whole);
    if part == 0.0 {
        return Ok(near);
    }
    Ok(near + part * (model.ahead(whole + 1.0) - near))
}

fn interval(calc: &mut Calc, args: &[Val]) -> Res<f64> {
    let target = single(&args[0])?;
    let level = whole_or(args.get(3), 0.95)?;
    if level <= 0.0 || level >= 1.0 {
        return Err(CellError::Num);
    }
    let series = Series::read(calc, &args[1], &args[2], options(args, 5))?;
    let period = period(args.get(4), &series)?;
    let (whole, part) = around(series.ahead(target)?);
    let model = Model::fit(&series.ys, period);
    let out = (1.0 - level) / 2.0;
    let z = normal_inverse(Tails {
        lower: 1.0 - out,
        upper: out,
    });
    let near = model.variance(whole).sqrt();
    let next = model.variance(whole + 1.0).sqrt();
    Ok(z * (near + part * (next - near)))
}

fn statistic(calc: &mut Calc, args: &[Val]) -> Res<f64> {
    let kind = single(&args[2])?.trunc();
    if !(1.0..=8.0).contains(&kind) {
        return Err(CellError::Num);
    }
    let series = Series::read(calc, &args[0], &args[1], options(args, 4))?;
    let period = period(args.get(3), &series)?;
    if kind == 8.0 {
        return Ok(series.length);
    }
    let model = Model::fit(&series.ys, period);
    if kind <= 3.0 {
        return Ok(model.weights.0[kind as usize - 1]);
    }
    let count = series.ys.len() as f64;
    let (mut off, mut share) = (0.0, 0.0);
    smooth(model.ys, &model.first, model.weights, |y, expected| {
        off += (y - expected).abs();
        let size = y.abs() + expected.abs();
        if size > 0.0 {
            share += (y - expected).abs() / (size / 2.0);
        }
    });
    Ok(match kind as usize {
        4 => {
            // Beside the error of taking every value for the one before.
            let steps: f64 = series.ys.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
            if steps == 0.0 {
                return Err(CellError::Div0);
            }
            off / count / (steps / (count - 1.0))
        }
        5 => share / count,
        6 => off / count,
        _ => model.square.sqrt(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Monthly earnings from January 2015 that excelfunctions.net gives
    /// Excel's answers for.
    const EARNINGS: [f64; 28] = [
        879., 1259., 1230., 1471., 1638., 1371., 1562., 1526., 1125., 1340., 830., 726., 917.,
        1028., 1449., 1225., 1437., 1637., 1345., 1148., 1075., 928., 852., 752., 989., 1304.,
        1192., 1265.,
    ];

    #[test]
    fn near_what_excel_forecasts() {
        let model = Model::fit(&EARNINGS, 11);
        // Excel gives 1461.632054 and an alpha of 0.126.
        assert!((model.ahead(1.0) / 1461.632 - 1.0).abs() < 0.01);
        assert!((model.weights.0[0] - 0.126).abs() < 0.01);
    }

    #[test]
    fn the_spread_of_a_forecast_adds_up() {
        let model = Model {
            weights: Weights([0.3, 0.2, 0.4]),
            ..Model::fit(&EARNINGS, 4)
        };
        for steps in 1..12 {
            // One by one, as the closed form has it all at once.
            let sum: f64 = (1..steps)
                .map(|j| {
                    let season = if j % 4 == 0 { 0.4 * 0.7 } else { 0.0 };
                    (0.3 + 0.3 * 0.2 * f64::from(j) + season).powi(2)
                })
                .sum();
            let given = model.variance(f64::from(steps)) / model.square;
            assert!((given - 1.0 - sum).abs() < 1e-12, "{steps}: {given}");
        }
    }

    #[test]
    fn no_better_weights_are_near() {
        let first = start(&EARNINGS, 12);
        let error = |weights: Weights| {
            let mut sum = 0.0;
            smooth(&EARNINGS, &first, weights, |y, expected| {
                sum += (y - expected) * (y - expected);
            });
            sum
        };
        let found = error(least(true, error));
        for i in 0..=20 {
            for j in 0..=20 {
                for k in 0..=20 {
                    let weights = Weights([i, j, k].map(|n| f64::from(n) / 20.0));
                    assert!(error(weights) >= found - 1e-6, "{:?}", weights.0);
                }
            }
        }
    }
}
