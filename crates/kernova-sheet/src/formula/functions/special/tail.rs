//! Tails of distributions with big parameters, by integrating the density.
//!
//! Series and continued fractions take more steps the bigger the
//! parameters: tens of thousands for a gamma distribution of 1e9 degrees.
//! The integral is as little work for them as for small ones, and as every
//! part of it is positive none of its digits are lost.

/// The places and weights of Gauss's rule for 16 points, one half of them
/// (Abramowitz and Stegun, table 25.4).
const GAUSS: [(f64, f64); 8] = [
    (0.989_400_934_991_649_9, 0.027_152_459_411_754_095),
    (0.944_575_023_073_232_6, 0.062_253_523_938_647_89),
    (0.865_631_202_387_831_7, 0.095_158_511_682_492_78),
    (0.755_404_408_355_003, 0.124_628_971_255_533_88),
    (0.617_876_244_402_643_8, 0.149_595_988_816_576_73),
    (0.458_016_777_657_227_4, 0.169_156_519_395_002_54),
    (0.281_603_550_779_258_9, 0.182_603_415_044_923_58),
    (0.095_012_509_837_637_44, 0.189_450_610_455_068_5),
];

/// Where `exp` of this counts for nothing beside 1.
const NOTHING: f64 = -40.0;

/// `ln(1 + u) - u` without the loss of digits near 0.
pub(super) fn log1p_less(u: f64) -> f64 {
    if !(-0.4..=0.5).contains(&u) {
        return libm::log1p(u) - u;
    }
    // ln(1 + u) = 2 atanh r with r = u / (2 + u), and 2 r - u = -r u.
    let r = u / (2.0 + u);
    let square = r * r;
    let mut sum = 0.0;
    let mut power = 1.0;
    let mut n = 3.0;
    loop {
        let term = power / n;
        sum += term;
        if term < 1e-18 {
            break;
        }
        power *= square;
        n += 2.0;
    }
    r * (2.0 * square * sum - u)
}

/// The integral of `exp(h(s))` for `s` from 0 until `h` has fallen so far
/// that nothing more is to be had. `h` starts at 0 with the slope
/// `-slope`, and bends downwards all the way, by about `bend` at the
/// start (minus its second derivative).
pub(super) fn integral(h: impl Fn(f64) -> f64, slope: f64, bend: f64) -> f64 {
    // Where a parabola would have fallen far enough; then, by secants, near
    // enough to where `h` has.
    let mut end = -2.0 * NOTHING / (slope + (slope * slope - 2.0 * NOTHING * bend).sqrt());
    for _ in 0..6 {
        let depth = h(end);
        if depth.is_finite() && (1.4 * NOTHING..=NOTHING).contains(&depth) {
            break;
        }
        // `h` falls faster and faster, by a power of its argument between
        // the first and, for small depths, somewhat more than the second.
        end *= if depth.is_finite() {
            (1.15 * NOTHING / depth).clamp(0.2, 4.0).powf(0.7)
        } else {
            0.5
        };
    }
    const PANELS: usize = 8;
    let half = end / (2 * PANELS) as f64;
    let mut sum = 0.0;
    // From the far end, so that the small parts are added first.
    for panel in (0..PANELS).rev() {
        let middle = half * (2 * panel + 1) as f64;
        for (place, weight) in GAUSS {
            let far = libm::exp(h(middle + half * place));
            let near = libm::exp(h(middle - half * place));
            sum += weight * (far + near);
        }
    }
    sum * half
}
