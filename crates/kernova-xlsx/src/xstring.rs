//! How SpreadsheetML writes characters that XML cannot hold, or would
//! change: `_x000D_` for a carriage return. Text that only looks like that
//! has its first line escaped, as `_x005F_x000D_`.

use std::borrow::Cow;

/// The character a text starts with if it is written as `_xHHHH_`.
fn escaped(text: &str) -> Option<char> {
    let code = text.strip_prefix("_x")?.get(..4)?;
    let is_code = code.bytes().all(|b| b.is_ascii_hexdigit());
    if !is_code || text.as_bytes().get(6) != Some(&b'_') {
        return None;
    }
    char::from_u32(u32::from_str_radix(code, 16).ok()?)
}

/// The text that a file writes as `text`.
pub(crate) fn decode(text: &str) -> Cow<'_, str> {
    if !text.contains("_x") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("_x") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match escaped(rest) {
            Some(ch) => {
                out.push(ch);
                rest = &rest[7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[2..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// `text` as a file writes it. Line ends are written as they are.
pub(crate) fn encode(text: &str) -> Cow<'_, str> {
    encode_with(text, |ch| matches!(ch, '\t' | '\n'))
}

/// The name of a table's column as a file writes it, in an attribute, where
/// a line end would become a space.
pub(crate) fn encode_name(text: &str) -> Cow<'_, str> {
    encode_with(text, |_| false)
}

fn encode_with(text: &str, plain: impl Fn(char) -> bool) -> Cow<'_, str> {
    let is_special =
        |ch: char| (ch.is_ascii_control() || matches!(ch, '\u{fffe}' | '\u{ffff}')) && !plain(ch);
    if !text.contains(is_special) && !text.contains("_x") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for (at, ch) in text.char_indices() {
        if is_special(ch) {
            out.push_str(&format!("_x{:04X}_", ch as u32));
        } else if ch == '_' && escaped(&text[at..]).is_some() {
            out.push_str("_x005F_");
        } else {
            out.push(ch);
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::{decode, encode, encode_name};

    #[test]
    fn characters_xml_cannot_hold() {
        for (text, file) in [
            ("a\r\nb", "a_x000D_\nb"),
            ("_x0041_", "_x005F_x0041_"),
            ("__x0041_", "__x005F_x0041_"),
            ("\u{1}", "_x0001_"),
            ("a_xyz_b_x12", "a_xyz_b_x12"),
            ("名称", "名称"),
        ] {
            assert_eq!(encode(text), file);
            assert_eq!(decode(file), text);
        }
        assert_eq!(encode_name("单价\n元"), "单价_x000A_元");
        assert_eq!(decode("单价_x000a_元"), "单价\n元");
        // Not whole characters.
        assert_eq!(decode("_xD83D__x单价_"), "_xD83D__x单价_");
    }
}
