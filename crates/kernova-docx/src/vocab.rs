//! Names and values shared by import and export.

use kernova_document::{Color, StyleId, StyleKind};

pub(crate) const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub(crate) const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const NS_WP: &str =
    "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
pub(crate) const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub(crate) const NS_PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
pub(crate) const REL_IMAGE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
pub(crate) const NS_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
pub(crate) const NS_CONTENT_TYPES: &str =
    "http://schemas.openxmlformats.org/package/2006/content-types";
pub(crate) const NS_CORE: &str =
    "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
pub(crate) const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
pub(crate) const NS_DCTERMS: &str = "http://purl.org/dc/terms/";
pub(crate) const NS_XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
pub(crate) const NS_EXTENDED: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";

pub(crate) const REL_OFFICE_DOCUMENT: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
pub(crate) const REL_CORE: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
pub(crate) const REL_EXTENDED: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";
pub(crate) const REL_STYLES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
pub(crate) const REL_SETTINGS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings";
pub(crate) const REL_NUMBERING: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
pub(crate) const REL_HEADER: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header";
pub(crate) const REL_FOOTER: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer";
pub(crate) const REL_HYPERLINK: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

/// The colors `w:highlight` can name.
pub(crate) const HIGHLIGHT_COLORS: [(&str, Color); 16] = [
    ("black", Color::rgb(0x00, 0x00, 0x00)),
    ("blue", Color::rgb(0x00, 0x00, 0xFF)),
    ("cyan", Color::rgb(0x00, 0xFF, 0xFF)),
    ("green", Color::rgb(0x00, 0xFF, 0x00)),
    ("magenta", Color::rgb(0xFF, 0x00, 0xFF)),
    ("red", Color::rgb(0xFF, 0x00, 0x00)),
    ("yellow", Color::rgb(0xFF, 0xFF, 0x00)),
    ("white", Color::rgb(0xFF, 0xFF, 0xFF)),
    ("darkBlue", Color::rgb(0x00, 0x00, 0x80)),
    ("darkCyan", Color::rgb(0x00, 0x80, 0x80)),
    ("darkGreen", Color::rgb(0x00, 0x80, 0x00)),
    ("darkMagenta", Color::rgb(0x80, 0x00, 0x80)),
    ("darkRed", Color::rgb(0x80, 0x00, 0x00)),
    ("darkYellow", Color::rgb(0x80, 0x80, 0x00)),
    ("darkGray", Color::rgb(0x80, 0x80, 0x80)),
    ("lightGray", Color::rgb(0xC0, 0xC0, 0xC0)),
];

/// The name Word knows a built-in style by. Word recognizes built-in styles
/// (for the navigation pane, outline view and tables of contents) by these
/// names, some of which are lower case, rather than by their ids.
pub(crate) fn word_builtin_name(id: &StyleId) -> Option<String> {
    let name = match id.as_str() {
        "Normal" => "Normal",
        "Title" => "Title",
        "Quote" => "Quote",
        "Hyperlink" => "Hyperlink",
        other => {
            let level = other.strip_prefix("Heading")?;
            let level: u8 = level.parse().ok()?;
            if !(1..=6).contains(&level) {
                return None;
            }
            return Some(format!("heading {level}"));
        }
    };
    Some(name.to_owned())
}

/// The built-in style a DOCX style name stands for, in English as Word
/// writes it or in Chinese as WPS and some Word versions do.
pub(crate) fn builtin_for_name(name: &str, kind: StyleKind) -> Option<StyleId> {
    let key: String = name
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let paragraph = match key.as_str() {
        "normal" | "正文" => Some(StyleId::NORMAL),
        "title" | "标题" => Some(StyleId::TITLE),
        "quote" | "引用" => Some(StyleId::QUOTE),
        _ => ["heading", "标题"].iter().find_map(|prefix| {
            let level: u8 = key.strip_prefix(prefix)?.parse().ok()?;
            (1..=6).contains(&level).then(|| StyleId::heading(level))
        }),
    };
    match kind {
        StyleKind::Paragraph => paragraph,
        StyleKind::Character => {
            matches!(key.as_str(), "hyperlink" | "超链接").then_some(StyleId::HYPERLINK)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_names_both_ways() {
        assert_eq!(
            word_builtin_name(&StyleId::heading(3)).as_deref(),
            Some("heading 3")
        );
        assert_eq!(word_builtin_name(&StyleId::CODE_BLOCK), None);
        assert_eq!(word_builtin_name(&StyleId::new("Heading7")), None);
        let p = StyleKind::Paragraph;
        assert_eq!(builtin_for_name("heading 2", p), Some(StyleId::heading(2)));
        assert_eq!(builtin_for_name("Heading 2", p), Some(StyleId::heading(2)));
        assert_eq!(builtin_for_name("标题 3", p), Some(StyleId::heading(3)));
        assert_eq!(builtin_for_name("标题", p), Some(StyleId::TITLE));
        assert_eq!(builtin_for_name("正文", p), Some(StyleId::NORMAL));
        assert_eq!(builtin_for_name("heading 1 Char", p), None);
        assert_eq!(builtin_for_name("heading 7", p), None);
        assert_eq!(builtin_for_name("Hyperlink", p), None);
        assert_eq!(
            builtin_for_name("超链接", StyleKind::Character),
            Some(StyleId::HYPERLINK)
        );
    }
}
