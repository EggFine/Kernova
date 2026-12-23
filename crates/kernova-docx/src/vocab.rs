//! Names and values shared by import and export.

use kernova_document::{
    Color, FieldKind, NumberFormat, Style, StyleId, StyleKind, StyleListing, Styles,
};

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
pub(crate) const REL_THEME: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
pub(crate) const REL_HEADER: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header";
pub(crate) const REL_FOOTER: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer";
pub(crate) const REL_HYPERLINK: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

pub(crate) const NS_MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
pub(crate) const NS_W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
pub(crate) const NS_W15: &str = "http://schemas.microsoft.com/office/word/2012/wordml";
pub(crate) const NS_W16CID: &str = "http://schemas.microsoft.com/office/word/2016/wordml/cid";
pub(crate) const NS_W16CEX: &str = "http://schemas.microsoft.com/office/word/2018/wordml/cex";
/// What newer versions of Word add to dates.
pub(crate) const NS_W16DU: &str = "http://schemas.microsoft.com/office/word/2023/wordml/word16du";

pub(crate) const REL_COMMENTS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";
pub(crate) const REL_COMMENTS_EXTENDED: &str =
    "http://schemas.microsoft.com/office/2011/relationships/commentsExtended";
pub(crate) const REL_COMMENTS_IDS: &str =
    "http://schemas.microsoft.com/office/2016/09/relationships/commentsIds";
pub(crate) const REL_COMMENTS_EXTENSIBLE: &str =
    "http://schemas.microsoft.com/office/2018/08/relationships/commentsExtensible";
pub(crate) const REL_PEOPLE: &str = "http://schemas.microsoft.com/office/2011/relationships/people";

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

/// The style Word gives the marks of comments in the text. Kernova draws
/// them its own way, so only the file has it.
pub(crate) const COMMENT_REFERENCE: StyleId = StyleId::from_static("CommentReference");

/// The name Word knows a built-in style by. Word recognizes built-in styles
/// (for the navigation pane, outline view and tables of contents) by these
/// names, some of which are lower case, rather than by their ids.
pub(crate) fn word_builtin_name(id: &StyleId) -> Option<String> {
    let name = match id.as_str() {
        "Normal" => "Normal",
        "Title" => "Title",
        "Quote" => "Quote",
        "Hyperlink" => "Hyperlink",
        "Header" => "header",
        "Footer" => "footer",
        "CommentText" => "annotation text",
        "CommentReference" => "annotation reference",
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
        "header" | "页眉" => Some(StyleId::HEADER),
        "footer" | "页脚" => Some(StyleId::FOOTER),
        "annotationtext" | "批注文字" => Some(StyleId::COMMENT_TEXT),
        _ => ["heading", "标题"].iter().find_map(|prefix| {
            let level: u8 = key.strip_prefix(prefix)?.parse().ok()?;
            (1..=6).contains(&level).then(|| StyleId::heading(level))
        }),
    };
    match kind {
        StyleKind::Paragraph => paragraph,
        StyleKind::Character => match key.as_str() {
            "hyperlink" | "超链接" => Some(StyleId::HYPERLINK),
            "annotationreference" | "批注引用" => Some(COMMENT_REFERENCE),
            _ => None,
        },
    }
}

/// Where Word's lists of styles show a built-in style, by its name in
/// English, if the file does not say.
pub(crate) fn usual_listing(name: &str) -> Option<StyleListing> {
    let listing = |priority, quick, hidden| StyleListing {
        quick,
        priority,
        hidden,
        until_used: hidden,
    };
    let name = name.trim().to_lowercase();
    let stem = name
        .trim_end_matches(|ch: char| ch.is_ascii_digit())
        .trim_end();
    Some(match name.as_str() {
        "no spacing" => listing(1, true, false),
        "subtitle" => listing(11, true, false),
        "subtle emphasis" => listing(19, true, false),
        "emphasis" => listing(20, true, false),
        "intense emphasis" => listing(21, true, false),
        "strong" => listing(22, true, false),
        "intense quote" => listing(30, true, false),
        "subtle reference" => listing(31, true, false),
        "intense reference" => listing(32, true, false),
        "book title" => listing(33, true, false),
        "list paragraph" => listing(34, true, false),
        "caption" => listing(35, true, true),
        "bibliography" => listing(37, false, true),
        "toc heading" => listing(39, true, true),
        _ => match stem {
            "heading" => listing(9, true, true),
            "toc" => listing(39, false, true),
            _ if LATE_STYLES.contains(&stem) => listing(99, false, true),
            _ => return None,
        },
    })
}

/// Where a style is taken to be listed in a file that says so of none.
pub(crate) fn unsaid_listing(style: &Style) -> StyleListing {
    let is_known = Styles::builtin().contains(&style.id)
        && builtin_for_name(&style.name, style.kind).as_ref() == Some(&style.id);
    let known = usual_listing(&style.name).filter(|_| !is_known);
    known.unwrap_or_else(|| StyleListing::usual(&style.id))
}

/// The built-in styles that come last, without the numbers of those there
/// are several of.
const LATE_STYLES: &[&str] = &[
    "index",
    "index heading",
    "normal indent",
    "footnote text",
    "footnote reference",
    "endnote text",
    "endnote reference",
    "annotation text",
    "annotation reference",
    "annotation subject",
    "balloon text",
    "header",
    "footer",
    "page number",
    "line number",
    "table of figures",
    "table of authorities",
    "toa heading",
    "envelope address",
    "envelope return",
    "macro",
    "list",
    "list bullet",
    "list number",
    "list continue",
    "closing",
    "signature",
    "body text",
    "body text indent",
    "body text first indent",
    "message header",
    "salutation",
    "date",
    "note heading",
    "block text",
    "hyperlink",
    "followedhyperlink",
    "document map",
    "plain text",
    "e-mail signature",
    "normal (web)",
    "html address",
    "html preformatted",
    "placeholder text",
];

/// How each number format is named in `w:fmt`, and by a field's `\*` switch,
/// if there is one for it.
const NUMBER_FORMATS: [(NumberFormat, &str, Option<&str>); 14] = [
    (NumberFormat::Decimal, "decimal", Some("Arabic")),
    (NumberFormat::DecimalZero, "decimalZero", None),
    (
        NumberFormat::DecimalFullWidth,
        "decimalFullWidth",
        Some("DBCHAR"),
    ),
    (
        NumberFormat::NumberInDash,
        "numberInDash",
        Some("ArabicDash"),
    ),
    (
        NumberFormat::DecimalEnclosedCircle,
        "decimalEnclosedCircle",
        Some("CIRCLENUM"),
    ),
    (NumberFormat::UpperRoman, "upperRoman", Some("ROMAN")),
    (NumberFormat::LowerRoman, "lowerRoman", Some("roman")),
    (NumberFormat::UpperLetter, "upperLetter", Some("ALPHABETIC")),
    (NumberFormat::LowerLetter, "lowerLetter", Some("alphabetic")),
    (
        NumberFormat::ChineseCountingThousand,
        "chineseCountingThousand",
        Some("CHINESENUM3"),
    ),
    (
        NumberFormat::ChineseCounting,
        "chineseCounting",
        Some("CHINESENUM1"),
    ),
    (
        NumberFormat::ChineseLegalSimplified,
        "chineseLegalSimplified",
        Some("CHINESENUM2"),
    ),
    (
        NumberFormat::IdeographTraditional,
        "ideographTraditional",
        Some("ZODIAC1"),
    ),
    (
        NumberFormat::IdeographZodiac,
        "ideographZodiac",
        Some("ZODIAC2"),
    ),
];

/// The number format `w:fmt` names. Those Kernova lacks become the nearest it
/// has.
pub(crate) fn number_format(name: &str) -> NumberFormat {
    let named = NUMBER_FORMATS.iter().find(|(_, known, _)| *known == name);
    match (named, name) {
        (Some((format, ..)), _) => *format,
        (_, "decimalFullWidth2") => NumberFormat::DecimalFullWidth,
        (_, "decimalEnclosedCircleChinese") => NumberFormat::DecimalEnclosedCircle,
        (_, "japaneseCounting" | "taiwaneseCountingThousand") => {
            NumberFormat::ChineseCountingThousand
        }
        (_, "japaneseDigitalTenThousand" | "taiwaneseCounting" | "ideographDigital") => {
            NumberFormat::ChineseCounting
        }
        _ => NumberFormat::Decimal,
    }
}

pub(crate) fn number_format_name(format: NumberFormat) -> &'static str {
    let (_, name, _) = NUMBER_FORMATS
        .iter()
        .find(|(known, ..)| *known == format)
        .expect("every format has a name");
    name
}

/// The number format a field's `\*` switch names. The case of its first
/// letter says whether `roman` and `alphabetic` are written in capitals.
pub(crate) fn field_format(name: &str) -> Option<NumberFormat> {
    let capital = name.starts_with(char::is_uppercase);
    if name.eq_ignore_ascii_case("roman") {
        return Some(match capital {
            true => NumberFormat::UpperRoman,
            false => NumberFormat::LowerRoman,
        });
    }
    if name.eq_ignore_ascii_case("alphabetic") {
        return Some(match capital {
            true => NumberFormat::UpperLetter,
            false => NumberFormat::LowerLetter,
        });
    }
    let named = |switch: &Option<&str>| switch.is_some_and(|s| s.eq_ignore_ascii_case(name));
    let (format, ..) = (NUMBER_FORMATS.iter()).find(|(_, _, switch)| named(switch))?;
    Some(*format)
}

/// What a field's instruction says of how its number is written.
pub(crate) fn field_switch(format: NumberFormat) -> String {
    let switch = (NUMBER_FORMATS.iter()).find(|(known, ..)| *known == format);
    match switch.and_then(|(_, _, switch)| *switch) {
        Some(switch) => format!(" \\* {switch}"),
        None => " \\# \"00\"".into(),
    }
}

const FIELDS: [(FieldKind, &str); 4] = [
    (FieldKind::PageNumber, "PAGE"),
    (FieldKind::PageCount, "NUMPAGES"),
    (FieldKind::SectionPageCount, "SECTIONPAGES"),
    (FieldKind::SectionNumber, "SECTION"),
];

/// The field that a keyword of field instructions names.
pub(crate) fn field_kind(keyword: &str) -> Option<FieldKind> {
    let named = FIELDS
        .iter()
        .find(|(_, name)| name.eq_ignore_ascii_case(keyword));
    named.map(|(kind, _)| *kind)
}

pub(crate) fn field_keyword(kind: FieldKind) -> &'static str {
    let (_, name) = (FIELDS.iter().find(|(known, _)| *known == kind)).expect("every field has one");
    name
}

/// The marks of a tracked change, each of which has a number of its own.
pub(crate) fn is_change(name: &str) -> bool {
    matches!(
        name,
        "w:ins"
            | "w:del"
            | "w:moveFrom"
            | "w:moveTo"
            | "w:rPrChange"
            | "w:pPrChange"
            | "w:sectPrChange"
            | "w:tblPrChange"
            | "w:tblPrExChange"
            | "w:trPrChange"
            | "w:tcPrChange"
            | "w:cellIns"
            | "w:cellDel"
            | "w:cellMerge"
            | "w:numberingChange"
    )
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
