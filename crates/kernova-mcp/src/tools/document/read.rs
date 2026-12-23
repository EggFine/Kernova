//! Reading the document: what it holds, its paragraphs, a search, and what
//! the user has selected.

use super::headers::field_name;
use super::markdown::{stands_for, to_markdown};
use super::page::sections_info;
use super::tables::table_size;
use super::text::{char_offset, excerpt};
use super::*;
use kernova_document::{Block, ListId, ListKind, MAX_LIST_LEVEL, Position, StoryId, StyleKind};
use serde_json::Map;
use std::collections::HashMap;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[
    Tool {
        name: "get_document",
        title: "Get document overview",
        description: "Describes the document open in Kernova: its file name, whether it has unsaved changes, its sections with their first and last paragraph, page setup (paper, orientation, size and margins in centimetres), headers and footers, how many paragraphs it has, the outline of its headings with their paragraph ids, its tables with their size and first paragraph, and the paragraph styles it defines, which get_styles describes. With `track_changes`, what you change is marked for the user to accept or reject. The tools show the text as it is with all such changes accepted; get_changes lists them. Call this first.",
        properties: || json!({}),
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(get_document),
    },
    Tool {
        name: "read_paragraphs",
        title: "Read paragraphs",
        description: "Reads paragraphs in document order with their ids, styles and list membership: the list's kind, the item's nesting level and, in a numbered list, its number. A picture in text is the character U+FFFC, and the paragraph lists its pictures under `images`; so is a number the document works out, such as the page number, listed under `fields`. One with comments on it lists their ids under `comments`; get_comments reads them. The paragraphs of a header or footer are read by giving the id of its first one, which get_document lists. A paragraph in a table names its `cell`: the table id, and the row and column from 0; read_table shows a table as a grid. Text is plain by default; with format \"markdown\" each paragraph is given as Markdown on its own, which shows bold, italic, links and inline code, and list items without their nesting. The answer's `next` is the id to continue reading from.",
        properties: || {
            json!({
                "from": id("Id of the first paragraph to read, such as \"b12\". Omit to start at the beginning."),
                "count": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_READ,
                    "description": format!("How many paragraphs to read. Defaults to {}.", DEFAULT_READ),
                },
                "format": {
                    "type": "string",
                    "enum": ["text", "markdown"],
                    "description": "\"text\" (the default) or \"markdown\".",
                },
            })
        },
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(read_paragraphs),
    },
    Tool {
        name: "search",
        title: "Search the document",
        description: "Finds text in the document and lists the paragraphs that contain it, each with the text around the match.",
        properties: || {
            json!({
                "query": { "type": "string", "description": "The text to find." },
                "case_sensitive": {
                    "type": "boolean",
                    "description": "Match upper and lower case exactly. Defaults to false.",
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_MATCHES,
                    "description": format!("The most matches to list. Defaults to {}.", DEFAULT_MATCHES),
                },
            })
        },
        required: &["query"],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(search),
    },
    Tool {
        name: "get_selection",
        title: "Get the user's selection",
        description: "Returns the text the user has selected in Kernova, or where the cursor is if nothing is selected, together with the whole paragraphs it touches. Use it when the user speaks of \"this\", \"the selection\" or \"here\".",
        properties: || json!({}),
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(get_selection),
    },
];

const DEFAULT_READ: u64 = 100;
const MAX_READ: u64 = 500;
const DEFAULT_MATCHES: u64 = 50;
const MAX_MATCHES: u64 = 200;
/// The most headings `get_document` lists.
const MAX_OUTLINE: usize = 300;
/// The most paragraphs `get_selection` returns in full.
const MAX_SELECTED_PARAGRAPHS: usize = 50;
/// Characters of context on each side of a search match.
const EXCERPT_CHARS: usize = 30;

fn get_document(_: &Args, open: &OpenDocument) -> Result<Value, ToolError> {
    let doc = open.content;
    let mut answer = Map::new();
    let mode = if open.headless { "headless" } else { "window" };
    answer.insert("mode".into(), json!(mode));
    answer.insert("file".into(), json!(open.file_name));
    answer.insert("modified".into(), json!(open.modified));
    if doc.settings().track_changes {
        answer.insert("track_changes".into(), json!(true));
    }
    let changes = open.whole.tracked_changes();
    if !changes.is_empty() {
        let mut authors: Vec<&str> = changes.iter().map(|c| c.by.author.name()).collect();
        authors.sort_unstable();
        authors.dedup();
        answer.insert(
            "tracked_changes".into(),
            json!({ "count": changes.len(), "authors": authors }),
        );
    }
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
    answer.insert("sections".into(), sections_info(doc));
    if doc.settings().different_even_pages {
        answer.insert("different_even_pages".into(), json!(true));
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
            let mut table = table_size(doc, id);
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

fn read_paragraphs(args: &Args, open: &OpenDocument) -> Result<Value, ToolError> {
    let doc = open.content;
    let (story, start) = match args.str("from")? {
        Some(from) => doc
            .place_in_story(paragraph_id(doc, from)?)
            .expect("paragraph_id checks the id"),
        None => (StoryId::BODY, 0),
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
    let blocks = doc.story(story).unwrap_or_default();
    let numbers = item_numbers(doc, blocks);
    let total = blocks.len();
    let blocks = &blocks[start..];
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
        "total": total,
        "paragraphs": paragraphs,
        "next": next,
    }))
}

/// The formatting a paragraph has of its own, beyond its style's, by the
/// names `set_paragraph_format` takes; `None` when it has none.
fn own_format(doc: &Document, paragraph: &Paragraph) -> Option<Value> {
    if paragraph.props.is_empty() {
        return None;
    }
    let format = paragraph_info(&paragraph.props, character_width(doc, paragraph));
    (!format.is_empty()).then_some(Value::Object(format))
}

/// Paragraph formatting by the names `set_paragraph_format` takes, indents
/// in characters of `width` points.
pub(super) fn paragraph_info(
    props: &kernova_document::ParagraphProps,
    width: f32,
) -> Map<String, Value> {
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
    if let Some(keep) = props.keep_lines {
        format.insert("keep_lines".into(), json!(keep));
    }
    if let Some(control) = props.widow_control {
        format.insert("widow_control".into(), json!(control));
    }
    format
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
            let mut described = json!({
                "id": image.image.to_string(),
                "width_cm": cm(image.width),
                "height_cm": cm(image.height),
            });
            let what = stands_for(doc, image.image);
            if !what.is_empty() {
                described["stands_for"] = json!(what);
            }
            described
        })
        .collect();
    if !images.is_empty() {
        entry.insert("images".into(), Value::Array(images));
    }
    let fields: Vec<&str> = paragraph
        .fields()
        .map(|(_, field)| field_name(field.kind))
        .collect();
    if !fields.is_empty() {
        entry.insert("fields".into(), json!(fields));
    }
    let comments = paragraph.comment_ranges().into_iter();
    let comments: Vec<String> = comments.map(|(id, _)| id.to_string()).collect();
    if !comments.is_empty() {
        entry.insert("comments".into(), json!(comments));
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

fn search(args: &Args, open: &OpenDocument) -> Result<Value, ToolError> {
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
    for (id, paragraph) in open.content.paragraphs() {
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

fn get_selection(_: &Args, open: &OpenDocument) -> Result<Value, ToolError> {
    let doc = open.content;
    let range = open.selection;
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
    let (story, first) = doc
        .place_in_story(start.block)
        .unwrap_or((StoryId::BODY, 0));
    let last = doc.place_in_story(end.block).map_or(first, |(_, at)| at);
    let blocks = doc.story(story).unwrap_or_default();
    let numbers = item_numbers(doc, blocks);
    let paragraphs: Vec<Value> = blocks[first..=last]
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
fn item_numbers(doc: &Document, blocks: &[Block]) -> HashMap<BlockId, u32> {
    const LEVELS: usize = MAX_LIST_LEVEL as usize + 1;
    let mut counts: HashMap<ListId, [u32; LEVELS]> = HashMap::new();
    let mut numbers = HashMap::new();
    for block in blocks {
        let (id, Some(paragraph)) = (block.id, block.as_paragraph()) else {
            continue;
        };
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
