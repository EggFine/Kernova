//! Reading the numbers of PresentationML attributes.

use kernova_slides::MAX_COORDINATE;

/// An integer attribute value. Some generators write decimals or
/// exponents, which are rounded; values that are not finite numbers are
/// `None`.
pub(crate) fn parse_number(value: &str) -> Option<f64> {
    let value = value.trim();
    if let Ok(integer) = value.parse::<i64>() {
        return Some(integer as f64);
    }
    value.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A coordinate in EMU, clamped to what Office Open XML can hold.
pub(crate) fn coordinate(value: &str) -> Option<f64> {
    parse_number(value).map(clamp_coordinate)
}

pub(crate) fn clamp_coordinate(value: f64) -> f64 {
    let max = MAX_COORDINATE as f64;
    value.clamp(-max, max)
}

/// A length in EMU: a coordinate that is not negative.
pub(crate) fn length(value: &str) -> Option<f64> {
    parse_number(value).map(|v| v.clamp(0.0, MAX_COORDINATE as f64))
}

/// Rounds a coordinate to whole EMU.
pub(crate) fn emu(value: f64) -> i64 {
    clamp_coordinate(value).round() as i64
}

/// An attribute that is a boolean: `1`, `true` or `on`.
pub(crate) fn is_true(value: &str) -> bool {
    matches!(value.trim(), "1" | "true" | "on")
}

/// An `ST_Percentage`, as a fraction: `50000` and `"50%"` are both 0.5.
pub(crate) fn percentage(value: &str) -> Option<f64> {
    let value = value.trim();
    match value.strip_suffix('%') {
        Some(percent) => parse_number(percent).map(|v| v / 100.0),
        None => parse_number(value).map(|v| v / 100_000.0),
    }
}

/// Escapes the characters that may not appear in a URI, which PowerPoint
/// rejects in hyperlink targets. Everything else, including non-ASCII
/// text, is kept. The importer escapes links the same way, so a link
/// reads back as it was written.
pub(crate) fn encode_uri(target: &str) -> String {
    let mut out = String::with_capacity(target.len());
    for ch in target.trim().chars() {
        if ch.is_control()
            || matches!(
                ch,
                ' ' | '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}'
            )
        {
            let mut buf = [0; 4];
            for byte in ch.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        } else {
            out.push(ch);
        }
    }
    out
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
        assert_eq!(coordinate("1e300"), Some(MAX_COORDINATE as f64));
        assert_eq!(length("-5"), Some(0.0));
        assert_eq!(emu(1e300), MAX_COORDINATE);
        assert_eq!(percentage("50000"), Some(0.5));
        assert_eq!(percentage("25%"), Some(0.25));
        assert!(is_true("1") && is_true("true") && !is_true("0"));
        assert_eq!(encode_uri(" a b\"<中>\n"), "a%20b%22%3C中%3E");
        assert_eq!(encode_uri(&encode_uri("a b")), "a%20b");
    }
}
