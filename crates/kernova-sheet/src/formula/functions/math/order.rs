//! The statistics AGGREGATE and SUBTOTAL take of a list of numbers.
//! AGGREGATE's own middle, order and spread are kept here, apart from the
//! statistical functions of the same names.

use crate::CellError;
use crate::formula::value::Res;

pub(super) fn sum(numbers: &[f64]) -> f64 {
    numbers.iter().sum()
}

/// `#DIV/0!` of nothing.
pub(super) fn mean(numbers: &[f64]) -> Res<f64> {
    if numbers.is_empty() {
        return Err(CellError::Div0);
    }
    Ok(sum(numbers) / numbers.len() as f64)
}

/// The product, 0 of nothing.
pub(super) fn product(numbers: &[f64]) -> f64 {
    if numbers.is_empty() {
        0.0
    } else {
        numbers.iter().product()
    }
}

/// The greatest or least, 0 of nothing.
pub(super) fn most(numbers: &[f64], f: fn(f64, f64) -> f64) -> f64 {
    numbers.iter().copied().reduce(f).unwrap_or(0.0)
}

/// The variance, of a sample if one is `less`.
pub(super) fn variance(numbers: &[f64], less: usize) -> Res<f64> {
    if numbers.len() <= less {
        return Err(CellError::Div0);
    }
    let mean = mean(numbers)?;
    let (mut squares, mut rest) = (0.0, 0.0);
    for n in numbers {
        let off = n - mean;
        squares += off * off;
        rest += off;
    }
    // The mean is rounded, and `rest` is what that did.
    squares -= rest * rest / numbers.len() as f64;
    Ok(squares.max(0.0) / (numbers.len() - less) as f64)
}

pub(super) fn sorted(numbers: &[f64]) -> Vec<f64> {
    let mut sorted = numbers.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    sorted
}

/// The number at a place counted from 0, between two places by the
/// straight line from one to the other.
fn between(sorted: &[f64], place: f64) -> Res<f64> {
    let low = place.floor();
    let at = |place: f64| sorted.get(place as usize).copied().ok_or(CellError::Num);
    let from = at(low)?;
    if place == low {
        return Ok(from);
    }
    Ok(from + (place - low) * (at(low + 1.0)? - from))
}

pub(super) fn median(numbers: &[f64]) -> Res<f64> {
    let sorted = sorted(numbers);
    if sorted.is_empty() {
        return Err(CellError::Num);
    }
    let half = sorted.len() / 2;
    Ok(if sorted.len() % 2 == 1 {
        sorted[half]
    } else {
        (sorted[half - 1] + sorted[half]) / 2.0
    })
}

/// The number there is most often, and of several the first; `#N/A` if
/// each is there once.
pub(super) fn mode(numbers: &[f64]) -> Res<f64> {
    let mut places: Vec<(f64, usize)> = numbers.iter().copied().zip(0..).collect();
    places.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut best: Option<(usize, usize, f64)> = None;
    for same in places.chunk_by(|a, b| a.0 == b.0) {
        let (n, first) = same[0];
        let better = best
            .is_none_or(|(count, at, _)| same.len() > count || same.len() == count && first < at);
        if same.len() > 1 && better {
            best = Some((same.len(), first, n));
        }
    }
    best.map(|(.., n)| n).ok_or(CellError::Na)
}

/// The `k`-th from the start of a sorted list; a `k` between two whole
/// numbers is the greater.
pub(super) fn kth(sorted: &[f64], k: f64) -> Res<f64> {
    let k = k.ceil();
    if k < 1.0 || k > sorted.len() as f64 {
        return Err(CellError::Num);
    }
    Ok(sorted[k as usize - 1])
}

/// The number a share `k` of a sorted list is below, 0 and 1 included.
pub(super) fn percentile_inc(sorted: &[f64], k: f64) -> Res<f64> {
    if sorted.is_empty() || !(0.0..=1.0).contains(&k) {
        return Err(CellError::Num);
    }
    between(sorted, k * (sorted.len() - 1) as f64)
}

/// The same with 0 and 1 left out: from 1/(n+1) to n/(n+1).
pub(super) fn percentile_exc(sorted: &[f64], k: f64) -> Res<f64> {
    let place = k * (sorted.len() + 1) as f64 - 1.0;
    if !(0.0..1.0).contains(&k) || place < 0.0 || place > sorted.len() as f64 - 1.0 {
        return Err(CellError::Num);
    }
    between(sorted, place)
}
