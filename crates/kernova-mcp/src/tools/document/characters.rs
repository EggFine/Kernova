//! The look of text within a paragraph, and links.

use super::styles::style_named;
use super::*;
use kernova_document::{Color, Paragraph, RunProps, StyleId, StyleKind, VerticalAlign};

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[Tool {
    name: "format_text",
    title: "Format text",
    description: "Changes character formatting in one paragraph: of `text` within it, which must occur once unless `all` is true, or of the whole paragraph when `text` is omitted. Set only the properties to change.",
    properties: || {
        let mut properties = json!({
            "id": id("Id of the paragraph."),
            "text": { "type": "string", "description": "The exact text to format. Omit to format the whole paragraph." },
            "all": every_occurrence(),
            "style": {
                "type": "string",
                "description": "A character style, by its id or name from get_styles, or \"\" for none.",
            },
            "link": {
                "type": "string",
                "description": "Make the text a hyperlink to this full address, such as \"https://example.com\" or \"mailto:ada@example.com\", or \"\" to make it plain text again.",
            },
        });
        add_properties(&mut properties, look_properties());
        properties
    },
    required: &["id"],
    hints: Hints::IDEMPOTENT,
    reach: Reach::OpenFile,
    run: Run::Edit(format_text),
}];

/// The arguments that say how text looks: a stretch of it here, a style's in
/// set_style.
pub(super) fn look_properties() -> Value {
    json!({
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
        "font": {
            "type": "string",
            "description": "Font of Latin text, such as \"Times New Roman\", or \"\" to use the style's.",
        },
        "font_east_asia": {
            "type": "string",
            "description": "Font of Chinese, Japanese and Korean text, such as \"宋体\", or \"\" to use the style's.",
        },
    })
}

/// How text is to look, as [`look_properties`] was given: what is `None`
/// stays, and an inner `None` leaves it to the style.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct TextLook {
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strikethrough: Option<bool>,
    vertical_align: Option<Option<VerticalAlign>>,
    color: Option<Option<Color>>,
    highlight: Option<Option<Color>>,
    font_size: Option<Option<f32>>,
    font: Option<Option<String>>,
    font_east_asia: Option<Option<String>>,
}

impl TextLook {
    pub(super) fn from_args(args: &Args) -> Result<Self, ToolError> {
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
        let font = |name: &str| -> Result<Option<Option<String>>, ToolError> {
            let font = args.str(name)?.map(str::trim);
            Ok(font.map(|font| (!font.is_empty()).then(|| font.to_owned())))
        };
        Ok(TextLook {
            bold: args.bool("bold")?,
            italic: args.bool("italic")?,
            underline: args.bool("underline")?,
            strikethrough: args.bool("strikethrough")?,
            vertical_align,
            color: args.theme_or_fixed_color("color")?,
            highlight: args.color("highlight")?,
            font_size,
            font: font("font")?,
            font_east_asia: font("font_east_asia")?,
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        *self == TextLook::default()
    }

    pub(super) fn apply(&self, props: &mut RunProps) {
        fn set<T: Clone>(field: &mut Option<T>, given: &Option<Option<T>>) {
            if let Some(given) = given {
                field.clone_from(given);
            }
        }
        set(&mut props.bold, &self.bold.map(Some));
        set(&mut props.italic, &self.italic.map(Some));
        set(&mut props.underline, &self.underline.map(Some));
        set(&mut props.strikethrough, &self.strikethrough.map(Some));
        set(&mut props.vertical_align, &self.vertical_align);
        set(&mut props.color, &self.color);
        set(&mut props.highlight, &self.highlight);
        set(&mut props.font_size, &self.font_size);
        set(&mut props.font_family, &self.font);
        set(&mut props.font_family_east_asia, &self.font_east_asia);
    }
}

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
    let look = TextLook::from_args(args)?;
    let style = match args.str("style")? {
        None => None,
        Some("") => Some(None),
        Some(written) => Some(Some(style_named(doc, StyleKind::Character, written)?)),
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
    if look.is_empty() && style.is_none() && link.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give style, bold, italic, underline, strikethrough, vertical_align, color, highlight, font_size, font, font_east_asia or link.",
        ));
    }
    let count = ranges.len();
    Ok(PreparedEdit::new(move |tx| {
        if let Some(Some((id, Some(add)))) = &style
            && !tx.doc().styles().contains(id)
        {
            tx.set_style(add.clone())?;
        }
        let pieces = ranges.into_iter();
        let pieces: Vec<Range> = pieces
            .flat_map(|range| changes::pieces(tx.doc(), id, range))
            .collect();
        for range in pieces {
            tx.format_text(range, |props| {
                if let Some(style) = &style {
                    props.style = style.as_ref().map(|(id, _)| id.clone());
                }
                look.apply(props);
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
