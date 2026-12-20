//! Finding text in paragraphs, and showing offsets to agents in characters.

use std::ops::Range;

/// Byte ranges of the places `needle` occurs in `haystack`, without
/// overlaps. Without `case_sensitive`, letters match in either case.
pub(crate) fn find_all(haystack: &str, needle: &str, case_sensitive: bool) -> Vec<Range<usize>> {
    if needle.is_empty() {
        return Vec::new();
    }
    if case_sensitive {
        return haystack
            .match_indices(needle)
            .map(|(start, found)| start..start + found.len())
            .collect();
    }
    let needle: Vec<char> = needle.chars().map(fold).collect();
    let mut found = Vec::new();
    let mut from = 0;
    while from < haystack.len() {
        match match_at(&haystack[from..], &needle) {
            Some(len) => {
                found.push(from..from + len);
                from += len;
            }
            None => {
                from += haystack[from..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    found
}

/// The byte length of `text`'s start if it matches the folded `needle`.
fn match_at(text: &str, needle: &[char]) -> Option<usize> {
    let mut len = 0;
    let mut chars = text.chars();
    for &want in needle {
        let have = chars.next()?;
        if fold(have) != want {
            return None;
        }
        len += have.len_utf8();
    }
    Some(len)
}

/// A character's lower case, as one character.
fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_without_overlaps_and_ignores_case() {
        assert_eq!(find_all("aaaa", "aa", true), vec![0..2, 2..4]);
        assert_eq!(
            find_all("Rust rust RUST", "rust", false),
            vec![0..4, 5..9, 10..14]
        );
        assert_eq!(find_all("Rust rust", "rust", true), vec![5..9]);
        assert_eq!(find_all("中文和中文", "中文", false), vec![0..6, 9..15]);
        assert!(find_all("text", "", false).is_empty());
    }

    #[test]
    fn excerpts_mark_cut_ends() {
        let text = "第一句话。第二句话。";
        let range = 15..18; // 第二句话 starts at byte 15: "第"
        assert_eq!(excerpt(text, range.clone(), 2), "…话。第二句…");
        assert_eq!(excerpt(text, range, 20), "第一句话。第二句话。");
        assert_eq!(char_offset(text, 15), 5);
    }
}
