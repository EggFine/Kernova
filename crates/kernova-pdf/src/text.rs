//! Characters: PDF text strings, and the scripts lines are joined by.

/// Decodes a PDF text string, as the Info dictionary holds: UTF-16 after a
/// byte order mark, UTF-8 after its mark (PDF 2.0), and PDFDocEncoding
/// otherwise.
pub(crate) fn decode_text_string(bytes: &[u8]) -> String {
    let utf16 = |big_endian: bool, data: &[u8]| {
        let units: Vec<u16> = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| {
                if big_endian {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    let text = match bytes {
        [0xFE, 0xFF, rest @ ..] => utf16(true, rest),
        [0xFF, 0xFE, rest @ ..] => utf16(false, rest),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => bytes.iter().map(|&byte| pdf_doc_char(byte)).collect(),
    };
    // A language tag in UTF-16 text is wrapped in ESC (U+001B) codes.
    let mut clean = String::with_capacity(text.len());
    let mut in_escape = false;
    for ch in text.chars() {
        match ch {
            '\u{1b}' => in_escape = !in_escape,
            _ if in_escape => {}
            '\r' | '\n' | '\t' => clean.push(' '),
            ch if ch.is_control() => {}
            ch => clean.push(ch),
        }
    }
    clean
}

/// A byte of PDFDocEncoding: Latin-1, but for the bytes that hold
/// typographic characters.
fn pdf_doc_char(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚',
        '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', '\u{fffd}',
    ];
    const LOW: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    match byte {
        0x18..=0x1F => LOW[usize::from(byte - 0x18)],
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        0xA0 => '€',
        _ => char::from(byte),
    }
}

/// Whether `c` is Chinese, Japanese or Korean, with East Asian punctuation
/// and full-width forms: text whose lines join without a space. The ranges
/// are those of Kernova's line breaking.
pub(crate) fn is_east_asian(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF
        | 0x2E80..=0x2FFF
        | 0x3000..=0x303F
        | 0x3040..=0x30FF
        | 0x3100..=0x31FF
        | 0x3200..=0x33FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7FF
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFFEF
        | 0x20000..=0x3FFFF
    )
}

/// East Asian punctuation that never starts a line, and so belongs to the
/// word before it.
pub(crate) fn is_closing_punctuation(c: char) -> bool {
    matches!(
        c,
        '，' | '。'
            | '、'
            | '；'
            | '：'
            | '？'
            | '！'
            | '）'
            | '】'
            | '》'
            | '」'
            | '』'
            | '”'
            | '’'
            | '…'
            | '·'
            | '％'
    )
}

/// Characters that start a list item.
pub(crate) fn is_bullet(c: char) -> bool {
    matches!(
        c,
        '•' | '●'
            | '○'
            | '■'
            | '□'
            | '▪'
            | '▫'
            | '◆'
            | '◇'
            | '►'
            | '▶'
            | '➢'
            | '✓'
            | '✔'
            | '❖'
            | '◦'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_strings_in_each_encoding() {
        assert_eq!(decode_text_string(b"Plain title"), "Plain title");
        // "张三" in UTF-16BE with its byte order mark.
        assert_eq!(
            decode_text_string(&[0xFE, 0xFF, 0x5F, 0x20, 0x4E, 0x09]),
            "张三"
        );
        assert_eq!(decode_text_string("\u{feff}中文".as_bytes()), "中文");
        // PDFDocEncoding's quotes and the euro sign.
        assert_eq!(decode_text_string(&[0x8D, b'a', 0x8E, 0xA0]), "“a”€");
        // A language tag is dropped, and line breaks become spaces.
        assert_eq!(
            decode_text_string(&[
                0xFE, 0xFF, 0, 0x1B, 0, b'e', 0, b'n', 0, 0x1B, 0, b'A', 0, b'\n', 0, b'B'
            ]),
            "A B"
        );
    }
}
