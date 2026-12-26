//! Line breaking for mixed Chinese, Japanese, Korean and Latin text.
//!
//! A simplified form of Unicode line breaking (UAX #14) with the Chinese and
//! Japanese rules that matter most (禁则): closing punctuation never starts a
//! line and opening punctuation never ends one. Latin text breaks after
//! spaces and hyphens; East Asian text breaks between any two characters.

/// How a character takes part in line breaking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharClass {
    /// A space a line may break after. Spaces at the end of a line hang past
    /// the margin instead of wrapping.
    Space,
    /// A character a line may break before or after, such as a Han
    /// character.
    Ideographic,
    /// Punctuation that must not start a line, such as `，` or `)`.
    Close,
    /// Punctuation that must not end a line, such as `（` or `(`.
    Open,
    /// A hyphen, after which a line may break.
    Hyphen,
    /// Letters, digits and everything else; lines do not break inside a run
    /// of them.
    Other,
}

pub fn classify(c: char) -> CharClass {
    match c {
        ' ' | '\u{3000}' | '\u{2002}'..='\u{200A}' => CharClass::Space,
        '-' | '\u{2010}' | '\u{2013}' => CharClass::Hyphen,
        _ if is_closing(c) => CharClass::Close,
        _ if is_opening(c) => CharClass::Open,
        // An inline image breaks like a Chinese character, on either side.
        _ if is_east_asian(c) || c == kernova_document::IMAGE_CHAR => CharClass::Ideographic,
        _ => CharClass::Other,
    }
}

fn is_closing(c: char) -> bool {
    matches!(
        c,
        ')' | ']'
            | '}'
            | ','
            | '.'
            | ':'
            | ';'
            | '!'
            | '?'
            | '%'
            | '，'
            | '。'
            | '、'
            | '；'
            | '：'
            | '？'
            | '！'
            | '）'
            | '］'
            | '｝'
            | '」'
            | '』'
            | '】'
            | '》'
            | '〉'
            | '〕'
            | '〗'
            | '〙'
            | '〛'
            | '’'
            | '”'
            | '…'
            | '‥'
            | '·'
            | '・'
            | '〃'
            | '々'
            | '〆'
            | 'ー'
            | 'ゝ'
            | 'ゞ'
            | 'ヽ'
            | 'ヾ'
            | '゛'
            | '゜'
            | '％'
            | '．'
            | '｡'
            | '､'
            | 'ぁ'
            | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'っ'
            | 'ゃ'
            | 'ゅ'
            | 'ょ'
            | 'ゎ'
            | 'ァ'
            | 'ィ'
            | 'ゥ'
            | 'ェ'
            | 'ォ'
            | 'ッ'
            | 'ャ'
            | 'ュ'
            | 'ョ'
            | 'ヮ'
            | 'ヵ'
            | 'ヶ'
    )
}

fn is_opening(c: char) -> bool {
    matches!(
        c,
        '(' | '['
            | '{'
            | '（'
            | '［'
            | '｛'
            | '「'
            | '『'
            | '【'
            | '《'
            | '〈'
            | '〔'
            | '〖'
            | '〘'
            | '〚'
            | '‘'
            | '“'
            | '＄'
            | '￥'
            | '＃'
    )
}

/// Whether `c` is Chinese, Japanese or Korean, including full-width forms and
/// East Asian punctuation. Such text uses the East Asian font.
pub fn is_east_asian(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF      // Hangul Jamo
        | 0x2E80..=0x2FFF    // CJK radicals, Kangxi radicals, ideographic description
        | 0x3000..=0x303F    // CJK symbols and punctuation
        | 0x3040..=0x30FF    // Hiragana, Katakana
        | 0x3100..=0x31FF    // Bopomofo, Hangul compatibility Jamo, Kanbun, Katakana ext.
        | 0x3200..=0x33FF    // Enclosed CJK, CJK compatibility
        | 0x3400..=0x4DBF    // CJK extension A
        | 0x4E00..=0x9FFF    // CJK unified ideographs
        | 0xA960..=0xA97F    // Hangul Jamo extended A
        | 0xAC00..=0xD7FF    // Hangul syllables and Jamo extended B
        | 0xF900..=0xFAFF    // CJK compatibility ideographs
        | 0xFE30..=0xFE4F    // CJK compatibility forms
        | 0xFF00..=0xFFEF    // Half-width and full-width forms
        | 0x20000..=0x3FFFF  // CJK extensions B and later
    )
}

/// Whether a line may break between `before` and `after`.
pub fn can_break_between(before: char, after: char) -> bool {
    use CharClass::*;
    let (a, b) = (classify(before), classify(after));
    match (a, b) {
        (_, Space) => false,
        (Space, _) => true,
        (_, Close) => false,
        (Open, _) => false,
        (Ideographic, _) | (_, Ideographic) => true,
        // Full-width closing punctuation ends an East Asian phrase; ASCII
        // punctuation such as the comma in "1,000" does not.
        (Close, _) => is_east_asian(before),
        (_, Open) => is_east_asian(after),
        (Hyphen, Other) => true,
        _ => false,
    }
}

/// One character to place, with its advance width. Tabs get their width
/// from the tab stops instead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub ch: char,
    pub advance: f32,
}

/// Why a line ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnd {
    /// The line wrapped, or the paragraph ended.
    Wrap,
    /// A line break character ended it; the character is the line's last
    /// item.
    LineBreak,
    /// A page break character ended it; the next line starts a new page.
    PageBreak,
    /// The next line starts the next column (or page if this is the last).
    ColumnBreak,
}

/// A line found by [`break_lines`].
#[derive(Clone, Debug, PartialEq)]
pub struct BrokenLine {
    /// Index of the first item.
    pub start: usize,
    /// Index after the last item.
    pub end: usize,
    /// The x position of each item from the line's start, followed by the
    /// position after the last item.
    pub xs: Vec<f32>,
    /// Width of the content without trailing spaces and the break character.
    pub width: f32,
    pub ends_with: LineEnd,
}

/// Widths a paragraph's lines are fitted into.
#[derive(Clone, Copy, Debug)]
pub struct BreakWidths {
    /// Width available to the first line.
    pub first: f32,
    /// Width available to the other lines.
    pub rest: f32,
    /// Where the first line starts relative to the others; tab stops are
    /// measured from the other lines' start.
    pub first_offset: f32,
    /// Distance between default tab stops.
    pub tab_interval: f32,
}

use kernova_document::{COLUMN_BREAK, LINE_BREAK, PAGE_BREAK, TAB};

/// Breaks a paragraph's items into lines. Every paragraph has at least one
/// line, and a paragraph that ends with a line or page break gets an empty
/// last line for the cursor.
pub fn break_lines(items: &[Item], widths: BreakWidths) -> Vec<BrokenLine> {
    let mut lines = Vec::new();
    let mut start = 0;
    while start < items.len() {
        let first = lines.is_empty();
        let line = break_line(items, start, widths, first);
        start = line.end;
        lines.push(line);
    }
    let ends_open = lines
        .last()
        .is_none_or(|line: &BrokenLine| line.ends_with != LineEnd::Wrap);
    if ends_open {
        lines.push(BrokenLine {
            start: items.len(),
            end: items.len(),
            xs: vec![0.0],
            width: 0.0,
            ends_with: LineEnd::Wrap,
        });
    }
    lines
}

pub(crate) fn break_line(
    items: &[Item],
    start: usize,
    widths: BreakWidths,
    first: bool,
) -> BrokenLine {
    let (available, offset) = if first {
        (widths.first, widths.first_offset)
    } else {
        (widths.rest, 0.0)
    };
    let mut xs = Vec::new();
    let mut x = 0.0f32;
    // Width up to the end of the last non-space item.
    let mut content_width = 0.0f32;
    // The latest place the line could end: the item index it would end
    // before, and the content width up to there.
    let mut last_break: Option<(usize, f32)> = None;
    let mut index = start;
    let mut ends_with = LineEnd::Wrap;

    while let Some(item) = items.get(index) {
        if matches!(item.ch, LINE_BREAK | PAGE_BREAK | COLUMN_BREAK) {
            xs.push(x);
            index += 1;
            ends_with = match item.ch {
                PAGE_BREAK => LineEnd::PageBreak,
                COLUMN_BREAK => LineEnd::ColumnBreak,
                _ => LineEnd::LineBreak,
            };
            break;
        }
        let advance = if item.ch == TAB {
            tab_advance(offset + x, widths.tab_interval)
        } else {
            item.advance
        };
        if index > start && can_break_between(items[index - 1].ch, item.ch) {
            last_break = Some((index, content_width));
        }
        let class = classify(item.ch);
        let is_space = class == CharClass::Space;
        let overflows = !is_space && index > start && x + advance > available + 0.01;
        let can_wrap = last_break.is_some_and(|(end, _)| end > start);
        // Closing punctuation that cannot move to the next line hangs past
        // the margin rather than starting a line on its own.
        if overflows && (can_wrap || class != CharClass::Close) {
            let (end, width) = match last_break {
                Some((end, width)) if end > start => (end, width),
                _ => (index, content_width),
            };
            let end_x = if end < index { xs[end - start] } else { x };
            xs.truncate(end - start);
            xs.push(end_x);
            return BrokenLine {
                start,
                end,
                xs,
                width,
                ends_with: LineEnd::Wrap,
            };
        }
        xs.push(x);
        x += advance;
        if !is_space {
            content_width = x;
        }
        index += 1;
    }
    xs.push(x);
    let width = if ends_with == LineEnd::Wrap {
        content_width
    } else {
        // The break character itself has no width.
        content_width.min(x)
    };
    BrokenLine {
        start,
        end: index,
        xs,
        width,
        ends_with,
    }
}

fn tab_advance(x: f32, interval: f32) -> f32 {
    if interval <= 0.0 {
        return 0.0;
    }
    let next = ((x / interval).floor() + 1.0) * interval;
    next - x
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(text: &str) -> Vec<Item> {
        text.chars()
            .map(|ch| Item {
                ch,
                advance: if is_east_asian(ch) { 2.0 } else { 1.0 },
            })
            .collect()
    }

    fn widths(width: f32) -> BreakWidths {
        BreakWidths {
            first: width,
            rest: width,
            first_offset: 0.0,
            tab_interval: 4.0,
        }
    }

    fn lines(text: &str, width: u16) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        break_lines(&items(text), widths(f32::from(width)))
            .iter()
            .map(|line| chars[line.start..line.end].iter().collect())
            .collect()
    }

    #[test]
    fn latin_wraps_at_spaces_and_spaces_hang() {
        assert_eq!(lines("hello world again", 11), ["hello world ", "again"]);
        assert_eq!(lines("hello world", 5), ["hello ", "world"]);
        // Trailing spaces never cause a wrap.
        assert_eq!(lines("hello     ", 5), ["hello     "]);
    }

    #[test]
    fn long_words_break_anywhere() {
        assert_eq!(lines("abcdefgh", 3), ["abc", "def", "gh"]);
    }

    #[test]
    fn chinese_breaks_between_characters() {
        assert_eq!(lines("中文排版测试", 6), ["中文排", "版测试"]);
    }

    #[test]
    fn closing_punctuation_never_starts_a_line() {
        // "中文排，" does not fit in 6; the comma pulls 排 down with it.
        assert_eq!(lines("中文排，版式", 6), ["中文", "排，版", "式"]);
        assert_eq!(lines("好。", 2), ["好。"]);
    }

    #[test]
    fn opening_punctuation_never_ends_a_line() {
        assert_eq!(lines("中文中《书", 8), ["中文中", "《书"]);
    }

    #[test]
    fn mixed_scripts() {
        assert_eq!(lines("用Rust写", 6), ["用Rust", "写"]);
        assert!(can_break_between('，', 'a'));
        assert!(!can_break_between(',', 'a'));
        assert!(!can_break_between('1', ','));
        assert!(can_break_between('-', 'b'));
    }

    #[test]
    fn forced_breaks_end_lines() {
        let result = break_lines(&items("ab\ncd\u{c}"), widths(10.0));
        let ends: Vec<LineEnd> = result.iter().map(|line| line.ends_with).collect();
        assert_eq!(
            ends,
            [LineEnd::LineBreak, LineEnd::PageBreak, LineEnd::Wrap]
        );
        assert_eq!(result[0].width, 2.0);
        assert_eq!((result[2].start, result[2].end), (6, 6));
    }

    #[test]
    fn empty_paragraph_has_one_line() {
        let result = break_lines(&[], widths(10.0));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].xs, vec![0.0]);
    }

    #[test]
    fn tabs_advance_to_stops() {
        let result = break_lines(&items("a\tb"), widths(20.0));
        assert_eq!(result[0].xs, vec![0.0, 1.0, 4.0, 5.0]);
        let indented = BreakWidths {
            first_offset: 3.0,
            ..widths(20.0)
        };
        let result = break_lines(&items("\tb"), indented);
        assert_eq!(result[0].xs, vec![0.0, 1.0, 2.0]);
    }

    #[test]
    fn positions_cover_each_item_and_the_end() {
        for text in ["hello world again", "中文排，版式", "a\tb\nc"] {
            let all = items(text);
            for line in break_lines(&all, widths(5.0)) {
                assert_eq!(line.xs.len(), line.end - line.start + 1, "{text}");
                assert!(line.xs.windows(2).all(|pair| pair[0] <= pair[1]), "{text}");
            }
        }
    }

    #[test]
    fn first_line_width_differs() {
        let custom = BreakWidths {
            first: 4.0,
            rest: 8.0,
            first_offset: 4.0,
            tab_interval: 4.0,
        };
        let chars: Vec<char> = "中文排版测试看看".chars().collect();
        let result: Vec<String> = break_lines(&items("中文排版测试看看"), custom)
            .iter()
            .map(|line| chars[line.start..line.end].iter().collect())
            .collect();
        assert_eq!(result, ["中文", "排版测试", "看看"]);
    }
}
