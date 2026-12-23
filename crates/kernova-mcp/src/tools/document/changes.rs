//! Tracked changes: reading them, accepting and rejecting them, and turning
//! them on.
//!
//! The other tools see the document as its tracked changes leave it: what
//! was taken out is not there to be read or named. What is done while
//! changes are tracked is tracked too, under the name [`AGENT`].

use super::read::paragraph_info;
use super::styles::text_info;
use super::text::char_offset;
use super::*;
use kernova_document::{
    IMAGE_CHAR, ListRef, Moment, ParagraphFormat, Position, RunProps, Shown, Stamp, TableRow,
    TrackedChange, TrackedKind, View,
};
use serde_json::Map;
use std::cmp::Ordering;

/// Whose name what an agent writes and changes has.
const AGENT: &str = "AI 助手";

/// The most of a change's text that is told.
const MOST: usize = 200;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[
    Tool {
        name: "get_changes",
        title: "Read tracked changes",
        description: "Lists the document's tracked changes in the order of the text: what was inserted, deleted, moved or formatted, by whom and when, and which are still to be accepted or rejected. Every other tool shows and edits the text as it is with all of them accepted, so deleted text is only seen here. Something moved has two ends, moved_away and moved_here, each with the id of the other: accepting or rejecting one does both. Rows of a table put in or taken out have table_rows. Each has an id for resolve_changes, which holds until the text it is on changes. Also tells whether changes are being tracked now.",
        properties: || {
            json!({
                "author": { "type": "string", "description": "List only the changes of the person with this name." },
                "from": { "type": "integer", "minimum": 0, "description": "How many of them to skip, to go on where a long list was cut. Defaults to 0." },
            })
        },
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(get_changes),
    },
    Tool {
        name: "resolve_changes",
        title: "Accept or reject tracked changes",
        description: "Accepts tracked changes, so the text stays as it is with them, or rejects them, so it is as it was before. Say which with exactly one of `ids`, `author` and `all`. Which changes to keep is the user's decision: do this only when they ask for it.",
        properties: || {
            json!({
                "accept": { "type": "boolean", "description": "true to accept them, false to reject them." },
                "ids": ids("Ids of changes from get_changes, such as \"b12:4:deleted\"."),
                "author": { "type": "string", "description": "All the changes of the person with this name." },
                "all": { "type": "boolean", "description": "true for every change in the document." },
            })
        },
        required: &["accept"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(resolve_changes),
    },
    Tool {
        name: "track_changes",
        title: "Turn change tracking on or off",
        description: "While changes are tracked, whatever anyone changes is marked with their name and can be accepted or rejected later. Turn it on when the user wants to review your edits. Turn it off only when they ask.",
        properties: || json!({ "on": { "type": "boolean", "description": "Whether to track changes from now on." } }),
        required: &["on"],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(track_changes),
    },
];

/// Signs what an agent does, with the time by the clock here.
pub(crate) fn agent_now() -> Stamp {
    let now = jiff::ZonedDateTime::now();
    let offset = now.offset().seconds() / 60;
    let now = Moment::new(now.timestamp().as_second(), offset as i16);
    Stamp::new(AGENT, now)
}

/// The same without a time, for an edit that is only tried out: made twice,
/// it does the same.
pub(super) fn agent() -> Stamp {
    Stamp {
        author: AGENT.into(),
        at: None,
    }
}

// ----- Places in the text as it is with the changes ----------------------------

/// A paragraph as its tracked changes leave it: the parts it is made of,
/// which are several where the marks between them were taken out.
struct Parts(Vec<(BlockId, usize, Shown)>);

impl Parts {
    fn of(doc: &Document, id: BlockId) -> Self {
        let story = doc.story_of(id).and_then(|story| doc.story(story));
        let blocks = story.unwrap_or_default();
        let at = blocks.iter().position(|block| block.id == id);
        let mut first = at.unwrap_or(0);
        while first > 0 && doc.runs_on(blocks[first - 1].id, View::Final) {
            first -= 1;
        }
        let mut parts = Vec::new();
        let mut start = 0;
        for block in &blocks[first..] {
            let Some(paragraph) = block.as_paragraph() else {
                break;
            };
            let shown = paragraph.shown(View::Final);
            let len = shown.paragraph.len();
            parts.push((block.id, start, shown));
            start += len;
            if !doc.runs_on(block.id, View::Final) {
                break;
            }
        }
        Parts(parts)
    }

    /// Where text of it is in the document, without what was taken out in
    /// between.
    fn pieces(&self, range: Bytes<usize>) -> Vec<Range> {
        let mut pieces = Vec::new();
        for (block, start, shown) in &self.0 {
            let len = shown.paragraph.len();
            let (from, to) = (range.start.max(*start), range.end.min(start + len));
            if from < to {
                let own = shown.pieces_of(from - start..to - start);
                let at = |offset| Position::new(*block, offset);
                pieces.extend(
                    own.into_iter()
                        .map(|own| Range::new(at(own.start), at(own.end))),
                );
            }
        }
        pieces
    }

    /// The place right after a character of it, or at its start.
    fn after(&self, offset: usize) -> Option<Position> {
        let is_in = |(_, start, _): &&(BlockId, usize, Shown)| *start < offset;
        let (block, start, shown) = self.0.iter().rfind(is_in).or(self.0.first())?;
        Some(Position::new(*block, shown.offset_of(offset - start)))
    }

    /// How far into it a place in the document is.
    fn offset_of(&self, at: Position) -> Option<usize> {
        let (_, start, shown) = self.0.iter().find(|(block, ..)| *block == at.block)?;
        Some(start + shown.shown_offset(at.offset))
    }
}

/// Where the text `range` of a paragraph is in the document that `tx` is
/// changing, in pieces if some was taken out in between.
pub(super) fn pieces(doc: &Document, id: BlockId, range: Bytes<usize>) -> Vec<Range> {
    let at = |offset| Position::new(id, offset);
    match doc.paragraph(id).is_some_and(Paragraph::has_tracked) {
        true => Parts::of(doc, id).pieces(range),
        false => vec![Range::new(at(range.start), at(range.end))],
    }
}

/// The same from the start of the first of them to the end of the last.
pub(super) fn whole(doc: &Document, id: BlockId, range: Bytes<usize>) -> Range {
    let pieces = pieces(doc, id, range.clone());
    match (pieces.first(), pieces.last()) {
        (Some(first), Some(last)) => Range::new(first.start, last.end),
        _ => Range::collapsed(after(doc, id, range.start)),
    }
}

/// The place in the document right after a character of a paragraph.
pub(super) fn after(doc: &Document, id: BlockId, offset: usize) -> Position {
    let tracked = doc.paragraph(id).is_some_and(Paragraph::has_tracked);
    let place = tracked.then(|| Parts::of(doc, id).after(offset));
    place.flatten().unwrap_or(Position::new(id, offset))
}

/// The document as its tracked changes leave it, if it has any, with the
/// selection in that.
pub(super) fn settled(doc: &Document, selection: &Range) -> Option<(Document, Range)> {
    if !doc.has_tracked_changes() {
        return None;
    }
    let shown = doc.shown(View::Final);
    let place = |at: Position| {
        let parts = Parts::of(doc, at.block);
        let block = parts.0.iter().map(|(block, ..)| *block);
        let block = block
            .into_iter()
            .find(|block| shown.block(*block).is_some())?;
        Some(Position::new(block, parts.offset_of(at)?))
    };
    // Where nothing is left of a paragraph, the start of the document will
    // do.
    let selection = match (place(selection.start), place(selection.end)) {
        (Some(start), Some(end)) => Range::new(start, end),
        (Some(at), None) | (None, Some(at)) => Range::collapsed(at),
        (None, None) => Range::collapsed(shown.start()),
    };
    Some((shown, selection))
}

// ----- The tools ---------------------------------------------------------------

fn kind_name(kind: TrackedKind) -> &'static str {
    match kind {
        TrackedKind::Inserted => "inserted",
        TrackedKind::Deleted => "deleted",
        TrackedKind::MovedAway => "moved_away",
        TrackedKind::MovedHere => "moved_here",
        TrackedKind::Formatted => "formatted",
        TrackedKind::ParagraphFormatted => "paragraph_formatted",
    }
}

fn change_id(change: &TrackedChange) -> String {
    let start = change.range.start;
    format!(
        "{}:{}:{}",
        start.block,
        start.offset,
        kind_name(change.kind)
    )
}

/// The most changes told at once.
const MOST_LISTED: usize = 200;

fn get_changes(args: &Args, open: &OpenDocument) -> Result<Value, ToolError> {
    let doc = open.whole;
    let author = args.str("author")?.map(str::trim);
    let from = args.integer("from", 0, u64::MAX)?.unwrap_or(0) as usize;
    let all = doc.tracked_changes();
    let changes = all.iter();
    let changes: Vec<&TrackedChange> = changes
        .filter(|change| author.is_none_or(|author| change.by.author.name() == author))
        .collect();
    let listed = changes.iter().skip(from).take(MOST_LISTED);
    let listed: Vec<Value> = listed.map(|change| describe(doc, &all, change)).collect();
    let mut answer = json!({
        "tracking": doc.settings().track_changes,
        "total": changes.len(),
        "changes": listed,
    });
    if from + MOST_LISTED < changes.len() {
        answer["next"] = json!(from + MOST_LISTED);
    }
    Ok(answer)
}

/// How many rows of a table a change put in or took out, if that is all it
/// did, and whether they are all of the table.
pub fn rows_of_change(doc: &Document, change: &TrackedChange) -> Option<(usize, bool)> {
    let cell = |at: Position| doc.paragraph(at.block)?.cell;
    let (first, last) = (cell(change.range.start)?, cell(change.range.end)?);
    let table = doc
        .table(first.table)
        .filter(|_| first.table == last.table)?;
    let rows = table.row_index(first.row)?..=table.row_index(last.row)?;
    let is_by = |row: &TableRow| {
        let edit = match change.kind {
            TrackedKind::Inserted => row.inserted(),
            TrackedKind::Deleted => row.deleted(),
            _ => None,
        };
        edit.is_some_and(|edit| edit.by.author == change.by.author)
    };
    let count = table.rows.get(rows)?.iter().map(is_by);
    let count = count
        .map(|is_by| is_by.then_some(1))
        .sum::<Option<usize>>()?;
    Some((count, count == table.rows.len()))
}

fn describe(doc: &Document, all: &[TrackedChange], change: &TrackedChange) -> Value {
    let start = change.range.start;
    let mut told = Map::new();
    told.insert("id".into(), json!(change_id(change)));
    told.insert("kind".into(), json!(kind_name(change.kind)));
    told.insert("author".into(), json!(change.by.author.name()));
    if let Some(at) = change.by.at {
        told.insert("time".into(), json!(at.to_string()));
    }
    // As the other tools name it.
    let parts = Parts::of(doc, start.block);
    let paragraph = parts.0.first().map_or(start.block, |(block, ..)| *block);
    told.insert("paragraph".into(), json!(paragraph.to_string()));
    let shown: String = parts.0.iter().map(|part| part.2.paragraph.text()).collect();
    let offset = parts
        .offset_of(start)
        .map(|offset| char_offset(&shown, offset));
    told.insert("offset".into(), json!(offset));
    let texts = doc.copy_fragment(change.range).unwrap_or_default();
    let texts: Vec<String> = texts.iter().map(Paragraph::text).collect();
    let text = texts.join("\n").replace(IMAGE_CHAR, "[image]");
    let text = match text.char_indices().nth(MOST) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    };
    let rows = rows_of_change(doc, change);
    if let Some((rows, _)) = rows {
        told.insert("table_rows".into(), json!(rows));
    }
    let is_of_other = |other: &&TrackedChange| {
        change.moved.is_some() && other.moved == change.moved && other.kind != change.kind
    };
    if let Some(other) = all.iter().find(is_of_other) {
        told.insert("other_end".into(), json!(change_id(other)));
    }
    let is_mark = rows.is_none() && change.kind != TrackedKind::ParagraphFormatted;
    if is_mark && text.trim_matches('\n').is_empty() {
        told.insert("paragraph_mark".into(), json!(true));
    } else {
        told.insert("text".into(), json!(text));
    }
    let formats = match change.kind {
        TrackedKind::Formatted => text_formats(doc, start),
        TrackedKind::ParagraphFormatted => paragraph_formats(doc, start.block),
        _ => None,
    };
    if let Some((was, now)) = formats {
        told.insert("was".into(), Value::Object(was));
        told.insert("now".into(), Value::Object(now));
    }
    Value::Object(told)
}

type Formats = (Map<String, Value>, Map<String, Value>);

/// What of two ways to format something is not the same. What one does not
/// say is null there.
fn differences(mut was: Map<String, Value>, mut now: Map<String, Value>) -> Formats {
    let same: Vec<String> = (was.iter())
        .filter(|(name, value)| now.get(*name) == Some(value))
        .map(|(name, _)| name.clone())
        .collect();
    for name in same {
        was.remove(&name);
        now.remove(&name);
    }
    for name in now.keys() {
        was.entry(name.clone()).or_insert(Value::Null);
    }
    for name in was.keys() {
        now.entry(name.clone()).or_insert(Value::Null);
    }
    (was, now)
}

/// How the text at a place was formatted, and how it is.
fn text_formats(doc: &Document, at: Position) -> Option<Formats> {
    let mut start = 0;
    let run = doc.paragraph(at.block)?.runs.iter().find(|run| {
        start += run.text.len();
        at.offset < start
    })?;
    let info = |props: &RunProps| {
        let mut info = text_info(props);
        if let Some(style) = &props.style {
            info.insert("style".into(), json!(style.as_str()));
        }
        info
    };
    let was = run.props.formatted()?;
    Some(differences(info(&was.props), info(&run.props)))
}

fn paragraph_formats(doc: &Document, id: BlockId) -> Option<Formats> {
    let paragraph = doc.paragraph(id)?;
    let info = |format: &ParagraphFormat| {
        let width = character_width(doc, paragraph);
        let mut info = paragraph_info(&format.props, width);
        info.insert("style".into(), json!(format.style.as_str()));
        if let Some(ListRef { list, level }) = format.list {
            let kind = doc.list(list).map(|list| list.kind);
            let kind = match kind {
                Some(kernova_document::ListKind::Ordered) => "numbered",
                _ => "bullet",
            };
            info.insert("list".into(), json!(kind));
            info.insert("list_level".into(), json!(level));
        }
        info
    };
    let was = &paragraph.formatted()?.format;
    Some(differences(
        info(was),
        info(&ParagraphFormat::of(paragraph)),
    ))
}

fn resolve_changes(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.whole;
    let accept = args
        .bool("accept")?
        .ok_or_else(|| ToolError::new("`accept` is required."))?;
    let (ids, author) = (args.str_list("ids")?, args.str("author")?.map(str::trim));
    let all = args.bool("all")?.unwrap_or(false);
    let given = [ids.is_some(), author.is_some(), all];
    if given.iter().filter(|given| **given).count() != 1 {
        return Err(ToolError::new(
            "Say which changes with one of `ids`, `author` and `all`.",
        ));
    }
    let mut changes = doc.tracked_changes();
    if let Some(ids) = ids {
        let known: Vec<String> = changes.iter().map(change_id).collect();
        for id in &ids {
            if !known.iter().any(|known| known == id.trim()) {
                return Err(ToolError::new(format!(
                    "There is no tracked change {id}. The document may have changed: call get_changes for the current ones."
                )));
            }
        }
        changes.retain(|change| ids.iter().any(|id| id.trim() == change_id(change)));
    }
    if let Some(author) = author {
        let names: Vec<String> = changes
            .iter()
            .map(|c| c.by.author.name().to_owned())
            .collect();
        changes.retain(|change| change.by.author.name() == author);
        if changes.is_empty() {
            let mut names = names;
            names.sort();
            names.dedup();
            return Err(ToolError::new(format!(
                "{author} has no tracked changes. Those there are by: {}.",
                names.join(", ")
            )));
        }
    }
    if changes.is_empty() {
        return Err(ToolError::new("The document has no tracked changes."));
    }
    // From the last, so that those before stay where they are.
    changes.sort_by(|a, b| {
        let order = doc.compare(b.range.start, a.range.start);
        order.unwrap_or(Ordering::Equal)
    });
    Ok(PreparedEdit::new(move |tx| {
        let count = changes.len();
        if all {
            match accept {
                true => tx.accept_all()?,
                false => tx.reject_all()?,
            }
        } else {
            for change in changes {
                let Some(change) = left_of(tx.doc(), change) else {
                    continue;
                };
                match accept {
                    true => tx.accept(&change)?,
                    false => tx.reject(&change)?,
                }
            }
        }
        let left = tx.doc().tracked_changes().len();
        let done = if accept { "accepted" } else { "rejected" };
        Ok(json!({ done: count, "left": left }))
    }))
}

/// What is left of a change once others on the same text were accepted or
/// rejected.
fn left_of(doc: &Document, change: TrackedChange) -> Option<TrackedChange> {
    let within = |at: Position| {
        let len = doc.paragraph(at.block)?.len();
        Some(Position::new(at.block, at.offset.min(len)))
    };
    let range = Range::new(within(change.range.start)?, within(change.range.end)?);
    Some(TrackedChange { range, ..change })
}

fn track_changes(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let on = args
        .bool("on")?
        .ok_or_else(|| ToolError::new("`on` is required."))?;
    let was = open.whole.settings().track_changes;
    Ok(PreparedEdit::new(move |tx| {
        if was != on {
            tx.update_settings(|settings| settings.track_changes = on)?;
        }
        Ok(json!({ "tracking": on }))
    }))
}
