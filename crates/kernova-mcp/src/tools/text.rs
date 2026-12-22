//! Showing matches, offsets and numbers to agents, who count characters.

use std::ops::Range;

/// How many characters come before byte `offset`.
pub(crate) fn char_offset(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())].chars().count()
}

/// Up to `chars` characters on each side of a match, with an ellipsis
/// where the paragraph goes on.
pub(crate) fn excerpt(text: &str, range: Range<usize>, chars: usize) -> String {
    let start = text[..range.start]
        .char_indices()
        .rev()
        .nth(chars.saturating_sub(1))
        .map_or(0, |(i, _)| i);
    let end = text[range.end..]
        .char_indices()
        .nth(chars)
        .map_or(text.len(), |(i, _)| range.end + i);
    let mut excerpt = String::new();
    if start > 0 {
        excerpt.push('…');
    }
    excerpt.push_str(&text[start..end]);
    if end < text.len() {
        excerpt.push('…');
    }
    excerpt
}

/// A number to two decimals.
pub(crate) fn round2(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpts_mark_cut_ends() {
        let text = "第一句话。第二句话。";
        let range = 15..18; // 第二句话 starts at byte 15: "第"
        assert_eq!(excerpt(text, range.clone(), 2), "…话。第二句…");
        assert_eq!(excerpt(text, range, 20), "第一句话。第二句话。");
        assert_eq!(char_offset(text, 15), 5);
    }
}
