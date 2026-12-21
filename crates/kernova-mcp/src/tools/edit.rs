//! Tools that change the document. Each checks everything it can while
//! preparing, so applying the edit only fails if the document changed in
//! between.

use super::markdown::{adopt, parse};
use super::{
    Args, DocumentContext, NO_TABLE_IN_CELL, PreparedEdit, ToolError, character_width, id_strings,
    insertion, paragraph_id, paragraph_ids, table_id,
};
use kernova_document::find_in_text;
use kernova_document::{
    Alignment, BlockId, CellRef, Color, Document, IMAGE_CHAR, ImageData, ImageId, InlineImage,
    LineSpacing, ListDef, ListKind, ListRef, MAX_LIST_LEVEL, MAX_TABLE_SIZE, PageText, PaperSize,
    Paragraph, Position, Range, Run, RunProps, StyleId, StyleKind, Styles, TableId, VerticalAlign,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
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
    let place = insertion(doc, args.str("after")?)?;
    if place.cell.is_some() && parsed.has_table() {
        return Err(ToolError::new(NO_TABLE_IN_CELL));
    }
    let (after, cell) = (place.after, place.cell);
    let join = after.and_then(|id| doc.paragraph(id)).and_then(|p| p.list);
    Ok(PreparedEdit::new(move |tx| {
        let warnings = parsed.warnings.clone();
        let mut paragraphs = adopt(tx, parsed, join)?;
        if let Some(cell) = cell {
            for paragraph in &mut paragraphs {
                paragraph.cell = Some(cell);
            }
        }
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
    if target.cell.is_some() && parsed.has_table() {
        return Err(ToolError::new(NO_TABLE_IN_CELL));
    }
    let starts_with_table = parsed.starts_with_table();
    Ok(PreparedEdit::new(move |tx| {
        let warnings = parsed.warnings.clone();
        let mut paragraphs = adopt(tx, parsed, target.list)?;
        if let Some(cell) = target.cell {
            for paragraph in &mut paragraphs {
                paragraph.cell = Some(cell);
            }
        }
        // A table cannot take the paragraph's place under its id: the
        // paragraph goes, and the content comes in where it was.
        if starts_with_table {
            let inserted = tx.insert_paragraphs(Some(id), paragraphs)?;
            tx.remove_block(id)?;
            return Ok(json!({
                "removed": id.to_string(),
                "inserted": id_strings(&inserted),
                "warnings": warnings,
            }));
        }
        let mut paragraphs = paragraphs.into_iter();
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
    // A table all of whose paragraphs go is removed; a cell all of whose
    // paragraphs go keeps its first one, emptied.
    let listed: BTreeSet<BlockId> = ids.iter().copied().collect();
    let cell_of = |id: &BlockId| doc.paragraph(*id).and_then(|p| p.cell);
    let mut tables = BTreeSet::new();
    let mut emptied = Vec::new();
    for cell in ids
        .iter()
        .filter_map(cell_of)
        .collect::<BTreeSet<CellRef>>()
    {
        let whole_table = doc.table_blocks(cell.table).is_some_and(|range| {
            doc.blocks()[range]
                .iter()
                .all(|block| listed.contains(&block.id))
        });
        if whole_table {
            tables.insert(cell.table);
            continue;
        }
        let blocks = doc.cell_blocks(cell);
        if blocks.iter().all(|id| listed.contains(id)) {
            emptied.push(blocks[0]);
        }
    }
    let removed: Vec<BlockId> = ids
        .iter()
        .copied()
        .filter(|id| !emptied.contains(id))
        .filter(|id| cell_of(id).is_none_or(|cell| !tables.contains(&cell.table)))
        .collect();
    Ok(PreparedEdit::new(move |tx| {
        for table in &tables {
            tx.remove_table(*table)?;
        }
        for id in &removed {
            tx.remove_block(*id)?;
        }
        for id in &emptied {
            tx.update_paragraph(*id, |paragraph| paragraph.runs.clear())?;
        }
        let mut answer = json!({ "deleted": id_strings(&ids) });
        if !emptied.is_empty() {
            answer["emptied"] = json!(id_strings(&emptied));
            answer["note"] = json!(
                "A table cell keeps a paragraph, so the last one of each emptied cell stays, without its text."
            );
        }
        if !tables.is_empty() {
            let tables: Vec<String> = tables.iter().map(TableId::to_string).collect();
            answer["deleted_tables"] = json!(tables);
        }
        Ok(answer)
    }))
}

pub(crate) fn set_paragraph_format(
    args: &Args,
    context: &DocumentContext,
) -> Result<PreparedEdit, ToolError> {
    args.allow(&[
        "ids",
        "style",
        "alignment",
        "list",
        "list_level",
        "indent_left_chars",
        "indent_right_chars",
        "first_line_indent_chars",
        "space_before_pt",
        "space_after_pt",
        "line_spacing",
        "exact_line_spacing_pt",
        "min_line_spacing_pt",
        "page_break_before",
        "keep_with_next",
    ])?;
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
    let spacing = ParagraphSpacing::from_args(args)?;
    if style.is_none()
        && alignment.is_none()
        && list.is_none()
        && level.is_none()
        && spacing.is_empty()
    {
        return Err(ToolError::new(
            "Nothing to change: give `style`, `alignment`, `list`, `list_level`, an indent, spacing, line spacing, `page_break_before` or `keep_with_next`.",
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
            // Characters of the paragraph's style, as it will be.
            let width = tx.doc().paragraph(*id).map_or(10.5, |paragraph| {
                let mut paragraph = paragraph.clone();
                if let Some((style, _)) = &style {
                    paragraph.style = style.clone();
                }
                character_width(tx.doc(), &paragraph)
            });
            tx.update_paragraph(*id, |paragraph| {
                if let Some((style, _)) = &style {
                    paragraph.style = style.clone();
                }
                spacing.apply(&mut paragraph.props, width);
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

/// The indents, spacing and pagination `set_paragraph_format` was given.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct ParagraphSpacing {
    /// In characters.
    indent_left: Option<f32>,
    indent_right: Option<f32>,
    first_line_indent: Option<f32>,
    /// In points.
    space_before: Option<f32>,
    space_after: Option<f32>,
    line_spacing: Option<LineSpacing>,
    page_break_before: Option<bool>,
    keep_with_next: Option<bool>,
}

impl ParagraphSpacing {
    fn from_args(args: &Args) -> Result<Self, ToolError> {
        let number =
            |name: &str, min: f64, max: f64, unit: &str| -> Result<Option<f32>, ToolError> {
                match args.number(name)? {
                    None => Ok(None),
                    Some(value) if (min..=max).contains(&value) => Ok(Some(value as f32)),
                    Some(_) => Err(ToolError::new(format!(
                        "`{name}` must be from {min} to {max} {unit}."
                    ))),
                }
            };
        let lines = [
            number("line_spacing", 0.25, 10.0, "times single spacing")?.map(LineSpacing::Multiple),
            number("exact_line_spacing_pt", 1.0, 1584.0, "points")?.map(LineSpacing::Exact),
            number("min_line_spacing_pt", 1.0, 1584.0, "points")?.map(LineSpacing::AtLeast),
        ];
        let mut given = lines.into_iter().flatten();
        let line_spacing = given.next();
        if given.next().is_some() {
            return Err(ToolError::new(
                "Give only one of `line_spacing`, `exact_line_spacing_pt` and `min_line_spacing_pt`.",
            ));
        }
        Ok(ParagraphSpacing {
            indent_left: number("indent_left_chars", -100.0, 100.0, "characters")?,
            indent_right: number("indent_right_chars", -100.0, 100.0, "characters")?,
            first_line_indent: number("first_line_indent_chars", -100.0, 100.0, "characters")?,
            space_before: number("space_before_pt", 0.0, 1584.0, "points")?,
            space_after: number("space_after_pt", 0.0, 1584.0, "points")?,
            line_spacing,
            page_break_before: args.bool("page_break_before")?,
            keep_with_next: args.bool("keep_with_next")?,
        })
    }

    fn is_empty(&self) -> bool {
        *self == ParagraphSpacing::default()
    }

    /// Sets what was given; indents in characters of `width` points.
    fn apply(&self, props: &mut kernova_document::ParagraphProps, width: f32) {
        if let Some(chars) = self.indent_left {
            props.indent_left = Some(chars * width);
        }
        if let Some(chars) = self.indent_right {
            props.indent_right = Some(chars * width);
        }
        if let Some(chars) = self.first_line_indent {
            props.first_line_indent = Some(chars * width);
        }
        if let Some(points) = self.space_before {
            props.space_before = Some(points);
        }
        if let Some(points) = self.space_after {
            props.space_after = Some(points);
        }
        if let Some(spacing) = self.line_spacing {
            props.line_spacing = Some(spacing);
        }
        if let Some(page_break) = self.page_break_before {
            props.page_break_before = Some(page_break);
        }
        if let Some(keep) = self.keep_with_next {
            props.keep_with_next = Some(keep);
        }
    }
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

pub(super) fn alignment(written: &str) -> Result<Alignment, ToolError> {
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
        "vertical_align",
        "color",
        "font_size",
        "link",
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
        && font_size.is_none()
        && link.is_none()
    {
        return Err(ToolError::new(
            "Nothing to change: give bold, italic, underline, strikethrough, vertical_align, color, font_size or link.",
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
                if let Some(vertical_align) = vertical_align {
                    props.vertical_align = vertical_align;
                }
                if let Some(color) = color {
                    props.color = color;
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
    let place = insertion(doc, args.str("after")?)?;
    let (after, cell) = (place.after, place.cell);
    let width = match args.number("width_cm")? {
        Some(cm) if (0.1..=100.0).contains(&cm) => Some(cm as f32 * super::POINTS_PER_CM),
        Some(_) => return Err(ToolError::new("`width_cm` must be from 0.1 to 100.")),
        None => None,
    };
    // In a table cell, the picture fits the cell.
    let max_width = cell
        .and_then(|cell| {
            let table = doc.table(cell.table)?;
            let (_, column) = table.cell_index(cell)?;
            Some(table.columns[column].width - 10.8)
        })
        .unwrap_or_else(|| doc.page().content_width())
        .max(10.0);
    Ok(PreparedEdit::new(move |tx| {
        let mut shown = InlineImage::fitting(ImageId(0), &picture, max_width);
        if let Some(width) = width {
            shown.height *= width / shown.width;
            shown.width = width;
        }
        shown.image = tx.add_image(picture)?;
        let mut paragraph = Paragraph::new().with_run(Run::styled(
            IMAGE_CHAR.to_string(),
            RunProps {
                image: Some(shown),
                ..Default::default()
            },
        ));
        paragraph.cell = cell;
        let ids = tx.insert_paragraphs(after, vec![paragraph])?;
        Ok(json!({
            "inserted": id_strings(&ids),
            "image": shown.image.to_string(),
            "width_cm": super::cm(shown.width),
            "height_cm": super::cm(shown.height),
        }))
    }))
}

/// The widest a table column may be set, in centimetres.
const MAX_COLUMN_CM: f64 = 100.0;

pub(crate) fn edit_table(
    args: &Args,
    context: &DocumentContext,
) -> Result<PreparedEdit, ToolError> {
    args.allow(&[
        "table",
        "action",
        "at",
        "count",
        "indices",
        "header_rows",
        "borders",
        "widths_cm",
        "rows",
        "columns",
        "row",
        "column",
    ])?;
    let doc = context.document;
    let id = table_id(doc, args.required_str("table")?)?;
    let table = doc.table(id).expect("table_id checks it").clone();
    let (rows, columns) = (table.rows.len(), table.columns.len());
    let action = args.required_str("action")?;
    let edit = match action {
        "insert_rows" | "insert_columns" => {
            let is_rows = action == "insert_rows";
            let len = if is_rows { rows } else { columns };
            let at = args.integer("at", 0, len as u64)?.unwrap_or(len as u64) as usize;
            let count = args.integer("count", 1, 100)?.unwrap_or(1) as usize;
            if len + count > MAX_TABLE_SIZE {
                return Err(ToolError::new(format!(
                    "A table has at most {MAX_TABLE_SIZE} rows and {MAX_TABLE_SIZE} columns."
                )));
            }
            PreparedEdit::new(move |tx| {
                let new = if is_rows {
                    tx.insert_rows(id, at, count)?
                } else {
                    tx.insert_columns(id, at, count)?
                };
                // The paragraph of each new cell, row by row.
                let grid = tx.doc().table(id).cloned().unwrap_or(table);
                let cells: Vec<Vec<String>> = grid
                    .rows
                    .iter()
                    .filter(|row| !is_rows || new.contains(&row.id))
                    .map(|row| {
                        grid.columns
                            .iter()
                            .filter(|column| is_rows || new.contains(&column.id))
                            .filter_map(|column| {
                                let cell = CellRef {
                                    table: id,
                                    row: row.id,
                                    column: column.id,
                                };
                                tx.doc().cell_blocks(cell).first().map(BlockId::to_string)
                            })
                            .collect()
                    })
                    .collect();
                let mut answer = table_size(tx.doc(), id);
                answer["new_cells"] = json!(cells);
                Ok(answer)
            })
        }
        "delete_rows" | "delete_columns" => {
            let is_rows = action == "delete_rows";
            let len = if is_rows { rows } else { columns };
            let indices = args
                .integer_list("indices", 0, len as u64 - 1)?
                .filter(|indices| !indices.is_empty())
                .ok_or_else(|| {
                    ToolError::new("`indices` is required: the row or column numbers, from 0.")
                })?;
            let ids: Vec<u32> = indices
                .iter()
                .map(|&index| {
                    if is_rows {
                        table.rows[index as usize].id
                    } else {
                        table.columns[index as usize].id
                    }
                })
                .collect();
            PreparedEdit::new(move |tx| {
                let every = if is_rows {
                    table.rows.iter().all(|row| ids.contains(&row.id))
                } else {
                    table.columns.iter().all(|column| ids.contains(&column.id))
                };
                if every {
                    tx.remove_table(id)?;
                    return Ok(json!({ "deleted_table": id.to_string() }));
                }
                if is_rows {
                    tx.remove_rows(id, &ids)?;
                } else {
                    tx.remove_columns(id, &ids)?;
                }
                Ok(table_size(tx.doc(), id))
            })
        }
        "set_header_rows" => {
            let count = args
                .integer("header_rows", 0, rows as u64)?
                .ok_or_else(|| {
                    ToolError::new(
                        "`header_rows` is required: how many rows at the top are headings.",
                    )
                })? as usize;
            PreparedEdit::new(move |tx| {
                tx.update_table(id, |grid| {
                    for (index, row) in grid.rows.iter_mut().enumerate() {
                        row.header = index < count;
                    }
                })?;
                Ok(table_size(tx.doc(), id))
            })
        }
        "set_borders" => {
            let borders = args
                .bool("borders")?
                .ok_or_else(|| ToolError::new("`borders` is required: true or false."))?;
            PreparedEdit::new(move |tx| {
                tx.update_table(id, |grid| grid.borders = borders)?;
                Ok(table_size(tx.doc(), id))
            })
        }
        "set_column_widths" => {
            let widths = args
                .number_list("widths_cm")?
                .ok_or_else(|| ToolError::new("`widths_cm` is required."))?;
            if widths.len() != columns {
                return Err(ToolError::new(format!(
                    "`widths_cm` must give all {columns} columns a width."
                )));
            }
            if widths.iter().any(|w| !(0.2..=MAX_COLUMN_CM).contains(w)) {
                return Err(ToolError::new(format!(
                    "Each width must be from 0.2 to {MAX_COLUMN_CM} cm."
                )));
            }
            PreparedEdit::new(move |tx| {
                tx.update_table(id, |grid| {
                    for (column, width) in grid.columns.iter_mut().zip(&widths) {
                        column.width = *width as f32 * super::POINTS_PER_CM;
                    }
                })?;
                Ok(table_size(tx.doc(), id))
            })
        }
        "merge_cells" => {
            let span = |name: &str, len: usize| -> Result<std::ops::Range<usize>, ToolError> {
                let pair = args
                    .integer_list(name, 0, len as u64 - 1)?
                    .filter(|pair| pair.len() == 2 && pair[0] <= pair[1])
                    .ok_or_else(|| {
                        ToolError::new(format!(
                            "`{name}` is required: the first and last index, from 0, such as [0, 1]."
                        ))
                    })?;
                Ok(pair[0] as usize..pair[1] as usize + 1)
            };
            let (merge_rows, merge_columns) = (span("rows", rows)?, span("columns", columns)?);
            if merge_rows.len() * merge_columns.len() < 2 {
                return Err(ToolError::new("Give at least two cells to merge."));
            }
            PreparedEdit::new(move |tx| {
                let cell = tx.merge_cells(id, merge_rows, merge_columns)?;
                let mut answer = table_size(tx.doc(), id);
                answer["merged_cell"] = json!(id_strings(&tx.doc().cell_blocks(cell)));
                Ok(answer)
            })
        }
        "split_cell" => {
            let row = args.integer("row", 0, rows as u64 - 1)?;
            let column = args.integer("column", 0, columns as u64 - 1)?;
            let (Some(row), Some(column)) = (row, column) else {
                return Err(ToolError::new(
                    "`row` and `column` are required: a cell of the merged cell, from 0.",
                ));
            };
            let (area_rows, area_columns) = table.area_at(row as usize, column as usize);
            if area_rows.len() * area_columns.len() < 2 {
                return Err(ToolError::new("That cell is not a merged cell."));
            }
            PreparedEdit::new(move |tx| {
                tx.split_cell(id, row as usize, column as usize)?;
                Ok(table_size(tx.doc(), id))
            })
        }
        "delete" => PreparedEdit::new(move |tx| {
            tx.remove_table(id)?;
            Ok(json!({ "deleted_table": id.to_string() }))
        }),
        other => {
            return Err(ToolError::new(format!(
                "Unknown action `{other}`; use insert_rows, insert_columns, delete_rows, delete_columns, merge_cells, split_cell, set_header_rows, set_borders, set_column_widths or delete."
            )));
        }
    };
    Ok(edit)
}

/// A table's id, size, heading rows and column widths.
pub(crate) fn table_size(doc: &Document, id: TableId) -> Value {
    let Some(table) = doc.table(id) else {
        return json!({ "table": id.to_string() });
    };
    json!({
        "table": id.to_string(),
        "rows": table.rows.len(),
        "columns": table.columns.len(),
        "header_rows": table.rows.iter().take_while(|row| row.header).count(),
        "borders": table.borders,
        "column_widths_cm": table.columns.iter().map(|c| super::cm(c.width)).collect::<Vec<_>>(),
    })
}

pub(crate) fn set_header_footer(
    args: &Args,
    context: &DocumentContext,
) -> Result<PreparedEdit, ToolError> {
    args.allow(&[
        "header",
        "footer",
        "header_alignment",
        "footer_alignment",
        "different_first_page",
    ])?;
    let mut header_footer = context.document.header_footer().clone();
    let mut changed = false;
    for (text_name, alignment_name, slot) in [
        ("header", "header_alignment", &mut header_footer.header),
        ("footer", "footer_alignment", &mut header_footer.footer),
    ] {
        let old_alignment = slot.as_ref().map(|text| text.alignment);
        let alignment = match args.str(alignment_name)? {
            Some("justify") | None => None,
            Some(written) => Some(alignment(written)?),
        };
        match args.str(text_name)? {
            Some(template) => {
                let alignment = alignment.or(old_alignment).unwrap_or(Alignment::Center);
                *slot = Some(PageText::from_template(template, alignment));
                changed = true;
            }
            None => {
                if let (Some(alignment), Some(text)) = (alignment, slot.as_mut()) {
                    text.alignment = alignment;
                    changed = true;
                }
            }
        }
    }
    if let Some(first) = args.bool("different_first_page")? {
        header_footer.different_first_page = first;
        changed = true;
    }
    if !changed {
        return Err(ToolError::new(
            "Nothing to change: give header, footer, an alignment or different_first_page.",
        ));
    }
    Ok(PreparedEdit::new(move |tx| {
        tx.set_header_footer(header_footer)?;
        Ok(super::header_footer_info(tx.doc().header_footer()))
    }))
}
