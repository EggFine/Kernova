//! Tools that read the document.

use super::markdown::to_markdown;
use super::text::{char_offset, excerpt};
use super::{Args, DocumentContext, ToolError, character_width, paragraph_id, round2, table_id};
use kernova_document::find_in_text;
use kernova_document::{
    BlockId, CellRef, Document, ListId, ListKind, MAX_LIST_LEVEL, Paragraph, Position, StyleKind,
};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub(crate) const DEFAULT_READ: u64 = 100;
pub(crate) const MAX_READ: u64 = 500;
pub(crate) const DEFAULT_MATCHES: u64 = 50;
pub(crate) const MAX_MATCHES: u64 = 200;
/// The most headings `get_document` lists.
const MAX_OUTLINE: usize = 300;
/// The most paragraphs `get_selection` returns in full.
const MAX_SELECTED_PARAGRAPHS: usize = 50;
/// Characters of context on each side of a search match.
const EXCERPT_CHARS: usize = 30;

pub(crate) fn get_document(args: &Args, context: &DocumentContext) -> Result<Value, ToolError> {
    args.allow(&[])?;
    let doc = context.document;
    let mut answer = Map::new();
    let mode = if context.headless {
        "headless"
    } else {
        "window"
    };
    answer.insert("mode".into(), json!(mode));
    answer.insert("file".into(), json!(context.file_name));
    answer.insert("modified".into(), json!(context.modified));
    let meta = doc.meta();
    for (key, value) in [
        ("title", &meta.title),
        ("author", &meta.author),
        ("subject", &meta.subject),
        ("keywords", &meta.keywords),
        ("description", &meta.description),
    ] {
        if let Some(value) = value {
            answer.insert(key.into(), json!(value));
        }
    }
    answer.insert("page".into(), super::page_info(doc.page()));
    if !doc.header_footer().is_empty() {
        answer.insert(
            "header_footer".into(),
            super::header_footer_info(doc.header_footer()),
        );
    }
    let paragraphs = doc.paragraphs().count();
    let characters: usize = doc
        .paragraphs()
        .map(|(_, p)| {
            p.runs
                .iter()
                .map(|run| run.text.chars().count())
                .sum::<usize>()
        })
        .sum();
    answer.insert("paragraphs".into(), json!(paragraphs));
    answer.insert("characters".into(), json!(characters));
    answer.insert("images".into(), json!(doc.referenced_images().len()));
    let tables: Vec<Value> = doc
        .tables()
        .keys()
        .filter_map(|&id| {
            let range = doc.table_blocks(id)?;
            let mut table = super::edit::table_size(doc, id);
            table["first_paragraph"] = json!(doc.blocks()[range.start].id.to_string());
            Some(table)
        })
        .collect();
    answer.insert("tables".into(), Value::Array(tables));
    let headings: Vec<Value> = doc
        .paragraphs()
        .filter_map(|(id, p)| {
            let level = doc.heading_level(p)?;
            Some(json!({ "id": id.to_string(), "level": level, "text": p.text() }))
        })
        .collect();
    if headings.len() > MAX_OUTLINE {
        answer.insert("outline_truncated".into(), json!(true));
    }
    answer.insert(
        "outline".into(),
        Value::Array(headings.into_iter().take(MAX_OUTLINE).collect()),
    );
    let styles: Vec<Value> = doc
        .styles()
        .iter()
        .filter(|style| style.kind == StyleKind::Paragraph)
        .map(|style| json!({ "id": style.id.as_str(), "name": style.name }))
        .collect();
    answer.insert("paragraph_styles".into(), Value::Array(styles));
    Ok(Value::Object(answer))
}

pub(crate) fn read_paragraphs(args: &Args, context: &DocumentContext) -> Result<Value, ToolError> {
    args.allow(&["from", "count", "format"])?;
    let doc = context.document;
    let start = match args.str("from")? {
        Some(from) => doc
            .index_of(paragraph_id(doc, from)?)
            .expect("paragraph_id checks the id"),
        None => 0,
    };
    let count = args.integer("count", 1, MAX_READ)?.unwrap_or(DEFAULT_READ) as usize;
    let markdown = match args.str("format")? {
        None | Some("text") => false,
        Some("markdown") => true,
        Some(other) => {
            return Err(ToolError::new(format!(
                "Unknown format `{other}`; use \"text\" or \"markdown\"."
            )));
        }
    };
    let numbers = item_numbers(doc);
    let blocks = &doc.blocks()[start..];
    let paragraphs: Vec<Value> = blocks
        .iter()
        .take(count)
        .filter_map(|block| {
            let paragraph = block.as_paragraph()?;
            Some(describe(doc, &numbers, block.id, paragraph, markdown))
        })
        .collect();
    let next = blocks.get(count).map(|block| block.id.to_string());
    Ok(json!({
        "total": doc.blocks().len(),
        "paragraphs": paragraphs,
        "next": next,
    }))
}

/// The formatting a paragraph has of its own, beyond its style's, by the
/// names `set_paragraph_format` takes; `None` when it has none.
fn own_format(doc: &Document, paragraph: &Paragraph) -> Option<Value> {
    let props = &paragraph.props;
    if props.is_empty() {
        return None;
    }
    let width = character_width(doc, paragraph);
    let chars = |points: f32| round2(points / width);
    let mut format = Map::new();
    if let Some(alignment) = props.alignment {
        let name = match alignment {
            kernova_document::Alignment::Left => "left",
            kernova_document::Alignment::Center => "center",
            kernova_document::Alignment::Right => "right",
            kernova_document::Alignment::Justify => "justify",
        };
        format.insert("alignment".into(), json!(name));
    }
    let lengths = [
        ("indent_left_chars", props.indent_left.map(chars)),
        ("indent_right_chars", props.indent_right.map(chars)),
        (
            "first_line_indent_chars",
            props.first_line_indent.map(chars),
        ),
        ("space_before_pt", props.space_before.map(round2)),
        ("space_after_pt", props.space_after.map(round2)),
    ];
    for (name, value) in lengths {
        if let Some(value) = value {
            format.insert(name.into(), json!(value));
        }
    }
    match props.line_spacing {
        Some(kernova_document::LineSpacing::Multiple(m)) => {
            format.insert("line_spacing".into(), json!(round2(m)));
        }
        Some(kernova_document::LineSpacing::Exact(points)) => {
            format.insert("exact_line_spacing_pt".into(), json!(round2(points)));
        }
        Some(kernova_document::LineSpacing::AtLeast(points)) => {
            format.insert("min_line_spacing_pt".into(), json!(round2(points)));
        }
        None => {}
    }
    if let Some(page_break) = props.page_break_before {
        format.insert("page_break_before".into(), json!(page_break));
    }
    if let Some(keep) = props.keep_with_next {
        format.insert("keep_with_next".into(), json!(keep));
    }
    (!format.is_empty()).then_some(Value::Object(format))
}

/// A paragraph as `read_paragraphs` and `get_selection` show it.
fn describe(
    doc: &Document,
    numbers: &HashMap<BlockId, u32>,
    id: BlockId,
    paragraph: &Paragraph,
    markdown: bool,
) -> Value {
    let mut entry = Map::new();
    entry.insert("id".into(), json!(id.to_string()));
    entry.insert("style".into(), json!(paragraph.style.as_str()));
    if let Some(format) = own_format(doc, paragraph) {
        entry.insert("paragraph_format".into(), format);
    }
    let number = numbers.get(&id).copied();
    if let Some(list) = paragraph.list {
        let mut item = Map::new();
        item.insert(
            "kind".into(),
            json!(if number.is_some() {
                "numbered"
            } else {
                "bullet"
            }),
        );
        item.insert("level".into(), json!(list.level));
        if let Some(number) = number {
            item.insert("number".into(), json!(number));
        }
        entry.insert("list".into(), Value::Object(item));
    }
    let images: Vec<Value> = paragraph
        .images()
        .map(|(_, image)| {
            json!({
                "id": image.image.to_string(),
                "width_cm": super::cm(image.width),
                "height_cm": super::cm(image.height),
            })
        })
        .collect();
    if !images.is_empty() {
        entry.insert("images".into(), Value::Array(images));
    }
    if let Some(cell) = paragraph.cell
        && let Some((row, column)) = doc.table(cell.table).and_then(|t| t.cell_index(cell))
    {
        entry.insert(
            "cell".into(),
            json!({ "table": cell.table.to_string(), "row": row, "column": column }),
        );
    }
    if markdown {
        let mut markdown = to_markdown(doc, paragraph);
        if let Some(number) = number {
            markdown = renumber(&markdown, number);
        }
        entry.insert("markdown".into(), json!(markdown));
    } else {
        entry.insert("text".into(), json!(paragraph.text()));
    }
    Value::Object(entry)
}

/// The most rows `read_table` returns at once.
pub(crate) const MAX_TABLE_ROWS: u64 = 200;

pub(crate) fn read_table(args: &Args, context: &DocumentContext) -> Result<Value, ToolError> {
    args.allow(&["table", "from_row", "rows"])?;
    let doc = context.document;
    let id = table_id(doc, args.required_str("table")?)?;
    let table = doc.table(id).expect("table_id checks it");
    let from = args
        .integer("from_row", 0, table.rows.len() as u64 - 1)?
        .unwrap_or(0) as usize;
    let count = args
        .integer("rows", 1, MAX_TABLE_ROWS)?
        .unwrap_or(MAX_TABLE_ROWS) as usize;
    let grid = table.area_grid();
    let rows: Vec<Value> = table
        .rows
        .iter()
        .enumerate()
        .skip(from)
        .take(count)
        .map(|(index, row)| {
            let cells: Vec<Value> = table
                .columns
                .iter()
                .enumerate()
                .map(|(column_index, column)| {
                    let (rows, columns) = grid.area_at(index, column_index);
                    if (rows.start, columns.start) != (index, column_index) {
                        return json!({
                            "merged_into": { "row": rows.start, "column": columns.start },
                        });
                    }
                    let blocks = doc.cell_blocks(CellRef {
                        table: id,
                        row: row.id,
                        column: column.id,
                    });
                    let text: Vec<String> = blocks
                        .iter()
                        .filter_map(|block| Some(doc.paragraph(*block)?.text()))
                        .collect();
                    let mut cell = json!({
                        "paragraphs": blocks.iter().map(BlockId::to_string).collect::<Vec<_>>(),
                        "text": text.join("\n"),
                    });
                    if rows.len() > 1 {
                        cell["row_span"] = json!(rows.len());
                    }
                    if columns.len() > 1 {
                        cell["column_span"] = json!(columns.len());
                    }
                    cell
                })
                .collect();
            json!({ "row": index, "header": row.header, "cells": cells })
        })
        .collect();
    let mut answer = super::edit::table_size(doc, id);
    answer["cells"] = Value::Array(rows);
    let next = from + count;
    if next < table.rows.len() {
        answer["next_row"] = json!(next);
    }
    Ok(answer)
}

pub(crate) fn search(args: &Args, context: &DocumentContext) -> Result<Value, ToolError> {
    args.allow(&["query", "case_sensitive", "limit"])?;
    let query = args.required_str("query")?;
    if query.is_empty() {
        return Err(ToolError::new("`query` must not be empty."));
    }
    let case_sensitive = args.bool("case_sensitive")?.unwrap_or(false);
    let limit = args
        .integer("limit", 1, MAX_MATCHES)?
        .unwrap_or(DEFAULT_MATCHES) as usize;
    let mut matches = Vec::new();
    let mut total = 0;
    for (id, paragraph) in context.document.paragraphs() {
        let text = paragraph.text();
        for range in find_in_text(&text, query, case_sensitive) {
            total += 1;
            if matches.len() < limit {
                matches.push(json!({
                    "id": id.to_string(),
                    "offset": char_offset(&text, range.start),
                    "text": excerpt(&text, range, EXCERPT_CHARS),
                }));
            }
        }
    }
    Ok(json!({ "total": total, "matches": matches }))
}

pub(crate) fn get_selection(args: &Args, context: &DocumentContext) -> Result<Value, ToolError> {
    args.allow(&[])?;
    let doc = context.document;
    let range = context.selection;
    let (start, end) = match doc.compare(range.start, range.end) {
        Some(std::cmp::Ordering::Greater) => (range.end, range.start),
        Some(_) => (range.start, range.end),
        None => (doc.start(), doc.start()),
    };
    let text = doc
        .copy_fragment(kernova_document::Range::new(start, end))
        .map(|fragment| {
            fragment
                .iter()
                .map(Paragraph::text)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let first = doc.index_of(start.block).unwrap_or(0);
    let last = doc.index_of(end.block).unwrap_or(first);
    let numbers = item_numbers(doc);
    let paragraphs: Vec<Value> = doc.blocks()[first..=last]
        .iter()
        .take(MAX_SELECTED_PARAGRAPHS)
        .filter_map(|block| {
            let paragraph = block.as_paragraph()?;
            Some(describe(doc, &numbers, block.id, paragraph, false))
        })
        .collect();
    Ok(json!({
        "empty": start == end,
        "text": text,
        "start": position(doc, start),
        "end": position(doc, end),
        "paragraphs": paragraphs,
        "paragraphs_truncated": last - first + 1 > MAX_SELECTED_PARAGRAPHS,
    }))
}

/// The number each item of a numbered list shows, counted as the editor
/// counts them: per list and level, an item resetting the levels below it,
/// and only the top level starting at the list's start number.
fn item_numbers(doc: &Document) -> HashMap<BlockId, u32> {
    const LEVELS: usize = MAX_LIST_LEVEL as usize + 1;
    let mut counts: HashMap<ListId, [u32; LEVELS]> = HashMap::new();
    let mut numbers = HashMap::new();
    for (id, paragraph) in doc.paragraphs() {
        let Some(list) = paragraph.list else {
            continue;
        };
        let Some(def) = doc.list(list.list) else {
            continue;
        };
        let level = usize::from(list.level.min(MAX_LIST_LEVEL));
        let count = counts.entry(list.list).or_insert([0; LEVELS]);
        count[level] += 1;
        for deeper in &mut count[level + 1..] {
            *deeper = 0;
        }
        if def.kind == ListKind::Ordered {
            let start = if level == 0 { def.start } else { 1 };
            numbers.insert(id, start + count[level] - 1);
        }
    }
    numbers
}

/// Markdown for one numbered item, exported on its own as item 1, with the
/// number it has in the document.
fn renumber(markdown: &str, number: u32) -> String {
    let indent = markdown.len() - markdown.trim_start().len();
    let digits = markdown[indent..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    if digits == 0 || !markdown[indent + digits..].starts_with(['.', ')']) {
        return markdown.to_owned();
    }
    format!(
        "{}{number}{}",
        &markdown[..indent],
        &markdown[indent + digits..]
    )
}

fn position(doc: &Document, at: Position) -> Value {
    let text = doc
        .paragraph(at.block)
        .map(Paragraph::text)
        .unwrap_or_default();
    json!({ "id": at.block.to_string(), "offset": char_offset(&text, at.offset) })
}
