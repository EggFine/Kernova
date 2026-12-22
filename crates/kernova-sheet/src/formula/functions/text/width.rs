//! Characters by their codes on a Chinese system, and wide and narrow
//! forms of them.

use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};
use encoding_rs::{GBK, WINDOWS_1252};

/// A character's code in code page 936: one byte, or two put together.
fn code_of(c: char) -> Option<u32> {
    if c.is_ascii() {
        return Some(u32::from(c));
    }
    let mut buffer = [0; 4];
    let (bytes, _, missing) = GBK.encode(c.encode_utf8(&mut buffer));
    match (&*bytes, missing) {
        ([one], false) => Some(u32::from(*one)),
        ([lead, trail], false) => Some(u32::from(*lead) << 8 | u32::from(*trail)),
        _ => None,
    }
}

/// How many bytes a character takes. What the code page lacks is a `?`
/// for each half of a UTF-16 pair.
pub(super) fn byte_width(c: char) -> usize {
    match c {
        '\0'..='\x7f' => return 1,
        // The code page has all of these.
        '一'..='龥' => return 2,
        _ => {}
    }
    match code_of(c) {
        Some(256..) => 2,
        Some(_) => 1,
        None => c.len_utf16(),
    }
}

pub(super) fn char_of(a: &Args) -> Res<Value> {
    let code = a.int(0)?;
    if !(1.0..65_536.0).contains(&code) {
        return Err(CellError::Value);
    }
    let code = code as u16;
    let [lead, trail] = code.to_be_bytes();
    let c = match code {
        ..128 => char::from(trail),
        // Half a character here. Files from elsewhere mean what their own
        // systems have: 176 is ° and 160 a space that does not break.
        128..256 => {
            let bytes = [trail];
            let (text, ..) = WINDOWS_1252.decode(&bytes);
            text.chars().next().ok_or(CellError::Value)?
        }
        _ => {
            let bytes = [lead, trail];
            let (text, _, bad) = GBK.decode(&bytes);
            let mut chars = text.chars();
            match (chars.next(), chars.next(), bad) {
                (Some(c), None, false) => c,
                _ => return Err(CellError::Value),
            }
        }
    };
    Ok(c.to_string().into())
}

pub(super) fn code(a: &Args) -> Res<Value> {
    let first = a.text(0)?.chars().next().ok_or(CellError::Value)?;
    Ok(f64::from(code_of(first).unwrap_or(u32::from('?'))).into())
}

pub(super) fn unichar(a: &Args) -> Res<Value> {
    let code = a.int(0)?;
    if !(1.0..=1_114_111.0).contains(&code) {
        return Err(CellError::Value);
    }
    let code = code as u32;
    // Half of a pair, or no character at all.
    if code & 0xfffe == 0xfffe {
        return Err(CellError::Na);
    }
    char::from_u32(code)
        .map(|c| c.to_string().into())
        .ok_or(CellError::Na)
}

/// The wide forms of the narrow characters from U+FF61 on.
const KANA: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソ\
                    タチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン゛゜";
const FIRST_KANA: u32 = 0xff61;
/// Those with a voicing mark, each the character before it with ﾞ, and
/// those two after it with ﾟ.
const VOICED: &str = "ガギグゲゴザジズゼゾダヂヅデドバビブベボ";
const HALF_VOICED: &str = "パピプペポ";

/// The signs whose wide forms begin at U+FFE0.
const SIGNS: [char; 7] = ['¢', '£', '¬', '¯', '¦', '¥', '₩'];
const FIRST_SIGN: u32 = 0xffe0;

fn step(c: char, by: i32) -> char {
    u32::from(c)
        .checked_add_signed(by)
        .and_then(char::from_u32)
        .unwrap_or(c)
}

/// Text with every character narrow that has a narrow form.
pub(super) fn narrow(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        // Most text is neither kana nor a wide sign.
        if !('\u{3000}'..'\u{3100}').contains(&c) && c < '\u{ff00}' {
            out.push(c);
            continue;
        }
        let (base, mark) = match c {
            _ if VOICED.contains(c) => (step(c, -1), Some('ﾞ')),
            _ if HALF_VOICED.contains(c) => (step(c, -2), Some('ﾟ')),
            'ヴ' => ('ウ', Some('ﾞ')),
            _ => (c, None),
        };
        out.push(match base {
            '\u{3000}' => ' ',
            '！'..='～' => step(base, -0xfee0),
            '\u{ffe0}'..='\u{ffe6}' => SIGNS[(u32::from(base) - FIRST_SIGN) as usize],
            _ => match KANA.chars().position(|kana| kana == base) {
                Some(at) => char::from_u32(FIRST_KANA + at as u32).unwrap_or(base),
                None => base,
            },
        });
        out.extend(mark);
    }
    out
}

/// Text with every character wide that has a wide form.
pub(super) fn wide(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let wide = match c {
            ' ' => '\u{3000}',
            '!'..='~' => step(c, 0xfee0),
            '\u{ff61}'..='\u{ff9f}' => KANA
                .chars()
                .nth((u32::from(c) - FIRST_KANA) as usize)
                .unwrap_or(c),
            _ => match SIGNS.iter().position(|sign| *sign == c) {
                Some(at) => char::from_u32(FIRST_SIGN + at as u32).unwrap_or(c),
                None => c,
            },
        };
        let is_narrow_kana = wide != c && c > '\u{ff00}';
        let voiced = match chars.peek() {
            Some('ﾞ') if is_narrow_kana && VOICED.contains(step(wide, 1)) => step(wide, 1),
            Some('ﾞ') if c == 'ｳ' => 'ヴ',
            Some('ﾟ') if is_narrow_kana && HALF_VOICED.contains(step(wide, 2)) => step(wide, 2),
            _ => {
                out.push(wide);
                continue;
            }
        };
        chars.next();
        out.push(voiced);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_and_narrow_go_both_ways() {
        assert_eq!(wide("Excel 2024!"), "Ｅｘｃｅｌ　２０２４！");
        assert_eq!(narrow("Ｅｘｃｅｌ　２０２４！"), "Excel 2024!");
        assert_eq!(wide("ｶﾞｷﾞﾊﾟｳﾞｱﾝ"), "ガギパヴアン");
        assert_eq!(narrow("ガギパヴアン"), "ｶﾞｷﾞﾊﾟｳﾞｱﾝ");
        assert_eq!(wide("中文abc"), "中文ａｂｃ");
        assert_eq!(KANA.chars().count(), 63);
    }

    #[test]
    fn codes_are_those_of_code_page_936() {
        assert_eq!(code_of('中'), Some(54992));
        assert_eq!(code_of('A'), Some(65));
        assert_eq!(code_of('€'), Some(128));
        assert_eq!(code_of('😀'), None);
        assert_eq!((byte_width('中'), byte_width('é')), (2, 2));
        assert_eq!((byte_width('a'), byte_width('😀')), (1, 2));
    }
}
