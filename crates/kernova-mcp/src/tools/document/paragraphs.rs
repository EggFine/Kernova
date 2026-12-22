//! Whole paragraphs: adding, replacing and deleting them, the text in them,
//! and their style, indents, spacing and lists.

use super::markdown::{adopt, parse};
use super::*;
use kernova_document::{
    LineSpacing, ListDef, ListKind, ListRef, MAX_LIST_LEVEL, StoryId, StyleId, StyleKind, Styles,
};
use std::collections::BTreeSet;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[
    Tool {
        name: "insert_paragraphs",
        title: "Insert paragraphs",
        description: "Inserts new paragraphs written in Markdown, which may hold tables. List items join a list of the same kind just before them. After a paragraph in a table cell, the new paragraphs go into that cell. Returns the ids of the new paragraphs.",
        properties: || {
            json!({
                "markdown": markdown_input(),
                "after": id("Id of the paragraph to insert after, a table id such as \"t1\" to insert after that table, or \"start\" to insert at the beginning. Omit to add at the end."),
            })
        },
        required: &["markdown"],
        hints: Hints::EDIT,
        reach: Reach::OpenFile,
        run: Run::Edit(insert_paragraphs),
    },
    Tool {
        name: "replace_paragraph",
        title: "Replace a paragraph",
        description: "Replaces one paragraph with content written in Markdown, which may be several paragraphs, or a table outside tables. In a table cell, the content stays in the cell. The first paragraph keeps the paragraph's id, and its alignment and spacing if its style stays the same. Fonts, colors, sizes and page numbers in the text, not expressible in Markdown, are lost; for a change inside a paragraph use replace_text, which keeps them.",
        properties: || {
            json!({
                "id": id("Id of the paragraph to replace, such as \"b12\"."),
                "markdown": markdown_input(),
            })
        },
        required: &["id", "markdown"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(replace_paragraph),
    },
    Tool {
        name: "replace_text",
        title: "Replace text",
        description: "Replaces exact text, keeping the formatting of the text it replaces. The text must occur exactly once in the paragraph given by `id`, or in the whole document without one, unless `all` is true. A \"\\n\" in `replace` is a line break inside the paragraph; use replace_paragraph to make new paragraphs.",
        properties: || {
            json!({
                "find": { "type": "string", "description": "The exact text to replace, within one paragraph." },
                "replace": { "type": "string", "description": "The new text. Empty to delete." },
                "id": id("Id of the one paragraph to search. Omit to search the whole document."),
                "all": every_occurrence(),
            })
        },
        required: &["find", "replace"],
        hints: Hints::EDIT,
        reach: Reach::OpenFile,
        run: Run::Edit(replace_text),
    },
    Tool {
        name: "delete_paragraphs",
        title: "Delete paragraphs",
        description: "Deletes whole paragraphs. A document keeps at least one paragraph. Deleting every paragraph of a table deletes the table; a table cell keeps one paragraph, so deleting all of a cell's paragraphs empties its first one.",
        properties: || json!({ "ids": ids("Ids of the paragraphs to delete.") }),
        required: &["ids"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(delete_paragraphs),
    },
    Tool {
        name: "set_paragraph_format",
        title: "Format paragraphs",
        description: "Changes the style, alignment, indents, spacing or list membership of whole paragraphs. Give only what changes. read_paragraphs shows a paragraph's own formatting under `paragraph_format`, with the same names. Indents are counted in characters of the paragraph's style, as Chinese Word counts them: a first-line indent of 2 is the usual one for Chinese body text.",
        properties: || {
            json!({
                "ids": ids("Ids of the paragraphs to change."),
                "style": {
                    "type": "string",
                    "description": "A paragraph style id from get_document, such as \"Normal\", \"Title\", \"Heading1\" to \"Heading6\", \"Quote\" or \"CodeBlock\".",
                },
                "alignment": { "type": "string", "enum": ["left", "center", "right", "justify"] },
                "list": {
                    "type": "string",
                    "enum": ["bullet", "numbered", "none"],
                    "description": "Make the paragraphs items of a bulleted or numbered list, joining such a list just before them, or take them out of their list.",
                },
                "list_level": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": kernova_document::MAX_LIST_LEVEL,
                    "description": "Nesting level of list items, from 0.",
                },
                "indent_left_chars": {
                    "type": "number",
                    "minimum": -100,
                    "maximum": 100,
                    "description": "Where the paragraph's lines start, after the first, in characters from the margin.",
                },
                "indent_right_chars": {
                    "type": "number",
                    "minimum": -100,
                    "maximum": 100,
                    "description": "How far the lines end before the right margin, in characters.",
                },
                "first_line_indent_chars": {
                    "type": "number",
                    "minimum": -100,
                    "maximum": 100,
                    "description": "How far the first line starts right of the others, in characters; negative for a hanging indent, 0 for none.",
                },
                "space_before_pt": { "type": "number", "minimum": 0, "maximum": 1584, "description": "Space above the paragraph, in points." },
                "space_after_pt": { "type": "number", "minimum": 0, "maximum": 1584, "description": "Space below the paragraph, in points." },
                "line_spacing": {
                    "type": "number",
                    "minimum": 0.25,
                    "maximum": 10,
                    "description": "Line spacing as a multiple of single spacing, such as 1, 1.5 or 2. Give at most one of line_spacing, exact_line_spacing_pt and min_line_spacing_pt.",
                },
                "exact_line_spacing_pt": { "type": "number", "minimum": 1, "maximum": 1584, "description": "Each line exactly this tall, in points (Word's 固定值)." },
                "min_line_spacing_pt": { "type": "number", "minimum": 1, "maximum": 1584, "description": "Each line at least this tall, in points (Word's 最小值)." },
                "page_break_before": { "type": "boolean", "description": "Start the paragraph on a new page." },
                "keep_with_next": { "type": "boolean", "description": "Keep the paragraph on the same page as the next one." },
                "keep_lines": { "type": "boolean", "description": "Keep the paragraph's lines on one page." },
                "widow_control": { "type": "boolean", "description": "Leave neither the paragraph's first line alone at the bottom of a page nor its last one alone at the top." },
            })
        },
        required: &["ids"],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_paragraph_format),
    },
];

fn insert_paragraphs(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let parsed = parse(args.required_str("markdown")?, doc);
    let place = insertion(doc, args.str("after")?)?;
    if place.cell.is_some() && parsed.has_table() {
        return Err(ToolError::new(NO_TABLE_IN_CELL));
    }
    let (after, cell) = (place.after, place.cell);
    let join = after.and_then(|id| doc.paragraph(id)).and_then(|p| p.list);
    Ok(PreparedEdit::new(move |tx| {
        let warnings = parsed.warnings.clone();
        let mut paragraphs = adopt(tx, parsed, join, after)?;
        if let Some(cell) = cell {
            for paragraph in &mut paragraphs {
                paragraph.cell = Some(cell);
            }
        }
        let ids = tx.insert_paragraphs(after, paragraphs)?;
        Ok(json!({ "inserted": id_strings(&ids), "warnings": warnings }))
    }))
}

fn replace_paragraph(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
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
        let mut paragraphs = adopt(tx, parsed, target.list, Some(id))?;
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
            let old = paragraph.clone();
            paragraph.runs = first.runs;
            paragraph.take_comments_of(&old);
        })?;
        let inserted = tx.insert_paragraphs(Some(id), paragraphs.collect())?;
        Ok(json!({
            "id": id.to_string(),
            "inserted": id_strings(&inserted),
            "warnings": warnings,
        }))
    }))
}

fn replace_text(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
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

fn delete_paragraphs(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let written = args
        .str_list("ids")?
        .ok_or_else(|| ToolError::new("`ids` is required."))?;
    let ids = paragraph_ids(doc, &written)?;
    let stories: BTreeSet<StoryId> = ids.iter().filter_map(|id| doc.story_of(*id)).collect();
    for story in stories {
        let mut blocks = doc.story(story).unwrap_or_default().iter();
        if blocks.all(|block| ids.contains(&block.id)) {
            return Err(ToolError::new(match story {
                StoryId::BODY => {
                    "A document keeps at least one paragraph. Leave one, or replace it with replace_paragraph."
                }
                _ => {
                    "A header or footer keeps at least one paragraph. Leave one, or take the whole away with set_header_footer and \"\"."
                }
            }));
        }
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

fn set_paragraph_format(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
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
            "Nothing to change: give `style`, `alignment`, `list`, `list_level`, an indent, spacing, line spacing, `page_break_before`, `keep_with_next`, `keep_lines` or `widow_control`.",
        ));
    }
    // A new list item continues a list of its kind just above.
    let above = doc
        .place_in_story(ids[0])
        .and_then(|(story, index)| doc.story(story)?.get(index.checked_sub(1)?)?.as_paragraph())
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
    keep_lines: Option<bool>,
    widow_control: Option<bool>,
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
            keep_lines: args.bool("keep_lines")?,
            widow_control: args.bool("widow_control")?,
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
        if let Some(keep) = self.keep_lines {
            props.keep_lines = Some(keep);
        }
        if let Some(control) = self.widow_control {
            props.widow_control = Some(control);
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
