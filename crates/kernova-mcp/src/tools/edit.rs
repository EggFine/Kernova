//! Tools that change the document. Each checks everything it can while
//! preparing, so applying the edit only fails if the document changed in
//! between.

use super::markdown::{adopt, parse};
use super::{
    Args, DocumentContext, PreparedEdit, ToolError, id_strings, paragraph_id, paragraph_ids,
};
use kernova_document::find_in_text;
use kernova_document::{
    Alignment, BlockId, Color, Document, IMAGE_CHAR, ImageData, ImageId, InlineImage, ListDef,
    ListKind, ListRef, MAX_LIST_LEVEL, PaperSize, Paragraph, Position, Range, Run, RunProps,
    StyleId, StyleKind, Styles,
};
use serde_json::json;
use std::ops::Range as Bytes;

/// The byte ranges of matches, by paragraph.
type Matches = Vec<(BlockId, Vec<Bytes<usize>>)>;

pub(crate) fn insert_paragraphs(
    args: &Args,
    context: &DocumentContext,
) -> Result<PreparedEdit, ToolError> {
    args.allow(&["markdown", "after"])?;
    let doc = context.document;
    let parsed = parse(args.required_str("markdown")?, doc);
    let after = match args.str("after")? {
        Some("start") => None,
        Some(id) => Some(paragraph_id(doc, id)?),
        None => doc.blocks().last().map(|block| block.id),
    };
    let join = after.and_then(|id| doc.paragraph(id)).and_then(|p| p.list);
    Ok(PreparedEdit::new(move |tx| {
        let warnings = parsed.warnings.clone();
        let paragraphs = adopt(tx, parsed, join)?;
        let ids = tx.insert_paragraphs(after, paragraphs)?;
        Ok(json!({ "inserted": id_strings(&ids), "warnings": warnings }))
    }))
}

pub(crate) fn replace_paragraph(
    args: &Args,
    context: &DocumentContext,
) -> Result<PreparedEdit, ToolError> {
    args.allow(&["id", "markdown"])?;
    let doc = context.document;
    let id = paragraph_id(doc, args.required_str("id")?)?;
    let parsed = parse(args.required_str("markdown")?, doc);
    let target = doc
        .paragraph(id)
        .expect("paragraph_id checks the id")
        .clone();
    Ok(PreparedEdit::new(move |tx| {
        let warnings = parsed.warnings.clone();
        let mut paragraphs = adopt(tx, parsed, target.list)?.into_iter();
        let first = paragraphs.next().unwrap_or_default();
        tx.update_paragraph(id, |paragraph| {
            if paragraph.style != first.style {
                paragraph.props = first.props;
            }
            paragraph.style = first.style;
            paragraph.list = match (first.list, target.list) {
                // A top-level item that stays in the paragraph's list keeps
                // its level there.
                (Some(new), Some(old)) if new.list == old.list && new.level == 0 => Some(old),
                (new, _) => new,
            };
            paragraph.runs = first.runs;
        })?;
        let inserted = tx.insert_paragraphs(Some(id), paragraphs.collect())?;
        Ok(json!({
            "id": id.to_string(),
            "inserted": id_strings(&inserted),
            "warnings": warnings,
        }))
    }))
}

pub(crate) fn replace_text(
    args: &Args,
    context: &DocumentContext,
) -> Result<PreparedEdit, ToolError> {
    args.allow(&["find", "replace", "id", "all"])?;
    let doc = context.document;
    let find = args.required_str("find")?;
    let replace = args.required_str("replace")?.replace("\r\n", "\n");
    let scope = args
        .str("id")?
        .map(|id| paragraph_id(doc, id))
        .transpose()?;
    let all = args.bool("all")?.unwrap_or(false);
    let found = find_exact(doc, scope, find, all)?;
    let replaced: usize = found.iter().map(|(_, ranges)| ranges.len()).sum();
    Ok(PreparedEdit::new(move |tx| {
        let mut ids = Vec::with_capacity(found.len());
        for (id, ranges) in found {
            tx.update_paragraph(id, |paragraph| {
                for range in ranges.iter().rev() {
                    // The replacement takes the formatting of the first
                    // character it replaces.
                    let text = paragraph.text();
                    let first = text[range.start..].chars().next().map_or(0, char::len_utf8);
                    let props = paragraph.props_at(range.start + first);
                    paragraph.delete(range.clone());
                    if !replace.is_empty() {
                        paragraph.insert(range.start, &replace, props);
                    }
                }
            })?;
            ids.push(id);
        }
        Ok(json!({ "replaced": replaced, "paragraphs": id_strings(&ids) }))
    }))
}

/// Where `find` occurs exactly, in one paragraph or all of them: refused
/// unless it occurs once or `all` allows more.
fn find_exact(
    doc: &Document,
    scope: Option<BlockId>,
    find: &str,
    all: bool,
) -> Result<Matches, ToolError> {
    if find.is_empty() {
        return Err(ToolError::new("The text to find must not be empty."));
    }
    let found: Matches = doc
        .paragraphs()
        .filter(|(id, _)| scope.is_none_or(|scope| scope == *id))
        .filter_map(|(id, paragraph)| {
            let ranges = find_in_text(&paragraph.text(), find, true);
            (!ranges.is_empty()).then_some((id, ranges))
        })
        .collect();
    let count: usize = found.iter().map(|(_, ranges)| ranges.len()).sum();
    let place = match scope {
        Some(id) => format!("paragraph {id}"),
        None => "the document".to_owned(),
    };
    if count == 0 {
        return Err(ToolError::new(format!(
            "The text {find:?} is not in {place}. It must match exactly, within one paragraph; use search to find it."
        )));
    }
    if count > 1 && !all {
        let ids: Vec<String> = found.iter().map(|(id, _)| id.to_string()).collect();
        return Err(ToolError::new(format!(
            "The text {find:?} occurs {count} times in {place} (in {}). Give more of the text around it so it is unique, pass `id`, or set `all` to true.",
            ids.join(", ")
        )));
    }
    Ok(found)
}

pub(crate) fn delete_paragraphs(
    args: &Args,
    context: &DocumentContext,
) -> Result<PreparedEdit, ToolError> {
    args.allow(&["ids"])?;
    let doc = context.document;
    let written = args
        .str_list("ids")?
        .ok_or_else(|| ToolError::new("`ids` is required."))?;
    let ids = paragraph_ids(doc, &written)?;
    if ids.len() == doc.blocks().len() {
        return Err(ToolError::new(
            "A document keeps at least one paragraph. Leave one, or replace it with replace_paragraph.",
        ));
    }
    Ok(PreparedEdit::new(move |tx| {
        for id in &ids {
            tx.remove_block(*id)?;
        }
        Ok(json!({ "deleted": id_strings(&ids) }))
    }))
}

pub(crate) fn set_paragraph_format(
    args: &Args,
    context: &DocumentContext,
) -> Result<PreparedEdit, ToolError> {
    args.allow(&["ids", "style", "alignment", "list", "list_level"])?;
    let doc = context.document;
    let written = args
        .str_list("ids")?
        .ok_or_else(|| ToolError::new("`ids` is required."))?;
    let ids = paragraph_ids(doc, &written)?;
    let style = args
        .str("style")?
        .map(|style| paragraph_style(doc, style))
        .transpose()?;
    let alignment = args.str("alignment")?.map(alignment).transpose()?;
    let list = match args.str("list")? {
        None => None,
        Some("bullet") => Some(Some(ListKind::Bullet)),
        Some("numbered") => Some(Some(ListKind::Ordered)),
        Some("none") => Some(None),
        Some(other) => {
            return Err(ToolError::new(format!(
                "Unknown list `{other}`; use \"bullet\", \"numbered\" or \"none\"."
            )));
        }
    };
    let level = args
        .integer("list_level", 0, u64::from(MAX_LIST_LEVEL))?
        .map(|level| level as u8);
    if level.is_some() && list.is_none() {
        let outside: Vec<String> = ids
            .iter()
            .filter(|id| doc.paragraph(**id).is_some_and(|p| p.list.is_none()))
            .map(BlockId::to_string)
            .collect();
        if !outside.is_empty() {
            let verb = if outside.len() == 1 { "is" } else { "are" };
            return Err(ToolError::new(format!(
                "{} {verb} not in a list, so there is no list level to set; set `list` as well.",
                outside.join(", ")
            )));
        }
    }
    if style.is_none() && alignment.is_none() && list.is_none() && level.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give `style`, `alignment`, `list` or `list_level`.",
        ));
    }
    // A new list item continues a list of its kind just above.
    let above = doc
        .index_of(ids[0])
        .and_then(|index| index.checked_sub(1))
        .and_then(|index| doc.blocks()[index].as_paragraph())
        .and_then(|p| p.list);
    Ok(PreparedEdit::new(move |tx| {
        if let Some((id, Some(add))) = &style
            && !tx.doc().styles().contains(id)
        {
            tx.set_style(add.clone())?;
        }
        let list_id = match list {
            Some(Some(kind)) => Some(
                match above.filter(|list| tx.doc().list(list.list).map(|d| d.kind) == Some(kind)) {
                    Some(above) => above.list,
                    None => tx.define_list(match kind {
                        ListKind::Bullet => ListDef::bullet(),
                        ListKind::Ordered => ListDef::ordered(1),
                    })?,
                },
            ),
            _ => None,
        };
        for id in &ids {
            tx.update_paragraph(*id, |paragraph| {
                if let Some((style, _)) = &style {
                    paragraph.style = style.clone();
                }
                if let Some(alignment) = alignment {
                    paragraph.props.alignment = Some(alignment);
                }
                match (list, list_id) {
                    (Some(None), _) => paragraph.list = None,
                    (_, Some(list)) => {
                        let level = level.or(paragraph.list.map(|l| l.level)).unwrap_or(0);
                        paragraph.list = Some(ListRef { list, level });
                    }
                    _ => {
                        if let (Some(level), Some(current)) = (level, &mut paragraph.list) {
                            current.level = level;
                        }
                    }
                }
            })?;
        }
        Ok(json!({ "updated": id_strings(&ids) }))
    }))
}

/// The paragraph style an agent named, by id or by name, and the built-in
/// style to add first if the document lacks it.
fn paragraph_style(
    doc: &Document,
    written: &str,
) -> Result<(StyleId, Option<kernova_document::Style>), ToolError> {
    let styles = doc.styles();
    let named = styles.iter().find(|style| {
        style.kind == StyleKind::Paragraph
            && (style.id.as_str() == written
                || style.id.as_str().eq_ignore_ascii_case(written)
                || style.name.eq_ignore_ascii_case(written))
    });
    if let Some(style) = named {
        return Ok((style.id.clone(), None));
    }
    let builtin = Styles::builtin();
    let id = StyleId::new(written);
    if let Some(style) = builtin
        .get(&id)
        .filter(|style| style.kind == StyleKind::Paragraph)
    {
        return Ok((id, Some(style.clone())));
    }
    let available: Vec<&str> = styles
        .iter()
        .filter(|style| style.kind == StyleKind::Paragraph)
        .map(|style| style.id.as_str())
        .collect();
    Err(ToolError::new(format!(
        "There is no paragraph style `{written}`. The document has: {}.",
        available.join(", ")
    )))
}

fn alignment(written: &str) -> Result<Alignment, ToolError> {
    match written {
        "left" => Ok(Alignment::Left),
        "center" => Ok(Alignment::Center),
        "right" => Ok(Alignment::Right),
        "justify" => Ok(Alignment::Justify),
        other => Err(ToolError::new(format!(
            "Unknown alignment `{other}`; use \"left\", \"center\", \"right\" or \"justify\"."
        ))),
    }
}

pub(crate) fn format_text(
    args: &Args,
    context: &DocumentContext,
) -> Result<PreparedEdit, ToolError> {
    args.allow(&[
        "id",
        "text",
        "all",
        "bold",
        "italic",
        "underline",
        "strikethrough",
        "color",
        "font_size",
    ])?;
    let doc = context.document;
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
    let color = match args.str("color")? {
        None => None,
        Some("") => Some(None),
        Some(hex) => Some(Some(Color::from_hex(hex).ok_or_else(|| {
            ToolError::new(format!("`{hex}` is not a color; write it as \"#RRGGBB\"."))
        })?)),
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
    if [bold, italic, underline, strikethrough]
        .iter()
        .all(Option::is_none)
        && color.is_none()
        && font_size.is_none()
    {
        return Err(ToolError::new(
            "Nothing to change: give bold, italic, underline, strikethrough, color or font_size.",
        ));
    }
    let count = ranges.len();
    Ok(PreparedEdit::new(move |tx| {
        for range in ranges {
            let range = Range::new(Position::new(id, range.start), Position::new(id, range.end));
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
                if let Some(color) = color {
                    props.color = color;
                }
                if let Some(font_size) = font_size {
                    props.font_size = font_size;
                }
            })?;
        }
        Ok(json!({ "id": id.to_string(), "formatted": count }))
    }))
}

/// The smallest text area a page may keep between its margins.
const MIN_TEXT_CM: f32 = 2.0;

pub(crate) fn set_page_setup(
    args: &Args,
    context: &DocumentContext,
) -> Result<PreparedEdit, ToolError> {
    args.allow(&[
        "paper",
        "orientation",
        "margin_top_cm",
        "margin_bottom_cm",
        "margin_left_cm",
        "margin_right_cm",
    ])?;
    let mut page = *context.document.page();
    let mut changed = false;
    if let Some(name) = args.str("paper")? {
        let paper = PaperSize::named(name).ok_or_else(|| {
            let names: Vec<&str> = PaperSize::ALL.iter().map(|paper| paper.name()).collect();
            ToolError::new(format!(
                "Unknown paper `{name}`; use one of {}.",
                names.join(", ")
            ))
        })?;
        page = page.with_paper(paper);
        changed = true;
    }
    if let Some(orientation) = args.str("orientation")? {
        let landscape = match orientation {
            "portrait" => false,
            "landscape" => true,
            other => {
                return Err(ToolError::new(format!(
                    "Unknown orientation `{other}`; use \"portrait\" or \"landscape\"."
                )));
            }
        };
        page = page.with_landscape(landscape);
        changed = true;
    }
    let margins = [
        ("margin_top_cm", &mut page.margins.top),
        ("margin_bottom_cm", &mut page.margins.bottom),
        ("margin_left_cm", &mut page.margins.left),
        ("margin_right_cm", &mut page.margins.right),
    ];
    for (name, margin) in margins {
        if let Some(value) = args.number(name)? {
            if !(0.0..=100.0).contains(&value) {
                return Err(ToolError::new(format!(
                    "`{name}` must be from 0 to 100 centimetres."
                )));
            }
            *margin = value as f32 * super::POINTS_PER_CM;
            changed = true;
        }
    }
    if !changed {
        return Err(ToolError::new(
            "Nothing to change: give paper, orientation or a margin.",
        ));
    }
    let min = MIN_TEXT_CM * super::POINTS_PER_CM;
    if page.content_width() < min || page.content_height() < min {
        return Err(ToolError::new(format!(
            "These margins leave less than {MIN_TEXT_CM} cm for text across or down the page. Make them smaller."
        )));
    }
    Ok(PreparedEdit::new(move |tx| {
        tx.set_page(page)?;
        Ok(super::page_info(&page))
    }))
}

pub(crate) fn insert_image(
    args: &Args,
    context: &DocumentContext,
) -> Result<PreparedEdit, ToolError> {
    args.allow(&["data", "after", "width_cm"])?;
    let doc = context.document;
    let data = args
        .str("data")?
        .ok_or_else(|| ToolError::new("`path` is required: the picture file to insert."))?;
    let bytes = kernova_document::base64::decode(data)
        .ok_or_else(|| ToolError::new("The picture data is not base64."))?;
    let picture = ImageData::from_bytes(bytes).ok_or_else(|| {
        ToolError::new("The file is not a picture Kernova knows; use PNG, JPEG, GIF, BMP or WebP.")
    })?;
    let after = match args.str("after")? {
        Some("start") => None,
        Some(id) => Some(paragraph_id(doc, id)?),
        None => doc.blocks().last().map(|block| block.id),
    };
    let width = match args.number("width_cm")? {
        Some(cm) if (0.1..=100.0).contains(&cm) => Some(cm as f32 * super::POINTS_PER_CM),
        Some(_) => return Err(ToolError::new("`width_cm` must be from 0.1 to 100.")),
        None => None,
    };
    let max_width = doc.page().content_width();
    Ok(PreparedEdit::new(move |tx| {
        let mut shown = InlineImage::fitting(ImageId(0), &picture, max_width);
        if let Some(width) = width {
            shown.height *= width / shown.width;
            shown.width = width;
        }
        shown.image = tx.add_image(picture)?;
        let paragraph = Paragraph::new().with_run(Run::styled(
            IMAGE_CHAR.to_string(),
            RunProps {
                image: Some(shown),
                ..Default::default()
            },
        ));
        let ids = tx.insert_paragraphs(after, vec![paragraph])?;
        Ok(json!({
            "inserted": id_strings(&ids),
            "image": shown.image.to_string(),
            "width_cm": super::cm(shown.width),
            "height_cm": super::cm(shown.height),
        }))
    }))
}
