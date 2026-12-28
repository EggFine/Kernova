//! The tools for documents.
//!
//! Paragraphs are addressed by their stable [`BlockId`], written `b12`.
//! Offsets shown to agents count characters, not bytes.

mod academic;
mod changes;
mod characters;
mod comments;
mod headers;
mod markdown;
mod page;
mod paragraphs;
pub(super) mod part;
mod pictures;
mod read;
mod styles;
mod tables;
mod tracked;

use super::Kind;
use super::args::{Args, ToolError};
use super::files::Files;
use super::registry::{self, File, Hints, Open, Reach, Run, Tool};
use super::text::{self, round2};
use kernova_document::{
    Alignment, BlockId, CellRef, Document, EditError, Origin, Paragraph, Range, TableId, Tx,
    find_in_text,
};
use serde_json::{Value, json};
use std::ops::Range as Bytes;

impl File for Document {
    const KIND: Kind = Kind::Document;

    type Selection = Range;
    type Tx<'a> = Tx<'a>;
    type EditError = EditError;

    const GROUPS: &'static [&'static [Tool<Self>]] = &[
        read::TOOLS,
        academic::TOOLS,
        paragraphs::TOOLS,
        characters::TOOLS,
        styles::TOOLS,
        tables::TOOLS,
        pictures::TOOLS,
        page::TOOLS,
        headers::TOOLS,
        comments::TOOLS,
        changes::TOOLS,
        Files::<Self>::TOOLS,
        Files::<Self>::HEADLESS,
    ];

    fn as_read(&self, selection: &Range) -> Option<(Self, Range)> {
        tracked::as_read(self, *selection)
    }

    fn make(&mut self, edit: registry::PreparedEdit<Self>) -> Result<Value, EditError> {
        Ok(self.edit(Origin::Ai, |tx| edit.apply(tx))?.0)
    }
}

pub use changes::rows_of_change;

type OpenDocument<'a> = Open<'a, Document>;
type PreparedEdit = registry::PreparedEdit<Document>;

// ----- What several tools take -----------------------------------------------------

/// An argument that is an id.
fn id(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

/// An argument that is a list of ids.
fn ids(description: &str) -> Value {
    json!({
        "type": "array",
        "items": { "type": "string" },
        "minItems": 1,
        "description": description,
    })
}

/// Adds arguments that several tools take to those of one.
fn add_properties(properties: &mut Value, more: Value) {
    if let (Value::Object(properties), Value::Object(more)) = (properties, more) {
        properties.extend(more);
    }
}

/// Text written in Markdown.
fn markdown_input() -> Value {
    json!({
        "type": "string",
        "description": "Markdown: # to ###### headings, - and 1. list items, > quotes, ``` code blocks, --- rules, **bold**, *italic*, ~~strikethrough~~, `code`, [links](url), images: ![](kernova:img3) shows a picture the document has, ![](data:image/png;base64,...) a new one, ![chart](kernova:img4) with a word in the brackets stands for something of a Word file that Kernova keeps but does not show, and GitHub tables (| a | b |, then | --- | --- |), whose first row becomes a heading row and where <br> starts a new paragraph within a cell. Each other block becomes one paragraph.",
    })
}

/// `all`, for tools that otherwise want exactly one match.
fn every_occurrence() -> Value {
    json!({
        "type": "boolean",
        "description": "Act on every occurrence instead of requiring exactly one. Defaults to false.",
    })
}

/// The byte ranges of matches, by paragraph.
type Matches = Vec<(BlockId, Vec<Bytes<usize>>)>;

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
    let paragraphs: Vec<(BlockId, &Paragraph)> = match scope {
        // One of a header or footer as well.
        Some(id) => doc.paragraph(id).map(|p| (id, p)).into_iter().collect(),
        None => doc.paragraphs().collect(),
    };
    let found: Matches = paragraphs
        .into_iter()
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

/// The paragraph with the id an agent wrote, such as `b12`.
fn paragraph_id(doc: &Document, written: &str) -> Result<BlockId, ToolError> {
    let id = written.trim().parse::<BlockId>().map_err(|_| {
        ToolError::new(format!(
            "`{written}` is not a paragraph id; ids look like \"b12\"."
        ))
    })?;
    if doc.paragraph(id).is_none() {
        return Err(ToolError::new(format!(
            "There is no paragraph {id}. The document may have changed: read it again to get current ids."
        )));
    }
    Ok(id)
}

/// The paragraphs with the ids an agent wrote, in document order and each
/// once.
fn paragraph_ids(doc: &Document, written: &[&str]) -> Result<Vec<BlockId>, ToolError> {
    let mut ids = written
        .iter()
        .map(|id| paragraph_id(doc, id))
        .collect::<Result<Vec<_>, _>>()?;
    ids.sort_by_key(|id| (doc.index_of(*id).is_none(), doc.place_in_story(*id)));
    ids.dedup();
    if ids.is_empty() {
        return Err(ToolError::new("Give at least one paragraph id."));
    }
    Ok(ids)
}

/// The table with the id an agent wrote, such as `t1`.
fn table_id(doc: &Document, written: &str) -> Result<TableId, ToolError> {
    let written = written.trim();
    let id = written
        .strip_prefix('t')
        .and_then(|number| number.parse::<u64>().ok())
        .map(TableId)
        .ok_or_else(|| {
            ToolError::new(format!(
                "`{written}` is not a table id; ids look like \"t1\"."
            ))
        })?;
    if doc.table_blocks(id).is_none() {
        return Err(ToolError::new(format!(
            "There is no table {id}. The document may have changed: call get_document for the current tables."
        )));
    }
    Ok(id)
}

/// Where new paragraphs go, from an `after` argument: after a paragraph,
/// into its cell if it is in a table; after a table, given its id; at the
/// start with "start"; or at the end without one.
struct Insertion {
    pub after: Option<BlockId>,
    pub cell: Option<CellRef>,
}

fn insertion(doc: &Document, after: Option<&str>) -> Result<Insertion, ToolError> {
    Ok(match after.map(str::trim) {
        Some("start") => Insertion {
            after: None,
            cell: None,
        },
        Some(written) if written.starts_with('t') => {
            let table = table_id(doc, written)?;
            let range = doc.table_blocks(table).expect("table_id checks it");
            Insertion {
                after: Some(doc.blocks()[range.end - 1].id),
                cell: None,
            }
        }
        Some(written) => {
            let id = paragraph_id(doc, written)?;
            Insertion {
                after: Some(id),
                cell: doc.paragraph(id).and_then(|p| p.cell),
            }
        }
        None => Insertion {
            after: doc.blocks().last().map(|block| block.id),
            cell: None,
        },
    })
}

/// The refusal of a table where one cannot go.
const NO_TABLE_IN_CELL: &str = "A table cannot go inside a table cell. To put a table after this one, give `after` its table id, such as \"t1\".";

/// Points in a centimetre.
const POINTS_PER_CM: f32 = 72.0 / 2.54;

/// A length in points as centimetres, to two decimals.
fn cm(points: f32) -> f64 {
    round2(points / POINTS_PER_CM)
}

/// One character of `paragraph` in points, the unit indents are counted in
/// as Chinese Word counts them: the font size of the paragraph's style.
fn character_width(doc: &Document, paragraph: &Paragraph) -> f32 {
    doc.effective_run_props(paragraph, &kernova_document::RunProps::default())
        .font_size
        .unwrap_or(10.5)
}

fn id_strings(ids: &[BlockId]) -> Vec<String> {
    ids.iter().map(BlockId::to_string).collect()
}

#[cfg(test)]
mod change_tests;
#[cfg(test)]
mod part_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tracked_tests;
