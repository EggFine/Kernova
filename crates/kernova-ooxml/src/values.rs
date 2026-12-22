//! Reading the values of attributes.

/// An integer attribute value. Some generators write decimals or
/// exponents, which are rounded; values that are not finite numbers are
/// `None`.
pub fn parse_number(value: &str) -> Option<f64> {
    let value = value.trim();
    if let Ok(integer) = value.parse::<i64>() {
        return Some(integer as f64);
    }
    value.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// An attribute that is a boolean: `1`, `true` or `on`.
pub fn is_true(value: &str) -> bool {
    matches!(value.trim(), "1" | "true" | "on")
}

/// An `ST_Percentage`, as a fraction: `50000` and `"50%"` are both 0.5.
pub fn percentage(value: &str) -> Option<f64> {
    let value = value.trim();
    match value.strip_suffix('%') {
        Some(percent) => parse_number(percent).map(|v| v / 100.0),
        None => parse_number(value).map(|v| v / 100_000.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(parse_number(" 12 "), Some(12.0));
        assert_eq!(parse_number("1.5E3"), Some(1500.0));
        assert_eq!(parse_number("NaN"), None);
        assert_eq!(parse_number("inf"), None);
        assert_eq!(parse_number("x"), None);
        assert_eq!(percentage("50000"), Some(0.5));
        assert_eq!(percentage("25%"), Some(0.25));
        assert!(is_true("1") && is_true("true") && !is_true("0"));
    }
}
