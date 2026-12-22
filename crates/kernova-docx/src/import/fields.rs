//! Fields: what their instructions say.

use crate::vocab::{field_format, field_kind};
use kernova_document::{Field, NumberFormat};

/// The field of the document an instruction such as `PAGE \* roman` is, if
/// Kernova works it out itself.
pub(crate) fn page_field(instruction: &str) -> Option<Field> {
    let tokens = field_tokens(instruction);
    let (keyword, args) = tokens.split_first()?;
    let kind = field_kind(keyword)?;
    let mut format = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        // The switch and its value may stand together.
        let mut value = |switch: &str| match arg.strip_prefix(switch) {
            Some("") => args.next().map(String::as_str),
            value => value,
        };
        if let Some(name) = value("\\*") {
            format = field_format(name).or(format);
        } else if let Some("00") = value("\\#") {
            format = Some(NumberFormat::DecimalZero);
        }
    }
    Some(Field { kind, format })
}

/// The target of a `HYPERLINK` field instruction such as
/// `HYPERLINK "https://example.com" \o "tip"` or `HYPERLINK \l "_Toc1"`.
pub(crate) fn hyperlink_instruction(instruction: &str) -> Option<String> {
    let tokens = field_tokens(instruction);
    let (keyword, args) = tokens.split_first()?;
    if !keyword.eq_ignore_ascii_case("HYPERLINK") {
        return None;
    }
    let mut url = None;
    let mut anchor = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "\\l" => anchor = args.next().cloned(),
            "\\o" | "\\t" => {
                args.next();
            }
            switch if switch.starts_with('\\') => {}
            value if url.is_none() => url = Some(value.to_owned()),
            _ => {}
        }
    }
    match (
        url.filter(|u| !u.is_empty()),
        anchor.filter(|a| !a.is_empty()),
    ) {
        (Some(url), Some(anchor)) => Some(format!("{url}#{anchor}")),
        (Some(url), None) => Some(url),
        (None, Some(anchor)) => Some(format!("#{anchor}")),
        (None, None) => None,
    }
}

/// Splits a field instruction into words, keeping quoted text together.
fn field_tokens(instruction: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut had_quotes = false;
    for ch in instruction.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                had_quotes = true;
            }
            ch if ch.is_whitespace() && !quoted => {
                if !current.is_empty() || had_quotes {
                    tokens.push(std::mem::take(&mut current));
                }
                had_quotes = false;
            }
            ch => current.push(ch),
        }
    }
    if !current.is_empty() || had_quotes {
        tokens.push(current);
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::FieldKind;

    #[test]
    fn parses_hyperlink_fields() {
        assert_eq!(
            hyperlink_instruction(" HYPERLINK \"https://example.com/a b\" \\o \"tip\" "),
            Some("https://example.com/a b".into())
        );
        assert_eq!(
            hyperlink_instruction("HYPERLINK \\l \"_Toc123\" \\h"),
            Some("#_Toc123".into())
        );
        assert_eq!(
            hyperlink_instruction("hyperlink https://x.org \\l top"),
            Some("https://x.org#top".into())
        );
        assert_eq!(hyperlink_instruction("PAGE \\* MERGEFORMAT"), None);
        assert_eq!(hyperlink_instruction(""), None);
    }

    #[test]
    fn parses_page_fields() {
        let field = |kind, format| Some(Field { kind, format });
        let number = |format| field(FieldKind::PageNumber, format);
        assert_eq!(page_field(" PAGE "), number(None));
        assert_eq!(page_field("page \\* MERGEFORMAT"), number(None));
        assert_eq!(
            page_field("PAGE \\* roman \\* MERGEFORMAT"),
            number(Some(NumberFormat::LowerRoman))
        );
        assert_eq!(
            page_field("PAGE \\*ROMAN"),
            number(Some(NumberFormat::UpperRoman))
        );
        assert_eq!(
            page_field("NUMPAGES \\* Arabic"),
            field(FieldKind::PageCount, Some(NumberFormat::Decimal))
        );
        assert_eq!(
            page_field("SECTIONPAGES \\# \"00\""),
            field(FieldKind::SectionPageCount, Some(NumberFormat::DecimalZero))
        );
        assert_eq!(page_field("PAGEREF _Toc1 \\h"), None);
        assert_eq!(page_field(""), None);
    }
}
