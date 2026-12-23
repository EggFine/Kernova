//! The document's styles: what they say, and making and changing them.

use super::characters::{TextLook, look_properties};
use super::paragraphs::{ParagraphSpacing, spacing_properties};
use super::read::paragraph_info;
use super::*;
use kernova_document::{RunProps, Style, StyleId, StyleKind, Styles, VerticalAlign};
use serde_json::Map;
use std::collections::BTreeMap;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[
    Tool {
        name: "get_styles",
        title: "Read the styles",
        description: "Lists the document's styles. Each has its id and name; its `kind`, \"paragraph\" for whole paragraphs or \"character\" for text within them; `based_on`, the style it takes everything from that it does not say itself; `next`, the style of the paragraph that follows one in it, where that is another; whether the gallery shows it; in how many paragraphs it is used; and, under `says`, the formatting it sets itself, by the names set_style takes.",
        properties: || {
            json!({
                "used_only": { "type": "boolean", "description": "List only the styles something is in. Defaults to false." },
            })
        },
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(get_styles),
    },
    Tool {
        name: "set_style",
        title: "Make or change a style",
        description: "Changes a style, and with it the look of everything that is in it, or makes a new one with `new_name`. Give only what changes; what a style does not say comes from the style it is based on. To make a document look different all over, change its styles rather than each paragraph. Give a new style to paragraphs with set_paragraph_format, or to text with format_text.",
        properties: || {
            let mut properties = json!({
                "style": { "type": "string", "description": "The style to change, by its id or name from get_styles. Leave out with `new_name`." },
                "new_name": { "type": "string", "description": "The name of a style to make, such as \"图注\", in place of `style`." },
                "kind": { "type": "string", "enum": ["paragraph", "character"], "description": "What a new style is for. Defaults to \"paragraph\"." },
                "based_on": { "type": "string", "description": "The style it is based on, by id or name, or \"\" for none. A new paragraph style is based on \"Normal\" if this is left out." },
                "next": { "type": "string", "description": "The paragraph style of the paragraph that follows when Enter is pressed at the end of one in this style, by id or name." },
                "in_gallery": { "type": "boolean", "description": "Whether the ribbon's gallery of styles shows it." },
                "alignment": { "type": "string", "enum": ["left", "center", "right", "justify"] },
            });
            add_properties(&mut properties, look_properties());
            add_properties(&mut properties, spacing_properties());
            properties
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_style),
    },
];

/// In how many paragraphs each style is used.
fn uses(doc: &Document) -> BTreeMap<StyleId, usize> {
    let mut uses = BTreeMap::new();
    for (_, paragraph) in doc.all_paragraphs() {
        *uses.entry(paragraph.style.clone()).or_insert(0) += 1;
        let mut in_text: Vec<&StyleId> = Vec::new();
        for style in (paragraph.runs.iter()).filter_map(|run| run.props.style.as_ref()) {
            if !in_text.contains(&style) {
                in_text.push(style);
                *uses.entry(style.clone()).or_insert(0) += 1;
            }
        }
    }
    uses
}

fn get_styles(args: &Args, open: &OpenDocument) -> Result<Value, ToolError> {
    let doc = open.content;
    let used_only = args.bool("used_only")?.unwrap_or(false);
    let uses = uses(doc);
    let styles = doc.styles().iter().filter_map(|style| {
        let used = uses.get(&style.id).copied().unwrap_or(0);
        (used > 0 || !used_only).then(|| style_info(doc, style, used))
    });
    Ok(json!({ "styles": styles.collect::<Vec<_>>() }))
}

fn style_info(doc: &Document, style: &Style, used: usize) -> Value {
    let kind = match style.kind {
        StyleKind::Paragraph => "paragraph",
        StyleKind::Character => "character",
    };
    let mut info = json!({
        "id": style.id.as_str(),
        "name": style.name,
        "kind": kind,
        "in_gallery": style.listing().quick,
        "used_in": used,
    });
    if let Some(base) = &style.based_on {
        info["based_on"] = json!(base.as_str());
    }
    if let Some(next) = style.next.as_ref().filter(|next| **next != style.id) {
        info["next"] = json!(next.as_str());
    }
    let mut says = text_info(&style.run);
    says.append(&mut paragraph_info(
        &style.paragraph,
        style_width(doc, style),
    ));
    if !says.is_empty() {
        info["says"] = Value::Object(says);
    }
    info
}

/// The formatting of text, by the names [`look_properties`] has.
pub(super) fn text_info(run: &RunProps) -> Map<String, Value> {
    let mut info = Map::new();
    let mut put = |name: &str, value: Option<Value>| {
        info.extend(value.map(|value| (name.to_owned(), value)));
    };
    put("bold", run.bold.map(Value::from));
    put("italic", run.italic.map(Value::from));
    put("underline", run.underline.map(Value::from));
    put("strikethrough", run.strikethrough.map(Value::from));
    let align = run.vertical_align.map(|align| match align {
        VerticalAlign::Baseline => "baseline",
        VerticalAlign::Superscript => "superscript",
        VerticalAlign::Subscript => "subscript",
    });
    put("vertical_align", align.map(Value::from));
    let color = |color: kernova_document::Color| json!(format!("#{}", color.to_hex()));
    put("color", run.color.map(color));
    put("highlight", run.highlight.map(color));
    put("font_size", run.font_size.map(|size| json!(round2(size))));
    put("font", run.font_family.clone().map(Value::from));
    let east_asian = run.font_family_east_asia.clone();
    put("font_east_asia", east_asian.map(Value::from));
    info
}

/// One character in a style, in points, which its indents are counted in.
fn style_width(doc: &Document, style: &Style) -> f32 {
    let base = style.based_on.as_ref();
    let base = base.map(|base| doc.styles().resolve_paragraph(base).run);
    let size = style.run.font_size;
    size.or(base.and_then(|run| run.font_size)).unwrap_or(10.5)
}

/// The style an agent named, by id or by name, and the built-in style to add
/// first if the document lacks it.
pub(super) fn style_named(
    doc: &Document,
    kind: StyleKind,
    written: &str,
) -> Result<(StyleId, Option<Style>), ToolError> {
    let styles = doc.styles();
    let written = written.trim();
    let is_it = |style: &&Style| {
        style.kind == kind
            && (style.id.as_str().eq_ignore_ascii_case(written)
                || style.name.eq_ignore_ascii_case(written))
    };
    if let Some(style) = styles.iter().find(is_it) {
        return Ok((style.id.clone(), None));
    }
    if let Some(style) = Styles::builtin().iter().find(is_it) {
        return Ok((style.id.clone(), Some(style.clone())));
    }
    let what = match kind {
        StyleKind::Paragraph => "paragraph",
        StyleKind::Character => "character",
    };
    let available = styles.iter().filter(|style| style.kind == kind);
    let available: Vec<&str> = available.map(|style| style.id.as_str()).collect();
    Err(ToolError::new(format!(
        "There is no {what} style `{written}`. The document has: {}.",
        available.join(", ")
    )))
}

/// Whether basing `style` on `base` would make it be based on itself.
fn goes_round(styles: &Styles, style: &StyleId, base: &StyleId) -> bool {
    let mut next = Some(base.clone());
    for _ in 0..=styles.len() {
        match next {
            Some(id) if id == *style => return true,
            Some(id) => next = styles.get(&id).and_then(|style| style.based_on.clone()),
            None => return false,
        }
    }
    false
}

/// An id for a new style of a name: the letters and digits any program
/// reads.
fn new_id(styles: &Styles, name: &str) -> StyleId {
    let letters = name.chars().filter(char::is_ascii_alphanumeric).take(60);
    let letters: String = letters.collect();
    let is_readable = name.is_ascii() && !letters.is_empty();
    let stem = if is_readable { &letters } else { "Style" };
    let first = is_readable.then(|| StyleId::new(stem.to_owned()));
    let numbered = (1..).map(|number| StyleId::new(format!("{stem}{number}")));
    let mut ids = first.into_iter().chain(numbered);
    let free = ids.find(|id| !styles.contains(id));
    free.unwrap_or(StyleId::NORMAL)
}

fn set_style(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let new_name = args.str("new_name")?.map(str::trim);
    let kind = match args.str("kind")? {
        None => None,
        Some("paragraph") => Some(StyleKind::Paragraph),
        Some("character") => Some(StyleKind::Character),
        Some(other) => {
            return Err(ToolError::new(format!(
                "`kind` is \"paragraph\" or \"character\", not `{other}`."
            )));
        }
    };
    let is_new = new_name.is_some();
    let mut style = match (args.str("style")?, new_name) {
        (Some(_), Some(_)) => {
            return Err(ToolError::new(
                "Give `style` to change a style or `new_name` to make one, not both.",
            ));
        }
        (None, None) => {
            return Err(ToolError::new(
                "Give the `style` to change, or the `new_name` of one to make.",
            ));
        }
        (Some(written), None) => {
            let paragraphs = style_named(doc, StyleKind::Paragraph, written);
            let named = paragraphs.or_else(|_| style_named(doc, StyleKind::Character, written));
            let (id, built_in) = named.map_err(|_| {
                ToolError::new(format!(
                    "There is no style `{written}`; get_styles lists them. To make one, give `new_name`."
                ))
            })?;
            let found = built_in.or_else(|| doc.styles().get(&id).cloned());
            let found = found.ok_or_else(|| ToolError::new("The style is gone."))?;
            if kind.is_some_and(|kind| kind != found.kind) {
                return Err(ToolError::new(
                    "A style's kind cannot change; make a new one with `new_name`.",
                ));
            }
            found
        }
        (None, Some(name)) => {
            if name.is_empty() || name.contains([',', ';']) {
                return Err(ToolError::new(
                    "`new_name` must be a name, without commas and semicolons.",
                ));
            }
            let is_taken = |style: &Style| style.name.to_lowercase() == name.to_lowercase();
            if let Some(taken) = doc.styles().iter().find(|style| is_taken(style)) {
                return Err(ToolError::new(format!(
                    "There is a style named `{name}` already, `{}`; change it with `style`.",
                    taken.id.as_str()
                )));
            }
            let id = new_id(doc.styles(), name);
            match kind.unwrap_or_default() {
                StyleKind::Paragraph => Style::paragraph(id, name),
                StyleKind::Character => Style::character(id, name),
            }
        }
    };
    // Built-in styles that the document lacks, for this one to name.
    let mut lacking = Vec::new();
    let mut named = |kind: StyleKind, written: &str| -> Result<StyleId, ToolError> {
        let (id, built_in) = style_named(doc, kind, written)?;
        lacking.extend(built_in);
        Ok(id)
    };
    match args.str("based_on")? {
        None => {}
        Some("") => style.based_on = None,
        Some(written) => {
            let base = named(style.kind, written)?;
            if goes_round(doc.styles(), &style.id, &base) {
                return Err(ToolError::new(format!(
                    "`{}` is based on `{}` itself, so that cannot be based on it.",
                    base.as_str(),
                    style.id.as_str()
                )));
            }
            style.based_on = Some(base);
        }
    }
    let is_paragraph = style.kind == StyleKind::Paragraph;
    let spacing = ParagraphSpacing::from_args(args)?;
    let alignment = args.str("alignment")?.map(alignment).transpose()?;
    let next = args.str("next")?;
    if !is_paragraph && (alignment.is_some() || next.is_some() || !spacing.is_empty()) {
        return Err(ToolError::new(
            "A character style has no alignment, indents, spacing or `next`: those are a paragraph style's.",
        ));
    }
    if let Some(written) = next {
        let is_itself = written == style.id.as_str() || written == style.name;
        style.next = match written {
            "" => None,
            _ if is_itself => Some(style.id.clone()),
            _ => Some(named(StyleKind::Paragraph, written)?),
        };
    }
    if let Some(shown) = args.bool("in_gallery")? {
        let mut listing = style.listing();
        listing.quick = shown;
        style.listing = Some(listing);
    }
    TextLook::from_args(args)?.apply(&mut style.run);
    if let Some(alignment) = alignment {
        style.paragraph.alignment = Some(alignment);
    }
    let width = style_width(doc, &style);
    spacing.apply(&mut style.paragraph, width);
    if doc.styles().get(&style.id) == Some(&style) {
        return Err(ToolError::new(
            "Nothing to change: the style is like that already, or nothing was given to change.",
        ));
    }
    let used = uses(doc).get(&style.id).copied().unwrap_or(0);
    Ok(PreparedEdit::new(move |tx| {
        for style in &lacking {
            if !tx.doc().styles().contains(&style.id) {
                tx.set_style(without_missing(tx.doc().styles(), style.clone()))?;
            }
        }
        let answer = json!({ "style": style.id.as_str(), "made": is_new, "used_in": used });
        tx.set_style(without_missing(tx.doc().styles(), style.clone()))?;
        Ok(answer)
    }))
}

/// A style without the names of styles that are not there.
fn without_missing(styles: &Styles, mut style: Style) -> Style {
    let own = style.id.clone();
    style.based_on = style.based_on.filter(|base| styles.contains(base));
    let is_there = |next: &StyleId| *next == own || styles.contains(next);
    style.next = style.next.filter(is_there);
    style
}
