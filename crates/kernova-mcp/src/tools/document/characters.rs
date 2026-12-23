//! The look of text within a paragraph, and links.

use super::*;
use kernova_document::{Paragraph, StyleId, VerticalAlign};

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[Tool {
    name: "format_text",
    title: "Format text",
    description: "Changes character formatting in one paragraph: of `text` within it, which must occur once unless `all` is true, or of the whole paragraph when `text` is omitted. Set only the properties to change.",
    properties: || {
        json!({
            "id": id("Id of the paragraph."),
            "text": { "type": "string", "description": "The exact text to format. Omit to format the whole paragraph." },
            "all": every_occurrence(),
            "bold": { "type": "boolean" },
            "italic": { "type": "boolean" },
            "underline": { "type": "boolean" },
            "strikethrough": { "type": "boolean" },
            "vertical_align": {
                "type": "string",
                "enum": ["superscript", "subscript", "baseline"],
                "description": "Superscript or subscript, or \"baseline\" for neither.",
            },
            "color": {
                "type": "string",
                "description": "Text color as \"#RRGGBB\", or \"\" to use the style's color. A color of the document's theme, which changes with the theme, is written by name: background1, text1, background2, text2, or accent1 to accent6, alone or as \"accent1 lighter 40%\" or \"accent1 darker 25%\".",
            },
            "highlight": {
                "type": "string",
                "description": "Color behind the text as \"#RRGGBB\", such as \"#FFFF00\", or \"\" for none.",
            },
            "font_size": {
                "type": "number",
                "description": "Font size in points, or 0 to use the style's size.",
            },
            "link": {
                "type": "string",
                "description": "Make the text a hyperlink to this full address, such as \"https://example.com\" or \"mailto:ada@example.com\", or \"\" to make it plain text again.",
            },
        })
    },
    required: &["id"],
    hints: Hints::IDEMPOTENT,
    reach: Reach::OpenFile,
    run: Run::Edit(format_text),
}];

fn format_text(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let id = paragraph_id(doc, args.required_str("id")?)?;
    let ranges: Vec<Bytes<usize>> = match args.str("text")? {
        Some(text) => {
            let all = args.bool("all")?.unwrap_or(false);
            find_exact(doc, Some(id), text, all)?
                .into_iter()
                .flat_map(|(_, ranges)| ranges)
                .collect()
        }
        None => {
            let len = doc.paragraph(id).map_or(0, Paragraph::len);
            std::iter::once(0..len).collect()
        }
    };
    let bold = args.bool("bold")?;
    let italic = args.bool("italic")?;
    let underline = args.bool("underline")?;
    let strikethrough = args.bool("strikethrough")?;
    let vertical_align = match args.str("vertical_align")? {
        None => None,
        Some("superscript") => Some(Some(VerticalAlign::Superscript)),
        Some("subscript") => Some(Some(VerticalAlign::Subscript)),
        Some("baseline") => Some(None),
        Some(other) => {
            return Err(ToolError::new(format!(
                "`vertical_align` is \"superscript\", \"subscript\" or \"baseline\", not `{other}`."
            )));
        }
    };
    let color = args.theme_or_fixed_color("color")?;
    let highlight = args.color("highlight")?;
    let font_size = match args.number("font_size")? {
        None => None,
        Some(0.0) => Some(None),
        Some(size) if (1.0..=1638.0).contains(&size) => Some(Some(size as f32)),
        Some(_) => {
            return Err(ToolError::new(
                "`font_size` must be from 1 to 1638 points, or 0 to use the style's size.",
            ));
        }
    };
    let link = match args.str("link")?.map(str::trim) {
        None => None,
        Some("") => Some(None),
        Some(address) if has_scheme(address) => Some(Some(address.to_owned())),
        Some(address) => {
            return Err(ToolError::new(format!(
                "`{address}` is not a full address; write it with its scheme, such as \"https://{address}\" or \"mailto:{address}\"."
            )));
        }
    };
    if [bold, italic, underline, strikethrough]
        .iter()
        .all(Option::is_none)
        && vertical_align.is_none()
        && color.is_none()
        && highlight.is_none()
        && font_size.is_none()
        && link.is_none()
    {
        return Err(ToolError::new(
            "Nothing to change: give bold, italic, underline, strikethrough, vertical_align, color, highlight, font_size or link.",
        ));
    }
    let count = ranges.len();
    Ok(PreparedEdit::new(move |tx| {
        let ranges = ranges.into_iter();
        let ranges: Vec<Range> = ranges
            .flat_map(|range| tracked::whole(tx.doc(), id, range))
            .collect();
        for range in ranges {
            tx.format_text(range, |props| {
                if let Some(bold) = bold {
                    props.bold = Some(bold);
                }
                if let Some(italic) = italic {
                    props.italic = Some(italic);
                }
                if let Some(underline) = underline {
                    props.underline = Some(underline);
                }
                if let Some(strikethrough) = strikethrough {
                    props.strikethrough = Some(strikethrough);
                }
                if let Some(vertical_align) = vertical_align {
                    props.vertical_align = vertical_align;
                }
                if let Some(color) = color {
                    props.color = color;
                }
                if let Some(highlight) = highlight {
                    props.highlight = highlight;
                }
                if let Some(font_size) = font_size {
                    props.font_size = font_size;
                }
                match &link {
                    // A link in the hyperlink style, as Word makes one.
                    Some(Some(address)) => {
                        props.link = Some(address.clone());
                        props.style = Some(StyleId::HYPERLINK);
                    }
                    Some(None) => {
                        props.link = None;
                        if props.style.as_ref() == Some(&StyleId::HYPERLINK) {
                            props.style = None;
                        }
                    }
                    None => {}
                }
            })?;
        }
        Ok(json!({ "id": id.to_string(), "formatted": count }))
    }))
}

/// Whether `address` starts with a scheme, such as `https:` or `mailto:`.
fn has_scheme(address: &str) -> bool {
    address.split_once(':').is_some_and(|(scheme, rest)| {
        scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            && !rest.is_empty()
    })
}
