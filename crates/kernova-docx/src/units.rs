//! Conversions between the model's points and DOCX units.
//!
//! DOCX measures most lengths in twips (1/20 point), font sizes in half
//! points and automatic line spacing in 240ths of a line.

/// The largest length Word accepts for page sizes, indents and spacing:
/// 22 inches, in twips.
pub(crate) const MAX_TWIPS: i64 = 31_680;

/// Points to twips, rounded and clamped to what Word accepts.
pub(crate) fn twips(points: f32) -> i64 {
    scaled(points, 20.0, -MAX_TWIPS, MAX_TWIPS)
}

/// Points to twips for lengths that must not be negative.
pub(crate) fn unsigned_twips(points: f32) -> i64 {
    scaled(points, 20.0, 0, MAX_TWIPS)
}

/// Points to half points, the unit of `w:sz`. Word allows 1 to 1638 points.
pub(crate) fn half_points(points: f32) -> i64 {
    scaled(points, 2.0, 2, 3276)
}

/// A line-spacing multiple to 240ths of a line.
pub(crate) fn line_240ths(multiple: f32) -> i64 {
    scaled(multiple, 240.0, 1, MAX_TWIPS)
}

fn scaled(value: f32, factor: f32, min: i64, max: i64) -> i64 {
    if !value.is_finite() {
        return min.max(0);
    }
    // The clamp keeps the cast in range; `as` saturates anyway.
    ((value * factor).round() as i64).clamp(min, max)
}

/// Parses a DOCX length into points. A plain number is in the attribute's
/// own unit, of which there are `units_per_point` in a point (20 for twips,
/// 2 for half points); a number with a unit suffix (`12pt`, `2.5cm`, as
/// Strict OOXML allows) is converted from that unit.
pub(crate) fn parse_length(value: &str, units_per_point: f32) -> Option<f32> {
    let value = value.trim();
    let suffixes: [(&str, f32); 6] = [
        ("pt", 1.0),
        ("pc", 12.0),
        ("pi", 12.0),
        ("in", 72.0),
        ("cm", 72.0 / 2.54),
        ("mm", 72.0 / 25.4),
    ];
    let points = suffixes
        .iter()
        .find_map(|(suffix, factor)| {
            let number = value.strip_suffix(suffix)?;
            Some(number.trim().parse::<f32>().ok()? * factor)
        })
        .or_else(|| Some(value.parse::<f32>().ok()? / units_per_point))?;
    points.is_finite().then_some(points)
}

/// Parses a plain number, rejecting infinities and NaN.
pub(crate) fn parse_number(value: &str) -> Option<f32> {
    let number = value.trim().parse::<f32>().ok()?;
    number.is_finite().then_some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_to_docx_units() {
        assert_eq!(twips(89.85), 1797);
        assert_eq!(twips(-21.0), -420);
        assert_eq!(twips(f32::NAN), 0);
        assert_eq!(twips(1e9), MAX_TWIPS);
        assert_eq!(unsigned_twips(-5.0), 0);
        assert_eq!(half_points(10.5), 21);
        assert_eq!(half_points(0.0), 2);
        assert_eq!(line_240ths(1.15), 276);
    }

    #[test]
    fn parses_plain_and_universal_measures() {
        assert_eq!(parse_length("420", 20.0), Some(21.0));
        assert_eq!(parse_length("21", 2.0), Some(10.5));
        assert_eq!(parse_length("12pt", 20.0), Some(12.0));
        assert_eq!(parse_length("1in", 20.0), Some(72.0));
        assert!((parse_length("2.54cm", 20.0).unwrap() - 72.0).abs() < 1e-3);
        assert_eq!(parse_length("abc", 20.0), None);
        assert_eq!(parse_length("inf", 20.0), None);
        assert_eq!(parse_number(" 1.5 "), Some(1.5));
    }
}
