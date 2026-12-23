//! Reading a presentation: what it holds, its slides, a search, and what
//! the user has selected.

use super::measure::{frame_info, placed};
use super::shapes::outline_info;
use super::text::{Spot, anchor_word, bullet_word, run_info, spacing_info, texts};
use super::*;
use kernova_document::find_in_text;
use kernova_slides::{Layout, PlaceholderKind, Table, TextBody};
use serde_json::Map;
use std::cell::Cell;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Presentation>] = &[
    Tool {
        name: "get_presentation",
        title: "Get presentation overview",
        description: "Describes the presentation open in Kernova: its file name, whether it has unsaved changes, the size of its slides in centimetres, the slide the user is looking at, and every slide with its id, number, title, layout and number of shapes, whether it is hidden and whether it has speaker notes. Call this first.",
        properties: || json!({}),
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(get_presentation),
    },
    Tool {
        name: "read_slides",
        title: "Read slides",
        description: "Reads slides in order with their shapes from back to front: each shape's id, kind, name and placeholder, its place and size in centimetres, its paragraphs with their levels, a table as a grid of texts, and the slide's speaker notes. A placeholder without paragraphs is empty and does not show. A cell of a table that a merged cell covers is null. The answer's `next` is the id to continue reading from.",
        properties: || {
            json!({
                "from": id("Id of the first slide to read, such as \"s3\". Omit to start at the first."),
                "count": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_READ,
                    "description": format!("How many slides to read. Defaults to {DEFAULT_READ}."),
                },
                "shape": id("Read only this shape, whole: long texts and tables are cut otherwise."),
                "from_row": { "type": "integer", "minimum": 0, "description": "With `shape`, for a long table: the first row to read, from 0." },
                "formatting": { "type": "boolean", "description": "Also give fills, lines and the formatting of text, by the names the formatting tools take. What is left out comes from the slide's layout. Defaults to false." },
            })
        },
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(read_slides),
    },
    Tool {
        name: "find_in_slides",
        title: "Search slides",
        description: "Finds text in the shapes, tables and speaker notes of all slides, and lists where it is with the text around it.",
        properties: || {
            json!({
                "query": { "type": "string", "description": "The text to find." },
                "case_sensitive": { "type": "boolean", "description": "Match upper and lower case exactly. Defaults to false." },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_MATCHES,
                    "description": format!("The most matches to list. Defaults to {DEFAULT_MATCHES}."),
                },
            })
        },
        required: &["query"],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(find_in_slides),
    },
    Tool {
        name: "get_selected_slide",
        title: "Get the user's selected slide",
        description: "Returns the slide the user is looking at, as read_slides gives it, with the ids of the shapes they have selected on it and any text they have selected. Use it when the user speaks of \"this slide\", \"this\", \"the selection\" or \"here\".",
        properties: || json!({}),
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(get_selected_slide),
    },
];

const DEFAULT_READ: u64 = 10;
const MAX_READ: u64 = 50;
const DEFAULT_MATCHES: u64 = 50;
const MAX_MATCHES: u64 = 200;
/// The most slides `get_presentation` lists.
const MAX_SLIDES: usize = 500;
/// An answer stops after the slide that takes it past this many bytes of
/// JSON.
const MAX_ANSWER: usize = 60_000;
/// A shape's text is cut after this many characters, unless the shape is
/// read alone.
const MAX_SHAPE_CHARS: usize = 4_000;
/// All the shapes of a slide share this many.
const MAX_SLIDE_CHARS: usize = 40_000;
/// The most for the one shape that is read alone.
const MAX_ALONE_CHARS: usize = 100_000;
/// The most shapes of a slide that are given.
const MAX_SHAPES: usize = 200;
/// The most cells of a table that are given, and characters of each.
const MAX_TABLE_CELLS: usize = 300;
const MAX_ALONE_CELLS: usize = 2_000;
const MAX_CELL_CHARS: usize = 500;
/// Characters of context on each side of a search match.
const EXCERPT_CHARS: usize = 30;

/// The words agents use for layouts.
pub(super) const LAYOUTS: &[(&str, Layout)] = &[
    ("title", Layout::Title),
    ("title_and_content", Layout::TitleAndContent),
    ("section_header", Layout::SectionHeader),
    ("two_content", Layout::TwoContent),
    ("title_only", Layout::TitleOnly),
    ("blank", Layout::Blank),
];

pub(super) fn layout_word(layout: Layout) -> &'static str {
    LAYOUTS
        .iter()
        .find(|(_, each)| *each == layout)
        .map_or("blank", |(word, _)| word)
}

pub(super) fn placeholder_word(kind: PlaceholderKind) -> &'static str {
    match kind {
        PlaceholderKind::Title => "title",
        PlaceholderKind::CenterTitle => "center_title",
        PlaceholderKind::Subtitle => "subtitle",
        PlaceholderKind::Body => "body",
        PlaceholderKind::Object => "content",
        PlaceholderKind::Picture => "picture",
        PlaceholderKind::Table => "table",
        PlaceholderKind::Chart => "chart",
        PlaceholderKind::Diagram => "diagram",
        PlaceholderKind::Media => "media",
        PlaceholderKind::ClipArt => "clip_art",
        PlaceholderKind::Date => "date",
        PlaceholderKind::Footer => "footer",
        PlaceholderKind::SlideNumber => "slide_number",
        PlaceholderKind::Header => "header",
        PlaceholderKind::SlideImage => "slide_image",
    }
}

fn get_presentation(_: &Args, open: &OpenPresentation) -> Result<Value, ToolError> {
    let presentation = open.content;
    let mut answer = Map::new();
    let mode = if open.headless { "headless" } else { "window" };
    answer.insert("mode".into(), json!(mode));
    answer.insert("file".into(), json!(open.file_name));
    answer.insert("modified".into(), json!(open.modified));
    let meta = presentation.meta();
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
    let size = presentation.slide_size();
    answer.insert(
        "slide_size_cm".into(),
        json!({ "width": cm(size.width), "height": cm(size.height) }),
    );
    answer.insert(
        "shown_slide".into(),
        json!(shown_slide(open).map(|slide| slide.id.to_string())),
    );
    let slides: Vec<Value> = presentation
        .slides()
        .iter()
        .enumerate()
        .take(MAX_SLIDES)
        .map(|(index, slide)| {
            let mut entry = slide_info(slide, index);
            entry["shapes"] = json!(slide.shapes.len());
            if !slide.notes.is_empty() {
                entry["has_notes"] = json!(true);
            }
            entry
        })
        .collect();
    answer.insert("slides_total".into(), json!(presentation.slides().len()));
    answer.insert("slides".into(), Value::Array(slides));
    Ok(Value::Object(answer))
}

/// The slide the user is looking at.
fn shown_slide<'a>(open: &OpenPresentation<'a>) -> Option<&'a Slide> {
    open.selection
        .slide
        .and_then(|id| open.content.slide(id))
        .or_else(|| open.content.slides().first())
}

/// A slide's id, number, title and properties.
pub(super) fn slide_info(slide: &Slide, index: usize) -> Value {
    let mut entry = json!({
        "id": slide.id.to_string(),
        "number": index + 1,
        "title": slide.title().map(|title| excerpt(&title, 0..0, 200)),
        "layout": layout_word(slide.layout),
    });
    if slide.hidden {
        entry["hidden"] = json!(true);
    }
    if let Some(background) = &slide.background {
        entry["background"] = fill_info(background);
    }
    entry
}

/// What fills something: a colour as it is written elsewhere, or what else
/// it is.
fn fill_info(fill: &Fill) -> Value {
    match fill {
        Fill::Picture(_) => json!("picture"),
        fill => json!(fill),
    }
}

fn read_slides(args: &Args, open: &OpenPresentation) -> Result<Value, ToolError> {
    let presentation = open.content;
    let formatting = args.bool("formatting")?.unwrap_or(false);
    let from_row = args.integer("from_row", 0, u64::from(u32::MAX))?;
    if let Some(written) = args.str("shape")? {
        if args.get("from").is_some() || args.get("count").is_some() {
            return Err(ToolError::new(
                "Give either `shape`, or `from` and `count` for slides.",
            ));
        }
        let shape = shape_with(presentation, written)?;
        let from_row = from_row.unwrap_or(0) as usize;
        match &shape.kind {
            ShapeKind::Table(table) if from_row >= table.rows.len() => {
                return Err(ToolError::new(format!(
                    "`from_row` must be from 0 to {}, the table's last row.",
                    table.rows.len() - 1
                )));
            }
            ShapeKind::Table(_) => {}
            _ if from_row > 0 => {
                return Err(ToolError::new(format!("{} is not a table.", shape.id)));
            }
            _ => {}
        }
        let how = Reading {
            formatting,
            chars: MAX_ALONE_CHARS,
            cells: MAX_ALONE_CELLS,
            from_row,
            room: Cell::new(MAX_ALONE_CHARS),
        };
        let slide = presentation.slide_of(shape.id).map(|s| s.id.to_string());
        return Ok(json!({
            "slide": slide,
            "shape": describe(presentation, shape, &how),
        }));
    }
    if from_row.is_some() {
        return Err(ToolError::new(
            "`from_row` goes with `shape`, the id of a table.",
        ));
    }
    let start = match args.str("from")? {
        Some(from) => {
            let slide = slide_with(presentation, from)?;
            presentation.slide_index(slide.id).unwrap_or(0)
        }
        None => 0,
    };
    let count = args.integer("count", 1, MAX_READ)?.unwrap_or(DEFAULT_READ) as usize;
    let how = Reading {
        formatting,
        chars: MAX_SHAPE_CHARS,
        cells: MAX_TABLE_CELLS,
        from_row: 0,
        room: Cell::new(0),
    };
    let mut slides = Vec::new();
    let mut size = 0;
    let mut next = None;
    for (index, slide) in presentation.slides().iter().enumerate().skip(start) {
        if slides.len() == count || size > MAX_ANSWER {
            next = Some(slide.id.to_string());
            break;
        }
        let entry = describe_slide(presentation, slide, index, &how);
        size += entry.to_string().len();
        slides.push(entry);
    }
    Ok(json!({
        "total": presentation.slides().len(),
        "slides": slides,
        "next": next,
    }))
}

/// How much of a shape an answer gives.
struct Reading {
    formatting: bool,
    /// Characters of its text.
    chars: usize,
    /// Cells of a table.
    cells: usize,
    from_row: usize,
    /// The characters the slide's shapes have left between them.
    room: Cell<usize>,
}

impl Reading {
    /// The start of a text: at most `most` characters, and few once the
    /// slide has used up its room.
    fn cut(&self, text: &str, most: usize) -> String {
        let shown = excerpt(text, 0..0, most.min(self.room.get().max(20)));
        self.room
            .set(self.room.get().saturating_sub(shown.chars().count()));
        shown
    }
}

/// A slide with its shapes and notes.
fn describe_slide(
    presentation: &Presentation,
    slide: &Slide,
    index: usize,
    how: &Reading,
) -> Value {
    how.room.set(MAX_SLIDE_CHARS);
    let mut entry = slide_info(slide, index);
    // The title is among the shapes.
    if let Some(entry) = entry.as_object_mut() {
        entry.remove("title");
    }
    entry["shapes"] = slide
        .shapes
        .iter()
        .take(MAX_SHAPES)
        .map(|shape| describe(presentation, shape, how))
        .collect();
    if slide.shapes.len() > MAX_SHAPES {
        entry["shapes_total"] = json!(slide.shapes.len());
    }
    if !slide.notes.is_empty() {
        entry["notes"] = json!(excerpt(&slide.notes, 0..0, 2 * MAX_SHAPE_CHARS));
    }
    entry
}

/// A shape as `read_slides` gives it.
fn describe(presentation: &Presentation, shape: &Shape, how: &Reading) -> Value {
    let mut entry = Map::new();
    entry.insert("id".into(), json!(shape.id.to_string()));
    let kind = match &shape.kind {
        ShapeKind::Picture(_) => "picture",
        ShapeKind::Table(_) => "table",
        ShapeKind::Geometry(geometry) if geometry.text_box => "text_box",
        ShapeKind::Geometry(geometry) if is_line(&geometry.preset) => "line",
        ShapeKind::Geometry(_) => "shape",
    };
    entry.insert("kind".into(), json!(kind));
    if let Some(placeholder) = shape.placeholder {
        entry.insert(
            "placeholder".into(),
            json!(placeholder_word(placeholder.kind)),
        );
    }
    entry.insert("name".into(), json!(excerpt(&shape.name, 0..0, 100)));
    if let Value::Object(frame) = frame_info(&shape.frame) {
        entry.extend(frame);
    }
    match &shape.kind {
        ShapeKind::Geometry(geometry) => {
            if geometry.custom.is_some() {
                entry.insert("shape".into(), json!("freeform"));
            } else if geometry.preset != "rect" {
                entry.insert("shape".into(), json!(geometry.preset));
            }
            if how.formatting {
                if !geometry.fill.is_none() {
                    entry.insert("fill".into(), fill_info(&geometry.fill));
                }
                if let Some(outline) = &geometry.outline {
                    entry.extend(outline_info(outline));
                }
                if !geometry.adjustments.is_empty() {
                    let adjustments: Map<String, Value> = geometry
                        .adjustments
                        .iter()
                        .map(|each| (each.name.clone(), json!(each.value)))
                        .collect();
                    entry.insert("adjustments".into(), Value::Object(adjustments));
                }
            }
            if !is_line(&geometry.preset) || !geometry.text.is_empty() {
                describe_text(&mut entry, &geometry.text, how);
            }
        }
        ShapeKind::Picture(picture) => {
            entry.insert("image".into(), json!(picture.image.to_string()));
            if !picture.crop.is_none() {
                let percent = |part: f64| (part * 10_000.0).round() / 100.0;
                entry.insert(
                    "crop_percent".into(),
                    json!({
                        "left": percent(picture.crop.left),
                        "top": percent(picture.crop.top),
                        "right": percent(picture.crop.right),
                        "bottom": percent(picture.crop.bottom),
                    }),
                );
            }
        }
        ShapeKind::Table(table) => describe_table(&mut entry, table, how),
    }
    let place = placed(presentation, shape.id);
    for name in ["text_overflows", "shown_height_about_cm", "leaves_slide"] {
        if let Some(value) = place.get(name) {
            entry.insert(name.into(), value.clone());
        }
    }
    Value::Object(entry)
}

/// Adds a text's paragraphs to a shape, none if it is empty.
fn describe_text(entry: &mut Map<String, Value>, text: &TextBody, how: &Reading) {
    if how.formatting {
        if let Some(anchor) = text.anchor {
            entry.insert("vertical_position".into(), json!(anchor_word(anchor)));
        }
        if !text.wrap {
            entry.insert("wrap".into(), json!(false));
        }
    }
    let mut paragraphs = Vec::new();
    if !text.is_empty() {
        let mut room = how.chars;
        for paragraph in &text.paragraphs {
            if room == 0 {
                entry.insert("paragraphs_total".into(), json!(text.paragraphs.len()));
                entry.insert(
                    "note".into(),
                    json!("The text is cut. Read the shape alone, with `shape`, for more."),
                );
                break;
            }
            let whole = paragraph.text();
            let shown = how.cut(&whole, room);
            // An empty paragraph counts too, so that thousands of them end.
            room = room.saturating_sub(shown.chars().count().max(1));
            let mut line = Map::new();
            line.insert("text".into(), json!(shown));
            if paragraph.level > 0 {
                line.insert("level".into(), json!(paragraph.level));
            }
            if let Some(bullet) = &paragraph.bullet {
                line.insert("bullet".into(), json!(bullet_word(bullet)));
                if let kernova_slides::Bullet::Numbered { start, .. } = bullet
                    && *start != 1
                {
                    line.insert("start_number".into(), json!(start));
                }
            }
            if how.formatting {
                line.extend(spacing_info(paragraph));
                // One format for the whole paragraph is given with it, and
                // several with the text each is for.
                match &paragraph.runs[..] {
                    [] => {}
                    [only] if only.field.is_none() => line.extend(run_info(&only.format)),
                    runs => {
                        let runs: Vec<Value> = runs
                            .iter()
                            .take(MAX_RUNS)
                            .map(|run| {
                                let mut entry = run_info(&run.format);
                                entry.insert("text".into(), json!(excerpt(&run.text, 0..0, 200)));
                                if let Some(field) = &run.field {
                                    entry.insert("field".into(), json!(field));
                                }
                                Value::Object(entry)
                            })
                            .collect();
                        line.insert("runs".into(), Value::Array(runs));
                    }
                }
            }
            paragraphs.push(Value::Object(line));
        }
    }
    entry.insert("paragraphs".into(), Value::Array(paragraphs));
}

/// The most runs of one paragraph that are given with their formatting.
const MAX_RUNS: usize = 100;

/// Adds a table's cells to a shape.
fn describe_table(entry: &mut Map<String, Value>, table: &Table, how: &Reading) {
    let covered = table.covered();
    let columns = table.columns.len();
    entry.insert("table_rows".into(), json!(table.rows.len()));
    entry.insert("table_columns".into(), json!(columns));
    entry.insert("header_row".into(), json!(table.first_row));
    entry.insert("banded_rows".into(), json!(table.band_rows));
    entry.insert(
        "column_widths_cm".into(),
        json!(table.columns.iter().map(|w| cm(*w)).collect::<Vec<_>>()),
    );
    let count = (how.cells / columns).max(1);
    let mut merged = Vec::new();
    let mut fills = Vec::new();
    let rows: Vec<Value> = table
        .rows
        .iter()
        .enumerate()
        .skip(how.from_row)
        .take(count)
        .map(|(r, row)| {
            row.cells
                .iter()
                .enumerate()
                .map(|(c, cell)| {
                    if covered[r][c] {
                        return Value::Null;
                    }
                    if cell.row_span > 1 || cell.column_span > 1 {
                        merged.push(json!({
                            "row": r,
                            "column": c,
                            "row_span": cell.row_span,
                            "column_span": cell.column_span,
                        }));
                    }
                    if let Some(fill) = &cell.fill {
                        fills.push(json!({ "row": r, "column": c, "color": fill_info(fill) }));
                    }
                    json!(how.cut(&cell.text.plain_text(), MAX_CELL_CHARS))
                })
                .collect()
        })
        .collect();
    entry.insert("cells".into(), Value::Array(rows));
    if !merged.is_empty() {
        entry.insert("merged_cells".into(), Value::Array(merged));
    }
    if how.formatting {
        entry.insert(
            "row_heights_cm".into(),
            json!(
                table
                    .rows
                    .iter()
                    .skip(how.from_row)
                    .take(count)
                    .map(|row| cm(row.height))
                    .collect::<Vec<_>>()
            ),
        );
        if !fills.is_empty() {
            entry.insert("cell_fills".into(), Value::Array(fills));
        }
        if table.style.is_none() {
            entry.insert("styled".into(), json!(false));
        }
    }
    if how.from_row + count < table.rows.len() {
        entry.insert("next_row".into(), json!(how.from_row + count));
    }
}

fn find_in_slides(args: &Args, open: &OpenPresentation) -> Result<Value, ToolError> {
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
    for (index, slide) in open.content.slides().iter().enumerate() {
        for (spot, text) in texts(slide) {
            for range in find_in_text(&text, query, case_sensitive) {
                total += 1;
                if matches.len() >= limit {
                    continue;
                }
                let mut entry = json!({ "slide": slide.id.to_string(), "number": index + 1 });
                match spot {
                    Spot::Shape { shape, paragraph } => {
                        entry["shape"] = json!(shape.to_string());
                        entry["paragraph"] = json!(paragraph);
                    }
                    Spot::Cell {
                        shape, row, column, ..
                    } => {
                        entry["shape"] = json!(shape.to_string());
                        entry["row"] = json!(row);
                        entry["column"] = json!(column);
                    }
                    Spot::Notes => entry["in"] = json!("notes"),
                }
                entry["text"] = json!(excerpt(&text, range, EXCERPT_CHARS));
                matches.push(entry);
            }
        }
    }
    Ok(json!({ "total": total, "matches": matches }))
}

fn get_selected_slide(_: &Args, open: &OpenPresentation) -> Result<Value, ToolError> {
    let presentation = open.content;
    let selection = &open.selection;
    let Some(slide) = shown_slide(open) else {
        return Ok(json!({ "slide": null, "selected_shapes": [] }));
    };
    let index = presentation.slide_index(slide.id).unwrap_or(0);
    let how = Reading {
        formatting: true,
        chars: MAX_SHAPE_CHARS,
        cells: MAX_TABLE_CELLS,
        from_row: 0,
        room: Cell::new(0),
    };
    let selected: Vec<String> = selection
        .shapes
        .iter()
        .filter(|id| slide.shape(**id).is_some())
        .map(ShapeId::to_string)
        .collect();
    let mut answer = json!({
        "slide": describe_slide(presentation, slide, index, &how),
        "selected_shapes": selected,
    });
    if let Some(text) = selection.text.as_ref().filter(|text| !text.is_empty()) {
        answer["selected_text"] = json!(excerpt(text, 0..0, MAX_SHAPE_CHARS));
    }
    let chosen: Vec<String> = selection
        .slides
        .iter()
        .filter(|id| presentation.slide(**id).is_some())
        .map(SlideId::to_string)
        .collect();
    if chosen.len() > 1 {
        answer["selected_slides"] = json!(chosen);
    }
    Ok(answer)
}
