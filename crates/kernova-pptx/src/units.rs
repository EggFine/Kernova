//! Reading the numbers of PresentationML attributes.

use kernova_slides::MAX_COORDINATE;

pub(crate) use kernova_ooxml::values::{is_true, parse_number, percentage};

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
        assert_eq!(coordinate("1e300"), Some(MAX_COORDINATE as f64));
        assert_eq!(length("-5"), Some(0.0));
        assert_eq!(emu(1e300), MAX_COORDINATE);
        assert_eq!(encode_uri(" a b\"<中>\n"), "a%20b%22%3C中%3E");
        assert_eq!(encode_uri(&encode_uri("a b")), "a%20b");
    }
}
