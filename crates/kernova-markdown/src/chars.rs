//! Character classes the Markdown rules depend on.

/// How a character takes part in the CJK soft-break rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cjk {
    /// Not East Asian.
    No,
    /// Han, kana, CJK and full-width punctuation: text written without
    /// spaces between words.
    Strong,
    /// Punctuation that Chinese and Japanese share with Western text, such
    /// as `“` and `…`. It counts as CJK only next to a strong CJK character.
    Ambiguous,
}

/// Classifies `c` for [`joins_without_space`].
///
/// Hangul is deliberately left out: Korean separates words with spaces, so a
/// line break between two Hangul syllables stands for a space. This is the
/// segment-break rule of CSS Text Level 3, which browsers apply to the same
/// problem.
pub(crate) fn cjk_class(c: char) -> Cjk {
    match u32::from(c) {
        0x2E80..=0x2FDF // CJK and Kangxi radicals
        | 0x2FF0..=0x2FFF // ideographic description characters
        | 0x3000..=0x303F // CJK symbols and punctuation: 。、「」《》【】 and the ideographic space
        | 0x3040..=0x30FF // hiragana, katakana
        | 0x3100..=0x312F // bopomofo
        | 0x3190..=0x31FF // kanbun, bopomofo extended, CJK strokes, katakana extensions
        | 0x3200..=0x33FF // enclosed CJK letters, CJK compatibility
        | 0x3400..=0x4DBF // CJK extension A
        | 0x4E00..=0x9FFF // CJK unified ideographs
        | 0xF900..=0xFAFF // CJK compatibility ideographs
        | 0xFE10..=0xFE1F // vertical forms
        | 0xFE30..=0xFE6F // CJK compatibility forms, small form variants
        | 0xFF00..=0xFF9F // full-width ASCII (，：！？（）) and half-width katakana
        | 0xFFE0..=0xFFEF // full-width signs
        | 0x1B000..=0x1B16F // kana supplement and extensions
        | 0x20000..=0x3FFFF => Cjk::Strong, // CJK extensions B and later
        // ‘ ’ “ ” … — ·
        0x2018 | 0x2019 | 0x201C | 0x201D | 0x2026 | 0x2014 | 0x00B7 => Cjk::Ambiguous,
        _ => Cjk::No,
    }
}

/// Whether a soft line break between `before` and `after` disappears instead
/// of becoming a space: Chinese and Japanese writers wrap lines anywhere, and
/// the break is not a word boundary.
pub(crate) fn joins_without_space(before: Option<char>, after: Option<char>) -> bool {
    let (Some(before), Some(after)) = (before, after) else {
        return false;
    };
    let (before, after) = (cjk_class(before), cjk_class(after));
    before != Cjk::No && after != Cjk::No && (before == Cjk::Strong || after == Cjk::Strong)
}

/// Punctuation as CommonMark's emphasis rules see it: Unicode P and S
/// categories, approximated outside ASCII as "not a letter, digit or space".
/// The exporter only uses this to choose where to put delimiters; it checks
/// the result by parsing it again.
pub(crate) fn is_punctuation(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_punctuation()
    } else {
        !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control()
    }
}

/// A character that is neither whitespace nor punctuation.
pub(crate) fn is_word(c: char) -> bool {
    !c.is_whitespace() && !is_punctuation(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_and_japanese_join() {
        assert!(joins_without_space(Some('中'), Some('文')));
        assert!(joins_without_space(Some('，'), Some('文')));
        assert!(joins_without_space(Some('。'), Some('「')));
        assert!(joins_without_space(Some('か'), Some('な')));
        assert!(joins_without_space(Some('カ'), Some('漢')));
        assert!(joins_without_space(Some('“'), Some('你')));
        assert!(joins_without_space(Some('好'), Some('”')));
    }

    #[test]
    fn western_text_and_mixed_text_keep_the_space() {
        assert!(!joins_without_space(Some('a'), Some('b')));
        assert!(!joins_without_space(Some('中'), Some('a')));
        assert!(!joins_without_space(Some('a'), Some('中')));
        assert!(!joins_without_space(Some('”'), Some('“')));
        assert!(!joins_without_space(Some('한'), Some('국')));
        assert!(!joins_without_space(None, Some('中')));
        assert!(!joins_without_space(Some('中'), None));
    }

    #[test]
    fn punctuation_classes() {
        assert!(is_punctuation('*'));
        assert!(is_punctuation('：'));
        assert!(is_punctuation('“'));
        assert!(is_punctuation('©'));
        assert!(!is_punctuation('中'));
        assert!(!is_punctuation('a'));
        assert!(!is_punctuation(' '));
        assert!(is_word('中'));
        assert!(!is_word('\u{3000}'));
    }
}
