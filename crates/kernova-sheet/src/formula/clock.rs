//! The date and time formulas see, and the seed of their random numbers.

use crate::format::date_to_serial;
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

thread_local! {
    static FIXED: Cell<Option<f64>> = const { Cell::new(None) };
}

/// Makes every recalculation on this thread see `serial` as the time, or
/// the real time again. For tests.
#[doc(hidden)]
pub fn fix_clock(serial: Option<f64>) {
    FIXED.set(serial);
}

/// The local date and time as a serial number.
pub(crate) fn now() -> f64 {
    if let Some(fixed) = FIXED.get() {
        return fixed;
    }
    let now = jiff::ZonedDateTime::now();
    let day = date_to_serial(
        i64::from(now.year()),
        i64::from(now.month()),
        i64::from(now.day()),
    )
    .unwrap_or(0.0);
    // Excel's NOW goes by hundredths of a second.
    let hundredths = i64::from(now.hour()) * 360_000
        + i64::from(now.minute()) * 6_000
        + i64::from(now.second()) * 100
        + i64::from(now.millisecond()) / 10;
    day + hundredths as f64 / 8_640_000.0
}

/// A seed no other recalculation has.
pub(crate) fn seed() -> u64 {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos() as u64);
    time ^ COUNT
        .fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed)
        .rotate_left(17)
}
