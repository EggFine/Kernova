//! Text on slides: setting it, replacing it and how it looks.

use super::measure::placed;
use super::*;
use kernova_document::find_in_text;
use kernova_slides::{
    Alignment, Bullet, MAX_FONT_SIZE, MAX_LEVEL, MIN_FONT_SIZE, NUMBER_SCHEMES, RunFormat, Spacing,
    Table, TextBody, TextParagraph, TextRun, VerticalAlign, VerticalAnchor,
};
use std::ops::{Range, RangeInclusive};

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Presentation>] = &[
    Tool {
        name: "set_slide_text",
        title: "Set a shape's text",
        description: "Replaces all the text of a placeholder, text box or other shape. New paragraphs look like the old ones of their level, so a formatted title or list keeps its look. For a change within the text use replace_in_slides, which keeps mixed formatting; for a table, set_slide_table_cells. Tells if the text is likely too long for the shape.",
        properties: || {
            json!({
                "shape": id("Id of the shape, such as \"sh2\"."),
                "paragraphs": paragraphs_input("All the shape's text, or [] to empty it."),
            })
        },
        required: &["shape", "paragraphs"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(set_slide_text),
    },
    Tool {
        name: "replace_in_slides",
        title: "Replace text in slides",
        description: "Replaces exact text, keeping the formatting of the text it replaces, in shapes, tables and speaker notes. The text must occur exactly once in the shape, slide or presentation searched, unless `all` is true.",
        properties: || {
            json!({
                "find": { "type": "string", "description": "The exact text to replace, within one paragraph." },
                "replace": { "type": "string", "description": "The new text. Empty to delete." },
                "slide": id("Id of the one slide to work on. Omit for the whole presentation."),
                "shape": id("Id of the one shape to work on."),
                "all": { "type": "boolean", "description": "Replace every occurrence instead of requiring exactly one. Defaults to false." },
                "case_sensitive": { "type": "boolean", "description": "Match upper and lower case exactly. Defaults to true." },
            })
        },
        required: &["find", "replace"],
        hints: Hints::EDIT,
        reach: Reach::OpenFile,
        run: Run::Edit(replace_in_slides),
    },
    Tool {
        name: "format_slide_text",
        title: "Format text on slides",
        description: "Changes the characters of shapes' text: font, size, color, bold and so on, of all their text or only of `text` within it. In a table, `rows` and `columns` pick cells. Set only the properties to change.",
        properties: || {
            json!({
                "shapes": ids("Ids of the shapes."),
                "text": { "type": "string", "description": "Format only this exact text, which must occur once in the shapes unless `all` is true." },
                "all": { "type": "boolean", "description": "Format every occurrence of `text`. Defaults to false." },
                "rows": span_input("In a table: the first and last row, from 0, such as [0, 0] for the heading row."),
                "columns": span_input("In a table: the first and last column, from 0."),
                "bold": { "type": "boolean" },
                "italic": { "type": "boolean" },
                "underline": { "type": "boolean" },
                "strikethrough": { "type": "boolean" },
                "vertical_align": { "type": "string", "enum": ["superscript", "subscript", "baseline"] },
                "font_size": { "type": "number", "description": "In points, or 0 for the size the slide's layout gives." },
                "color": { "type": "string", "description": "Text color as \"#RRGGBB\", or \"\" for the layout's." },
                "font": { "type": "string", "description": "Font of Latin letters and digits, or \"\" for the layout's. For a Chinese font, give both." },
                "font_east_asian": { "type": "string", "description": "Font of Chinese, Japanese and Korean characters, such as \"微软雅黑\", or \"\" for the layout's." },
                "link": { "type": "string", "description": "Make the text a link to this full address, such as \"https://example.com\", or \"\" to take the link off." },
            })
        },
        required: &["shapes"],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(format_slide_text),
    },
    Tool {
        name: "format_slide_paragraphs",
        title: "Format paragraphs on slides",
        description: "Changes the paragraphs of shapes' text: alignment, bullets and numbers, level and spacing; and where the text sits in its shape. In a table, `rows` and `columns` pick cells. Set only the properties to change.",
        properties: || {
            json!({
                "shapes": ids("Ids of the shapes."),
                "paragraphs": {
                    "type": "array",
                    "items": { "type": "integer", "minimum": 0 },
                    "minItems": 1,
                    "description": "Only these paragraphs of each shape, counted from 0. Omit for all.",
                },
                "rows": span_input("In a table: the first and last row, from 0."),
                "columns": span_input("In a table: the first and last column, from 0."),
                "alignment": { "type": "string", "enum": ["left", "center", "right", "justify", "default"], "description": "\"default\" is the layout's." },
                "bullet": { "type": "string", "description": BULLETS },
                "start_number": { "type": "integer", "minimum": 1, "maximum": kernova_slides::MAX_NUMBER_START, "description": "The first number of a numbered list. Defaults to 1." },
                "level": { "type": "integer", "minimum": 0, "maximum": MAX_LEVEL, "description": "Outline level, 0 the outermost." },
                "line_spacing": { "type": "number", "minimum": 0, "maximum": 10, "description": "A multiple of single spacing, or 0 for the layout's." },
                "exact_line_spacing_pt": { "type": "number", "minimum": 1, "maximum": 1584, "description": "In place of line_spacing: each line exactly this tall, in points." },
                "space_before_pt": { "type": "number", "minimum": 0, "maximum": 1584 },
                "space_after_pt": { "type": "number", "minimum": 0, "maximum": 1584 },
                "vertical_position": { "type": "string", "enum": ["top", "middle", "bottom", "default"], "description": "Where the text sits between the top and bottom of its shape or cell." },
                "wrap": { "type": "boolean", "description": "Whether lines wrap at the shape's width." },
            })
        },
        required: &["shapes"],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(format_slide_paragraphs),
    },
];

/// What `bullet` may be, for an agent.
const BULLETS: &str = "\"bullet\" for •, \"numbered\" for 1. 2. 3., \"none\", \"default\" for what the layout gives, a character to use as the bullet such as \"–\", or a numbering scheme of PowerPoint's, such as \"alphaLcPeriod\", \"romanUcPeriod\", \"circleNumDbPlain\" or \"ea1ChsPeriod\" (一.).";

const ALIGNMENTS: &[(&str, Alignment)] = &[
    ("left", Alignment::Left),
    ("center", Alignment::Center),
    ("right", Alignment::Right),
    ("justify", Alignment::Justify),
];

/// The most paragraphs one shape is given.
const MAX_PARAGRAPHS: usize = 2_000;

// ----- Paragraphs an agent writes --------------------------------------------------

/// An argument that is a shape's text.
pub(super) fn paragraphs_input(description: &str) -> Value {
    json!({
        "type": "array",
        "items": {
            "anyOf": [
                { "type": "string" },
                {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string" },
                        "level": { "type": "integer", "minimum": 0, "maximum": MAX_LEVEL, "description": "Outline level, 0 the outermost." },
                        "bullet": { "type": "string", "description": BULLETS },
                        "alignment": { "type": "string", "enum": ["left", "center", "right", "justify"] },
                    },
                    "required": ["text"],
                    "additionalProperties": false,
                },
            ],
        },
        "description": format!("{description} Each paragraph is its text, or an object that also gives its level, bullet or alignment. Content placeholders bring bullets of their own, so write none in the text. \"\\n\" breaks a line within a paragraph."),
    })
}

/// A paragraph as an agent writes it.
#[derive(Clone, Debug, Default)]
pub(super) struct Written {
    text: String,
    level: u8,
    /// `None` leaves the bullet as it is there; `Some(None)` is the
    /// layout's.
    bullet: Option<Option<Bullet>>,
    alignment: Option<Alignment>,
}

impl Written {
    /// A paragraph of plain text.
    pub fn plain(text: &str) -> Self {
        Written {
            text: text.to_owned(),
            ..Written::default()
        }
    }
}

/// The paragraphs of the argument `name`.
pub(super) fn paragraphs_of(args: &Args, name: &str) -> Result<Option<Vec<Written>>, ToolError> {
    let Some(value) = args.get(name) else {
        return Ok(None);
    };
    let items = value.as_array().ok_or_else(|| {
        ToolError::new(format!(
            "`{name}` must be an array of paragraphs, each a string or an object with `text`."
        ))
    })?;
    if items.len() > MAX_PARAGRAPHS {
        return Err(ToolError::new(format!(
            "`{name}` has {} paragraphs; a shape takes at most {MAX_PARAGRAPHS}.",
            items.len()
        )));
    }
    let mut length = 0;
    let written = items
        .iter()
        .map(|item| {
            let written = match item {
                Value::String(text) => Written::plain(text),
                Value::Object(_) => {
                    let entry =
                        Args::inside(name, item, &["text", "level", "bullet", "alignment"])?;
                    Written {
                        text: entry.required_str("text")?.to_owned(),
                        level: entry
                            .integer("level", 0, u64::from(MAX_LEVEL))?
                            .unwrap_or(0) as u8,
                        bullet: entry.str("bullet")?.map(|b| bullet(b, 1)).transpose()?,
                        alignment: entry.choice("alignment", ALIGNMENTS)?,
                    }
                }
                _ => {
                    return Err(ToolError::new(format!(
                        "Each of `{name}` must be a string, or an object with `text`."
                    )));
                }
            };
            length += written.text.len();
            Ok(written)
        })
        .collect::<Result<Vec<_>, _>>()?;
    check_length(length)?;
    Ok(Some(written))
}

pub(super) fn check_length(length: usize) -> Result<(), ToolError> {
    if length > MAX_TEXT {
        return Err(ToolError::new(format!(
            "That is too much text for slides; one call sets at most {MAX_TEXT} bytes of it."
        )));
    }
    Ok(())
}

/// The bullet an agent wrote; `None` is the layout's.
fn bullet(written: &str, start: u32) -> Result<Option<Bullet>, ToolError> {
    Ok(Some(match written {
        "default" => return Ok(None),
        "none" => Bullet::None,
        "bullet" => Bullet::dot(),
        "numbered" => Bullet::Numbered {
            scheme: "arabicPeriod".into(),
            start,
        },
        scheme if NUMBER_SCHEMES.contains(&scheme) => Bullet::Numbered {
            scheme: scheme.to_owned(),
            start,
        },
        // A word such as "dash" is a guess at a name, not a bullet.
        char if (1..=4).contains(&char.chars().count())
            && !char.contains(|c: char| c.is_control() || c.is_whitespace())
            && !(char.len() > 1 && char.bytes().all(|b| b.is_ascii_alphabetic())) =>
        {
            Bullet::Char {
                char: char.to_owned(),
                font: None,
            }
        }
        other => {
            return Err(ToolError::new(format!(
                "{other:?} is not a bullet. Use \"bullet\", \"numbered\", \"none\", \"default\", a character such as \"–\", or a numbering scheme such as {}.",
                NUMBER_SCHEMES[..12].join(", ")
            )));
        }
    }))
}

/// A bullet as an agent writes it.
pub(super) fn bullet_word(bullet: &Bullet) -> String {
    match bullet {
        Bullet::None => "none".to_owned(),
        Bullet::Char { char, .. } if char == "•" => "bullet".to_owned(),
        Bullet::Char { char, .. } => char.clone(),
        Bullet::Numbered { scheme, .. } if scheme == "arabicPeriod" => "numbered".to_owned(),
        Bullet::Numbered { scheme, .. } => scheme.clone(),
    }
}

/// How the first text in a shape looks: white on a dark fill, as in the
/// window, unless the slide's layout or a text box says otherwise.
pub(super) fn first_format(shape: &Shape) -> RunFormat {
    let dark = geometry(shape)
        .filter(|geometry| shape.placeholder.is_none() && !geometry.text_box)
        .and_then(|geometry| geometry.fill)
        .is_some_and(|fill| {
            0.299 * f32::from(fill.r) + 0.587 * f32::from(fill.g) + 0.114 * f32::from(fill.b)
                < 150.0
        });
    RunFormat {
        color: dark.then(|| Color::rgb(0xFF, 0xFF, 0xFF)),
        ..RunFormat::default()
    }
}

/// The paragraphs an agent wrote, looking as `old` did: each like the old
/// one in its place if that is of the same level, else like the first of
/// its level. Where there was no text, it gets the format `first`.
pub(super) fn paragraphs_like(
    written: &[Written],
    old: &TextBody,
    first: &RunFormat,
) -> Vec<TextParagraph> {
    written
        .iter()
        .enumerate()
        .map(|(index, new)| {
            let same = |paragraph: &&TextParagraph| paragraph.level == new.level;
            let like = old
                .paragraphs
                .get(index)
                .filter(same)
                .or_else(|| old.paragraphs.iter().find(same))
                .or_else(|| old.paragraphs.first());
            let mut paragraph = like.cloned().unwrap_or_default();
            let format = std::mem::take(&mut paragraph.runs)
                .into_iter()
                .next()
                .map(|run| RunFormat {
                    // What one link said is not what the new text links to.
                    link: None,
                    ..run.format
                })
                .unwrap_or_else(|| first.clone());
            paragraph.level = new.level;
            if let Some(bullet) = &new.bullet {
                paragraph.bullet.clone_from(bullet);
            }
            if let Some(alignment) = new.alignment {
                paragraph.alignment = Some(alignment);
            }
            if !new.text.is_empty() {
                paragraph.runs.push(TextRun::with_format(&new.text, format));
            }
            paragraph
        })
        .collect()
}

/// A shape that holds text in one place: refused for a table, a picture
/// and a line.
fn text_shape<'a>(
    presentation: &'a Presentation,
    written: &str,
) -> Result<(&'a Shape, &'a TextBody), ToolError> {
    let shape = shape_with(presentation, written)?;
    match &shape.kind {
        ShapeKind::Table(_) => Err(ToolError::new(format!(
            "{} is a table. Set its cells with set_slide_table_cells.",
            shape.id
        ))),
        ShapeKind::Picture(_) => Err(ToolError::new(format!(
            "{} is a picture, which holds no text. Add a text box with add_slide_shape.",
            shape.id
        ))),
        ShapeKind::Geometry(geometry) if is_line(&geometry.preset) => Err(ToolError::new(format!(
            "{} is a line, which holds no text. Add a text box with add_slide_shape.",
            shape.id
        ))),
        ShapeKind::Geometry(geometry) => Ok((shape, &geometry.text)),
    }
}

fn set_slide_text(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let (shape, old) = text_shape(open.content, args.required_str("shape")?)?;
    let written = paragraphs_of(args, "paragraphs")?
        .ok_or_else(|| ToolError::new("`paragraphs` is required: the shape's new text."))?;
    let first = first_format(shape);
    let paragraphs = if written.is_empty() {
        paragraphs_like(&[Written::default()], old, &first)
    } else {
        paragraphs_like(&written, old, &first)
    };
    let id = shape.id;
    plan(
        open,
        move |tx| tx.set_paragraphs(id, paragraphs.clone()),
        |after| placed(after, id),
    )
}

// ----- Finding text ----------------------------------------------------------------

/// Where on a slide some text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Spot {
    /// A paragraph of a shape's text.
    Shape {
        shape: ShapeId,
        paragraph: usize,
    },
    /// A paragraph of a table's cell.
    Cell {
        shape: ShapeId,
        row: usize,
        column: usize,
        paragraph: usize,
    },
    Notes,
}

/// The matches in one paragraph, by their bytes.
type Matches = (Spot, Vec<Range<usize>>);

/// Goes through the text a slide shows, and its notes last.
pub(super) fn texts(slide: &Slide) -> Vec<(Spot, String)> {
    let mut texts = Vec::new();
    for shape in &slide.shapes {
        match &shape.kind {
            ShapeKind::Geometry(geometry) => {
                for (paragraph, text) in geometry.text.paragraphs.iter().enumerate() {
                    let spot = Spot::Shape {
                        shape: shape.id,
                        paragraph,
                    };
                    texts.push((spot, text.text()));
                }
            }
            ShapeKind::Table(table) => {
                let covered = table.covered();
                for (row, cells) in table.rows.iter().enumerate() {
                    for (column, cell) in cells.cells.iter().enumerate() {
                        if covered[row][column] {
                            continue;
                        }
                        for (paragraph, text) in cell.text.paragraphs.iter().enumerate() {
                            let spot = Spot::Cell {
                                shape: shape.id,
                                row,
                                column,
                                paragraph,
                            };
                            texts.push((spot, text.text()));
                        }
                    }
                }
            }
            ShapeKind::Picture(_) => {}
        }
    }
    if !slide.notes.is_empty() {
        texts.push((Spot::Notes, slide.notes.clone()));
    }
    texts
}

/// The paragraph at a place in a shape.
fn paragraph_at(shape: &Shape, spot: Spot) -> Option<&TextParagraph> {
    match (spot, &shape.kind) {
        (Spot::Shape { paragraph, .. }, ShapeKind::Geometry(geometry)) => {
            geometry.text.paragraphs.get(paragraph)
        }
        (
            Spot::Cell {
                row,
                column,
                paragraph,
                ..
            },
            ShapeKind::Table(table),
        ) => table.cell(row, column)?.text.paragraphs.get(paragraph),
        _ => None,
    }
}

/// The paragraph at a place in a shape, to change it.
fn paragraph_at_mut(shape: &mut Shape, spot: Spot) -> Option<&mut TextParagraph> {
    match (spot, &mut shape.kind) {
        (Spot::Shape { paragraph, .. }, ShapeKind::Geometry(geometry)) => {
            geometry.text.paragraphs.get_mut(paragraph)
        }
        (
            Spot::Cell {
                row,
                column,
                paragraph,
                ..
            },
            ShapeKind::Table(table),
        ) => table
            .rows
            .get_mut(row)?
            .cells
            .get_mut(column)?
            .text
            .paragraphs
            .get_mut(paragraph),
        _ => None,
    }
}

/// Splits a paragraph's runs so that one starts at byte `offset`, and gives
/// its index. A field, such as the slide's number, is never split: the
/// index is of the run after it if `past_field`, else of the field.
fn split_runs(paragraph: &mut TextParagraph, offset: usize, past_field: bool) -> usize {
    let mut start = 0;
    for index in 0..paragraph.runs.len() {
        let run = &mut paragraph.runs[index];
        let end = start + run.text.len();
        if offset <= start {
            return index;
        }
        if offset < end {
            if run.field.is_some() {
                return if past_field { index + 1 } else { index };
            }
            let mut tail = run.clone();
            tail.text = run.text.split_off(offset - start);
            paragraph.runs.insert(index + 1, tail);
            return index + 1;
        }
        start = end;
    }
    paragraph.runs.len()
}

/// Whether part of `range` is in a field, whose text PowerPoint writes.
fn in_field(paragraph: &TextParagraph, range: &Range<usize>) -> bool {
    let mut start = 0;
    paragraph.runs.iter().any(|run| {
        let end = start + run.text.len();
        let touches = run.field.is_some() && range.start < end && range.end > start;
        start = end;
        touches
    })
}

/// Puts `with` in place of a part of a paragraph, in the formatting of the
/// first character it replaces.
fn replace_part(paragraph: &mut TextParagraph, range: &Range<usize>, with: &str) {
    let first = split_runs(paragraph, range.start, false);
    let last = split_runs(paragraph, range.end, true).max(first);
    let format = paragraph
        .runs
        .get(first)
        .map(|run| run.format.clone())
        .unwrap_or_default();
    let new = (!with.is_empty()).then(|| TextRun::with_format(with, format));
    paragraph.runs.splice(first..last, new);
}

/// The refusal of text that is not there once.
fn not_once(find: &str, count: usize, place: &str, spots: &[String]) -> ToolError {
    if count == 0 {
        return ToolError::new(format!(
            "The text {find:?} is not in {place}. It must match exactly, within one paragraph; use find_in_slides to find it."
        ));
    }
    ToolError::new(format!(
        "The text {find:?} occurs {count} times in {place} (in {}). Give more of the text around it so it is unique, narrow down where to look, or set `all` to true.",
        spots.join(", ")
    ))
}

fn replace_in_slides(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let find = args.required_str("find")?;
    if find.is_empty() {
        return Err(ToolError::new("The text to find must not be empty."));
    }
    let with = args.required_str("replace")?.replace("\r\n", "\n");
    let all = args.bool("all")?.unwrap_or(false);
    let case_sensitive = args.bool("case_sensitive")?.unwrap_or(true);
    let on = args
        .str("slide")?
        .map(|written| slide_with(presentation, written))
        .transpose()?;
    let within = args
        .str("shape")?
        .map(|written| shape_with(presentation, written))
        .transpose()?;
    if let (Some(slide), Some(shape)) = (on, within)
        && slide.shape(shape.id).is_none()
    {
        return Err(ToolError::new(format!(
            "{} is not on slide {}. Give one of them.",
            shape.id, slide.id
        )));
    }
    let place = match (within, on) {
        (Some(shape), _) => shape.id.to_string(),
        (None, Some(slide)) => format!("slide {}", slide.id),
        (None, None) => "the presentation".to_owned(),
    };
    // What changes in each shape, and in each slide's notes, so that each is
    // changed once however many matches it has.
    let mut in_shapes: Vec<(ShapeId, Vec<Matches>)> = Vec::new();
    let mut in_notes: Vec<(SlideId, String)> = Vec::new();
    let mut spots: Vec<String> = Vec::new();
    let (mut count, mut notes, mut length) = (0, 0, 0);
    for slide in presentation.slides() {
        if on.is_some_and(|on| on.id != slide.id) {
            continue;
        }
        for (spot, text) in texts(slide) {
            let shape = match spot {
                Spot::Shape { shape, .. } | Spot::Cell { shape, .. } => slide.shape(shape),
                Spot::Notes => None,
            };
            if within.is_some_and(|within| shape.is_none_or(|shape| shape.id != within.id)) {
                continue;
            }
            let mut ranges = find_in_text(&text, find, case_sensitive);
            if let Some(paragraph) = shape.and_then(|shape| paragraph_at(shape, spot)) {
                ranges.retain(|range| !in_field(paragraph, range));
            }
            if ranges.is_empty() {
                continue;
            }
            count += ranges.len();
            length += ranges.len() * with.len();
            let name = match shape {
                Some(shape) => shape.id.to_string(),
                None => format!("the notes of {}", slide.id),
            };
            if spots.len() < 20 && !spots.contains(&name) {
                spots.push(name);
            }
            match shape {
                Some(shape) => {
                    if in_shapes.last().is_none_or(|(last, _)| *last != shape.id) {
                        in_shapes.push((shape.id, Vec::new()));
                    }
                    if let Some((_, places)) = in_shapes.last_mut() {
                        places.push((spot, ranges));
                    }
                }
                None => {
                    notes += ranges.len();
                    let mut text = text;
                    // Of notes full of matches only as much is built as is
                    // allowed.
                    if length <= MAX_TEXT {
                        for range in ranges.into_iter().rev() {
                            text.replace_range(range, &with);
                        }
                    }
                    in_notes.push((slide.id, text));
                }
            }
        }
    }
    if count == 0 || (count > 1 && !all) {
        return Err(not_once(find, count, &place, &spots));
    }
    check_length(length)?;
    let shapes: Vec<ShapeId> = in_shapes.iter().map(|(shape, _)| *shape).collect();
    plan(
        open,
        move |tx| {
            for (shape, places) in &in_shapes {
                tx.update_shape(*shape, |shape| {
                    for (spot, ranges) in places {
                        if let Some(paragraph) = paragraph_at_mut(shape, *spot) {
                            for range in ranges.iter().rev() {
                                replace_part(paragraph, range, &with);
                            }
                        }
                    }
                })?;
            }
            in_notes
                .iter()
                .try_for_each(|(slide, text)| tx.set_notes(*slide, text))
        },
        |after| {
            let mut answer = all_placed(after, &shapes);
            answer["replaced"] = json!(count);
            answer["in_notes"] = json!(notes);
            answer
        },
    )
}

/// The most shapes an answer describes.
pub(super) const MAX_PLACED: usize = 50;

/// What an answer says of the shapes an edit changed.
pub(super) fn all_placed(presentation: &Presentation, shapes: &[ShapeId]) -> Value {
    let mut answer = json!({
        "shapes": shapes
            .iter()
            .take(MAX_PLACED)
            .map(|id| placed(presentation, *id))
            .collect::<Vec<_>>(),
    });
    if shapes.len() > MAX_PLACED {
        answer["shapes_total"] = json!(shapes.len());
    }
    answer
}

// ----- Formatting ------------------------------------------------------------------

/// Changes to characters; `None` leaves a property alone.
#[derive(Clone, Debug, Default, PartialEq)]
struct RunChange {
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    vertical_align: Option<VerticalAlign>,
    size: Option<Option<f32>>,
    color: Option<Option<Color>>,
    font: Option<Option<String>>,
    font_east_asian: Option<Option<String>>,
    link: Option<Option<String>>,
}

impl RunChange {
    fn from_args(args: &Args) -> Result<Self, ToolError> {
        let font = |name: &str| -> Result<Option<Option<String>>, ToolError> {
            let Some(font) = args.str(name)?.map(str::trim) else {
                return Ok(None);
            };
            if font.chars().count() > 100 || font.contains(char::is_control) {
                return Err(ToolError::new(format!(
                    "`{name}` must be the name of one font."
                )));
            }
            Ok(Some((!font.is_empty()).then(|| font.to_owned())))
        };
        let size = match args.number("font_size")? {
            None => None,
            Some(0.0) => Some(None),
            Some(size) if (f64::from(MIN_FONT_SIZE)..=f64::from(MAX_FONT_SIZE)).contains(&size) => {
                Some(Some(size as f32))
            }
            Some(_) => {
                return Err(ToolError::new(format!(
                    "`font_size` must be from {MIN_FONT_SIZE} to {MAX_FONT_SIZE} points, or 0 for the layout's size."
                )));
            }
        };
        let link = match args.str("link")?.map(str::trim) {
            None => None,
            Some("") => Some(None),
            Some(address) if has_scheme(address) => Some(Some(address.to_owned())),
            Some(address) => {
                return Err(ToolError::new(format!(
                    "{address:?} is not a full address; write it with its scheme, such as \"https://example.com\" or \"mailto:ada@example.com\"."
                )));
            }
        };
        Ok(RunChange {
            bold: args.bool("bold")?,
            italic: args.bool("italic")?,
            underline: args.bool("underline")?,
            strike: args.bool("strikethrough")?,
            vertical_align: args.choice(
                "vertical_align",
                &[
                    ("superscript", VerticalAlign::Superscript),
                    ("subscript", VerticalAlign::Subscript),
                    ("baseline", VerticalAlign::Baseline),
                ],
            )?,
            size,
            color: args.color("color")?,
            font: font("font")?,
            font_east_asian: font("font_east_asian")?,
            link,
        })
    }

    fn apply(&self, format: &mut RunFormat) {
        for (change, property) in [
            (self.bold, &mut format.bold),
            (self.italic, &mut format.italic),
            (self.underline, &mut format.underline),
            (self.strike, &mut format.strike),
        ] {
            if change.is_some() {
                *property = change;
            }
        }
        if let Some(align) = self.vertical_align {
            format.vertical_align = (align != VerticalAlign::Baseline).then_some(align);
        }
        if let Some(size) = self.size {
            format.size = size;
        }
        if let Some(color) = self.color {
            format.color = color;
        }
        if let Some(font) = &self.font {
            format.font.clone_from(font);
        }
        if let Some(font) = &self.font_east_asian {
            format.font_east_asian.clone_from(font);
        }
        if let Some(link) = &self.link {
            format.link.clone_from(link);
        }
    }
}

/// Whether `address` starts with a scheme, such as `https:` or `mailto:`.
fn has_scheme(address: &str) -> bool {
    address.split_once(':').is_some_and(|(scheme, rest)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            && !rest.is_empty()
    })
}

/// The cells of a table that `rows` and `columns` pick.
type Cells = (RangeInclusive<usize>, RangeInclusive<usize>);

/// The shapes a call formats, each with the cells picked if it is a table:
/// refused if a shape holds no text at all.
fn formatted(
    args: &Args,
    presentation: &Presentation,
) -> Result<Vec<(ShapeId, Option<Cells>)>, ToolError> {
    let picks = args.get("rows").is_some() || args.get("columns").is_some();
    shapes_of(args, presentation)?
        .into_iter()
        .map(|shape| match &shape.kind {
            ShapeKind::Table(table) => Ok((shape.id, Some(cells_of(args, table)?))),
            ShapeKind::Picture(_) => Err(ToolError::new(format!(
                "{} is a picture, which holds no text.",
                shape.id
            ))),
            ShapeKind::Geometry(_) if picks => Err(ToolError::new(format!(
                "`rows` and `columns` are for tables, and {} is not one.",
                shape.id
            ))),
            ShapeKind::Geometry(_) => Ok((shape.id, None)),
        })
        .collect()
}

/// The text of a shape that a call works on: its own, or that of the cells
/// picked.
fn bodies<'a>(shape: &'a mut Shape, cells: &Option<Cells>) -> Vec<&'a mut TextBody> {
    match (&mut shape.kind, cells) {
        (ShapeKind::Geometry(geometry), _) => vec![&mut geometry.text],
        (ShapeKind::Table(table), Some((rows, columns))) => picked(table, rows, columns)
            .map(|cell| &mut cell.text)
            .collect(),
        _ => Vec::new(),
    }
}

/// The cells of a table within rows and columns.
pub(super) fn picked<'a>(
    table: &'a mut Table,
    rows: &RangeInclusive<usize>,
    columns: &RangeInclusive<usize>,
) -> impl Iterator<Item = &'a mut kernova_slides::TableCell> {
    let (first, count) = (*columns.start(), columns.end() - columns.start() + 1);
    table
        .rows
        .iter_mut()
        .skip(*rows.start())
        .take(rows.end() - rows.start() + 1)
        .flat_map(move |row| row.cells.iter_mut().skip(first).take(count))
}

fn format_slide_text(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let targets = formatted(args, presentation)?;
    let change = RunChange::from_args(args)?;
    if change == RunChange::default() {
        return Err(ToolError::new(
            "Nothing to change: give bold, italic, underline, strikethrough, vertical_align, font_size, color, font, font_east_asian or link.",
        ));
    }
    let find = args.str("text")?.map(str::to_owned);
    let all = args.bool("all")?.unwrap_or(false);
    // What there is to format.
    let mut count = 0;
    let mut spots = Vec::new();
    for (id, cells) in &targets {
        let mut shape = presentation.shape(*id).cloned();
        let here: usize = shape
            .as_mut()
            .into_iter()
            .flat_map(|shape| bodies(shape, cells))
            .flat_map(|body| &body.paragraphs)
            .map(|paragraph| match &find {
                Some(find) => find_in_text(&paragraph.text(), find, true).len(),
                None => paragraph.runs.len(),
            })
            .sum();
        if here > 0 {
            count += here;
            spots.push(id.to_string());
        }
    }
    match &find {
        Some(find) if find.is_empty() => {
            return Err(ToolError::new(
                "`text` must not be empty. Omit it to format all the text.",
            ));
        }
        Some(find) if count == 0 || (count > 1 && !all) => {
            return Err(not_once(find, count, "the shapes", &spots));
        }
        None if count == 0 => {
            return Err(ToolError::new(
                "There is no text there to format. Set it first, with set_slide_text.",
            ));
        }
        _ => {}
    }
    let matches = find.is_some();
    let shapes: Vec<ShapeId> = targets.iter().map(|(id, _)| *id).collect();
    plan(
        open,
        move |tx| {
            for (id, cells) in &targets {
                tx.update_shape(*id, |shape| {
                    for body in bodies(shape, cells) {
                        for paragraph in &mut body.paragraphs {
                            let Some(find) = &find else {
                                for run in &mut paragraph.runs {
                                    change.apply(&mut run.format);
                                }
                                continue;
                            };
                            for range in find_in_text(&paragraph.text(), find, true) {
                                let first = split_runs(paragraph, range.start, false);
                                let last = split_runs(paragraph, range.end, true).max(first);
                                for run in &mut paragraph.runs[first..last] {
                                    change.apply(&mut run.format);
                                }
                            }
                        }
                    }
                })?;
            }
            Ok(())
        },
        |after| {
            let mut answer = all_placed(after, &shapes);
            if matches {
                answer["formatted"] = json!(count);
            }
            answer
        },
    )
}

/// Changes to paragraphs; `None` leaves a property alone.
#[derive(Clone, Debug, Default, PartialEq)]
struct ParagraphChange {
    alignment: Option<Option<Alignment>>,
    bullet: Option<Option<Bullet>>,
    level: Option<u8>,
    line_spacing: Option<Option<Spacing>>,
    space_before: Option<Spacing>,
    space_after: Option<Spacing>,
}

impl ParagraphChange {
    fn from_args(args: &Args) -> Result<Self, ToolError> {
        let start = args.integer(
            "start_number",
            1,
            u64::from(kernova_slides::MAX_NUMBER_START),
        )?;
        let bullet = args
            .str("bullet")?
            .map(|written| bullet(written, start.unwrap_or(1) as u32))
            .transpose()?;
        if start.is_some() && !matches!(bullet, Some(Some(Bullet::Numbered { .. }))) {
            return Err(ToolError::new(
                "`start_number` goes with a numbered `bullet`, such as \"numbered\".",
            ));
        }
        let points = |name: &str, min: f64| -> Result<Option<Spacing>, ToolError> {
            Ok(args
                .number_in(name, min, 1584.0, "points")?
                .map(|points| Spacing::Points(points as f32)))
        };
        let times = match args.number_in("line_spacing", 0.0, 10.0, "times single spacing")? {
            Some(0.0) => Some(None),
            times => times.map(|times| Some(Spacing::Lines(times as f32))),
        };
        let exact = points("exact_line_spacing_pt", 1.0)?;
        if times.is_some() && exact.is_some() {
            return Err(ToolError::new(
                "Give either `line_spacing` or `exact_line_spacing_pt`.",
            ));
        }
        let alignment = match args.str("alignment")? {
            Some("default") => Some(None),
            _ => args.choice("alignment", ALIGNMENTS)?.map(Some),
        };
        Ok(ParagraphChange {
            alignment,
            bullet,
            level: args
                .integer("level", 0, u64::from(MAX_LEVEL))?
                .map(|level| level as u8),
            line_spacing: times.or(exact.map(Some)),
            space_before: points("space_before_pt", 0.0)?,
            space_after: points("space_after_pt", 0.0)?,
        })
    }

    fn apply(&self, paragraph: &mut TextParagraph) {
        if let Some(alignment) = self.alignment {
            paragraph.alignment = alignment;
        }
        if let Some(bullet) = &self.bullet {
            paragraph.bullet.clone_from(bullet);
        }
        if let Some(level) = self.level {
            paragraph.level = level;
        }
        if let Some(spacing) = self.line_spacing {
            paragraph.line_spacing = spacing;
        }
        if self.space_before.is_some() {
            paragraph.space_before = self.space_before;
        }
        if self.space_after.is_some() {
            paragraph.space_after = self.space_after;
        }
    }
}

const ANCHORS: &[(&str, Option<VerticalAnchor>)] = &[
    ("top", Some(VerticalAnchor::Top)),
    ("middle", Some(VerticalAnchor::Middle)),
    ("bottom", Some(VerticalAnchor::Bottom)),
    ("default", None),
];

fn format_slide_paragraphs(
    args: &Args,
    open: &OpenPresentation,
) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let targets = formatted(args, presentation)?;
    let change = ParagraphChange::from_args(args)?;
    let anchor = args.choice("vertical_position", ANCHORS)?;
    let wrap = args.bool("wrap")?;
    if change == ParagraphChange::default() && anchor.is_none() && wrap.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give alignment, bullet, level, a spacing, vertical_position or wrap.",
        ));
    }
    let only = args.integer_list("paragraphs", 0, u64::from(u32::MAX))?;
    if let Some(only) = &only {
        if change == ParagraphChange::default() {
            return Err(ToolError::new(
                "`paragraphs` picks paragraphs for alignment, bullet, level or spacing; vertical_position and wrap are for the whole shape.",
            ));
        }
        for (id, cells) in &targets {
            let mut shape = presentation.shape(*id).cloned();
            let most = shape
                .as_mut()
                .into_iter()
                .flat_map(|shape| bodies(shape, cells))
                .map(|body| body.paragraphs.len())
                .max()
                .unwrap_or(0);
            if let Some(missing) = only.iter().find(|index| **index >= most as u64) {
                return Err(ToolError::new(format!(
                    "{id} has no paragraph {missing}; it has {most}, counted from 0."
                )));
            }
        }
        if only.is_empty() {
            return Err(ToolError::new(
                "`paragraphs` must list at least one index. Omit it for all paragraphs.",
            ));
        }
    }
    let shapes: Vec<ShapeId> = targets.iter().map(|(id, _)| *id).collect();
    plan(
        open,
        move |tx| {
            for (id, cells) in &targets {
                tx.update_shape(*id, |shape| {
                    for body in bodies(shape, cells) {
                        for (index, paragraph) in body.paragraphs.iter_mut().enumerate() {
                            if only
                                .as_ref()
                                .is_none_or(|only| only.contains(&(index as u64)))
                            {
                                change.apply(paragraph);
                            }
                        }
                        if let Some(anchor) = anchor {
                            body.anchor = anchor;
                        }
                        if let Some(wrap) = wrap {
                            body.wrap = wrap;
                        }
                    }
                })?;
            }
            Ok(())
        },
        |after| all_placed(after, &shapes),
    )
}

/// The formatting of characters by the names `format_slide_text` takes.
pub(super) fn run_info(format: &RunFormat) -> serde_json::Map<String, Value> {
    let mut info = serde_json::Map::new();
    for (name, value) in [
        ("bold", format.bold),
        ("italic", format.italic),
        ("underline", format.underline),
        ("strikethrough", format.strike),
    ] {
        if let Some(value) = value {
            info.insert(name.into(), json!(value));
        }
    }
    match format.vertical_align {
        Some(VerticalAlign::Superscript) => {
            info.insert("vertical_align".into(), json!("superscript"));
        }
        Some(VerticalAlign::Subscript) => {
            info.insert("vertical_align".into(), json!("subscript"));
        }
        Some(VerticalAlign::Baseline) | None => {}
    }
    if let Some(size) = format.size {
        info.insert("font_size".into(), json!(round2(size)));
    }
    if let Some(color) = format.color {
        info.insert("color".into(), json!(color));
    }
    for (name, value) in [
        ("font", &format.font),
        ("font_east_asian", &format.font_east_asian),
        ("link", &format.link),
    ] {
        if let Some(value) = value {
            info.insert(name.into(), json!(value));
        }
    }
    info
}

/// The formatting of a paragraph by the names `format_slide_paragraphs`
/// takes, but for its level and bullet.
pub(super) fn spacing_info(paragraph: &TextParagraph) -> serde_json::Map<String, Value> {
    let mut info = serde_json::Map::new();
    if let Some(alignment) = paragraph.alignment {
        let word = ALIGNMENTS
            .iter()
            .find(|(_, each)| *each == alignment)
            .map_or("left", |(word, _)| word);
        info.insert("alignment".into(), json!(word));
    }
    for (times, exact, spacing) in [
        (
            "line_spacing",
            "exact_line_spacing_pt",
            paragraph.line_spacing,
        ),
        (
            "space_before_lines",
            "space_before_pt",
            paragraph.space_before,
        ),
        ("space_after_lines", "space_after_pt", paragraph.space_after),
    ] {
        match spacing {
            Some(Spacing::Lines(lines)) => info.insert(times.into(), json!(round2(lines))),
            Some(Spacing::Points(points)) => info.insert(exact.into(), json!(round2(points))),
            None => None,
        };
    }
    info
}

/// Where text sits in its shape, by the word `format_slide_paragraphs`
/// takes.
pub(super) fn anchor_word(anchor: VerticalAnchor) -> &'static str {
    ANCHORS
        .iter()
        .find(|(_, each)| *each == Some(anchor))
        .map_or("top", |(word, _)| word)
}
