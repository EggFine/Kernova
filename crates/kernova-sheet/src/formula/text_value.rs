//! Text that stands for a number: `"12"+1`, `VALUE("1,234")`,
//! `DATEVALUE("2024/1/15")`.

/// The number a piece of text stands for where a number is needed, as
/// Excel reads it.
pub(crate) fn number_in(text: &str) -> Option<f64> {
    crate::input::parse_number(text).map(|(n, _)| n)
}
