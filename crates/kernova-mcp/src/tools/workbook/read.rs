//! Reading a workbook: what it holds, its cells, a search, and what the
//! user has selected.

use super::format::format_info;
use super::sheets::page_info;
use super::*;
use kernova_sheet::formula::offset_text;
use kernova_sheet::{StyleId, column_name};
use serde_json::Map;
use std::collections::BTreeMap;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Workbook>] = &[
    Tool {
        name: "get_workbook",
        title: "Get workbook overview",
        description: "Describes the workbook open in Kernova: its file name, whether it has unsaved changes, the sheet the user is looking at, each sheet with the range it uses, its frozen rows and columns, merged cells, filter and page setup, and the names the workbook defines. Call this first.",
        properties: || json!({}),
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(get_workbook),
    },
    Tool {
        name: "read_cells",
        title: "Read cells",
        description: "Reads a range as rows of text, each cell as the user sees it. Rows with nothing in them are left out, and so are the empty cells at a row's end. Formulas come apart from the text: each entry of `formulas` gives a block of cells and the formula of its first one, which the others hold filled down and across. Each range in `filled_by_one_formula` shows what the formula in its first cell gives: only that cell can be changed, and the others have to stay empty. Merged cells hold their content in the first; rows and columns the user cannot see are listed as hidden. A long range comes in parts: `next` is the range to read next.",
        properties: || {
            json!({
                "range": range_input("The cells to read: \"A1:F50\", whole columns \"A:C\", whole rows \"1:3\", a cell of another sheet \"汇总!B2\", or a name the workbook defines. Omit to read all the sheet uses."),
                "sheet": sheet_input(),
                "stored": {
                    "type": "boolean",
                    "description": "Give the values the cells store rather than the text they show: numbers in full, dates as serial numbers, true and false, and null for an empty cell. Defaults to false.",
                },
                "formats": {
                    "type": "boolean",
                    "description": "Also give the cells' formatting, by the names format_cells takes. Defaults to false.",
                },
            })
        },
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(read_cells),
    },
    Tool {
        name: "find_cells",
        title: "Search cells",
        description: "Finds the cells that hold some text and lists each with its sheet, what it shows and its formula. Searches every sheet unless `sheet` or `range` is given.",
        properties: || {
            json!({
                "query": { "type": "string", "description": "The text to find." },
                "look_in": {
                    "type": "string",
                    "enum": ["shown", "formulas"],
                    "description": "\"shown\" (the default) searches what the cells show, \"formulas\" what was typed into them.",
                },
                "whole_cell": { "type": "boolean", "description": "Find only cells that hold nothing else. Defaults to false." },
                "case_sensitive": { "type": "boolean", "description": "Match upper and lower case exactly. Defaults to false." },
                "sheet": { "type": "string", "description": "Search only this sheet, given by its name or its id. Omit for all of them." },
                "range": range_input("Search only these cells."),
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_MATCHES,
                    "description": format!("The most cells to list. Defaults to {DEFAULT_MATCHES}."),
                },
            })
        },
        required: &["query"],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(find_cells),
    },
    Tool {
        name: "get_selected_cells",
        title: "Get the user's selected cells",
        description: "Returns the sheet the user is looking at, the cells they have selected there with what those show, the active cell, and the block of filled cells around it. Use it when the user speaks of \"this\", \"the selection\", \"here\" or \"this table\".",
        properties: || json!({}),
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(get_selected_cells),
    },
];

/// The most cells one answer reads.
const MAX_READ: u64 = 5_000;
/// The most columns one answer reads.
const MAX_READ_COLUMNS: u32 = 200;
/// An answer stops at the row that takes it past this many characters.
const MAX_READ_CHARS: usize = 60_000;
/// A cell's text is cut here, unless the cell is read alone.
const MAX_CELL_CHARS: usize = 1_000;
/// The most cells of a selection that are given with it.
const MAX_SELECTED: u64 = 1_000;
/// The most ranges of a selection whose cells are given.
const MAX_SELECTED_RANGES: usize = 20;
const DEFAULT_MATCHES: u64 = 50;
const MAX_MATCHES: u64 = 200;

fn get_workbook(_: &Args, open: &OpenWorkbook) -> Result<Value, ToolError> {
    let workbook = open.content;
    let mut answer = Map::new();
    let mode = if open.headless { "headless" } else { "window" };
    answer.insert("mode".into(), json!(mode));
    answer.insert("file".into(), json!(open.file_name));
    answer.insert("modified".into(), json!(open.modified));
    let meta = workbook.meta();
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
    answer.insert("shown_sheet".into(), json!(shown_sheet(open).name()));
    let sheets: Vec<Value> = workbook
        .sheets()
        .iter()
        .enumerate()
        .take(MAX_LISTED)
        .map(|(index, sheet)| describe_sheet(workbook, sheet, index))
        .collect();
    answer.insert("sheets".into(), Value::Array(sheets));
    let names: Vec<Value> = workbook
        .names()
        .take(MAX_LISTED)
        .map(|defined| {
            json!({ "name": defined.name, "refers_to": short(&format!("={}", defined.refers_to)) })
        })
        .collect();
    answer.insert("names".into(), Value::Array(names));
    for (key, count) in [
        ("sheets_total", workbook.sheets().len()),
        ("names_total", workbook.names().count()),
    ] {
        if count > MAX_LISTED {
            answer.insert(key.into(), json!(count));
        }
    }
    Ok(Value::Object(answer))
}

/// A sheet as `get_workbook` describes it: what is as in a new sheet is
/// left out.
fn describe_sheet(workbook: &Workbook, sheet: &Sheet, index: usize) -> Value {
    let props = sheet.props();
    let mut entry = Map::new();
    entry.insert("id".into(), json!(sheet.id().to_string()));
    entry.insert("name".into(), json!(sheet.name()));
    entry.insert("position".into(), json!(index + 1));
    if sheet.hidden() {
        entry.insert("hidden".into(), json!(true));
    }
    entry.insert(
        "used_range".into(),
        json!(
            workbook
                .used_range(sheet.id())
                .map(|range| range.to_string())
        ),
    );
    let formulas = sheet
        .cells()
        .filter(|(_, cell)| cell.formula_text().is_some())
        .count();
    if formulas > 0 {
        entry.insert("formulas".into(), json!(formulas));
    }
    if let Some(at) = props.frozen {
        entry.insert("frozen_rows".into(), json!(at.row));
        entry.insert("frozen_columns".into(), json!(at.col));
    }
    if !props.merges.is_empty() {
        entry.insert("merged_ranges".into(), json!(props.merges.len()));
    }
    if let Some(filter) = &props.filter {
        entry.insert(
            "filter".into(),
            json!({
                "range": filter.range.to_string(),
                "filtered_columns": filter.columns.keys().map(|col| column_name(*col)).collect::<Vec<_>>(),
                "hidden_rows": filter.hidden.len(),
            }),
        );
    }
    if let Some(color) = props.tab_color {
        entry.insert("tab_color".into(), json!(color));
    }
    if props.gridlines_hidden {
        entry.insert("gridlines".into(), json!(false));
    }
    if props.headings_hidden {
        entry.insert("headings".into(), json!(false));
    }
    if let Some(zoom) = props.zoom {
        entry.insert("zoom_percent".into(), json!(zoom));
    }
    if !props.page.is_default() {
        entry.insert("page_setup".into(), page_info(&props.page));
    }
    Value::Object(entry)
}

fn read_cells(args: &Args, open: &OpenWorkbook) -> Result<Value, ToolError> {
    let (sheet, range) = if args.str("range")?.is_some() {
        let (sheet, range) = range_of(args, open, "sheet", "range")?;
        (sheet, Some(range))
    } else {
        (sheet_of(args, open, "sheet")?, None)
    };
    let how = Reading {
        stored: args.bool("stored")?.unwrap_or(false),
        formats: args.bool("formats")?.unwrap_or(false),
        most: MAX_READ,
    };
    let used = open.content.used_range(sheet.id());
    let mut answer = json!({
        "sheet": sheet.name(),
        "used_range": used.map(|used| used.to_string()),
    });
    let asked = range.or(used);
    match asked.and_then(|range| used_part(open.content, sheet, range)) {
        Some(range) => read_block(open.content, sheet, range, &how, &mut answer),
        None => answer["rows"] = json!([]),
    }
    Ok(answer)
}

/// How [`read_block`] gives cells.
struct Reading {
    stored: bool,
    formats: bool,
    /// The most cells.
    most: u64,
}

/// Adds the cells of `range` to an answer, as many rows of them as one
/// answer takes.
fn read_block(
    workbook: &Workbook,
    sheet: &Sheet,
    range: CellRange,
    how: &Reading,
    answer: &mut Value,
) {
    let alone = range.start == range.end;
    let last_col = range.end.col.min(range.start.col + MAX_READ_COLUMNS - 1);
    let columns = u64::from(last_col - range.start.col + 1);
    let most_rows = (how.most / columns).max(1).min(u64::from(range.rows())) as u32;
    let mut end = CellRef::new(range.start.row + most_rows - 1, last_col);

    let mut chars = 0;
    let mut cut = Vec::new();
    let mut rows = Vec::new();
    for row in range.start.row..=end.row {
        let mut cells: Vec<Value> = Vec::new();
        let mut filled = 0;
        for col in range.start.col..=last_col {
            let at = CellRef::new(row, col);
            let mut value = if how.stored {
                stored_value(&workbook.value(sheet.id(), at))
            } else {
                json!(workbook.display(sheet.id(), at))
            };
            if let Value::String(text) = &mut value {
                if !alone && let Some((place, _)) = text.char_indices().nth(MAX_CELL_CHARS) {
                    text.truncate(place);
                    text.push('…');
                    cut.push(at.to_string());
                }
                chars += text.len();
            }
            cells.push(value);
            if shows(workbook, sheet, at) {
                filled = cells.len();
            }
        }
        cells.truncate(filled);
        if filled > 0 {
            rows.push(json!({ "row": row + 1, "cells": cells }));
        }
        if chars > MAX_READ_CHARS {
            end.row = row;
            break;
        }
    }
    let read = CellRange {
        start: range.start,
        end,
    };
    answer["range"] = json!(read.to_string());
    answer["columns"] = json!(
        (range.start.col..=last_col)
            .map(column_name)
            .collect::<Vec<_>>()
    );
    answer["rows"] = Value::Array(rows);
    let formulas = formulas_in(sheet, read);
    if !formulas.is_empty() {
        let mut room = MAX_READ_CHARS;
        let shown: Vec<Value> = formulas
            .iter()
            .take_while(|(_, formula)| {
                let fits = room > 0;
                room = room.saturating_sub(formula.len());
                fits
            })
            .map(|(cells, formula)| {
                json!({ "cells": cells.to_string(), "formula": format!("={formula}") })
            })
            .collect();
        if shown.len() < formulas.len() {
            answer["formulas_note"] =
                json!("There are more formulas than fit. Read fewer rows at once for the others.");
        }
        answer["formulas"] = Value::Array(shown);
    }
    let arrays: Vec<String> = workbook
        .spills(sheet.id())
        .filter(|array| array.intersects(&read))
        .take(MAX_LISTED)
        .map(|array| array.to_string())
        .collect();
    if !arrays.is_empty() {
        answer["filled_by_one_formula"] = json!(arrays);
    }
    let merged: Vec<String> = sheet
        .props()
        .merges
        .iter()
        .filter(|merge| merge.intersects(&read))
        .take(MAX_LISTED)
        .map(CellRange::to_string)
        .collect();
    if !merged.is_empty() {
        answer["merged"] = json!(merged);
    }
    let hidden_rows: Vec<u32> = (read.start.row..=read.end.row)
        .filter(|row| sheet.row_height(*row) <= 0.0)
        .collect();
    let hidden_columns: Vec<u32> = (read.start.col..=read.end.col)
        .filter(|col| sheet.column_width(*col) <= 0.0)
        .collect();
    if !hidden_rows.is_empty() {
        answer["hidden_rows"] = json!(spans(&hidden_rows, |row| (row + 1).to_string()));
    }
    if !hidden_columns.is_empty() {
        answer["hidden_columns"] = json!(spans(&hidden_columns, column_name));
    }
    if how.formats {
        answer["formats"] = formats_in(workbook, sheet, read);
    }
    if !cut.is_empty() {
        answer["cut_cells"] = json!(cut);
        answer["cut_note"] = json!("Read one of these cells alone to get all its text.");
    }
    if read.end.row < range.end.row {
        let next = CellRange {
            start: CellRef::new(read.end.row + 1, range.start.col),
            end: range.end,
        };
        answer["next"] = json!(next.to_string());
    }
    if last_col < range.end.col {
        let more = CellRange {
            start: CellRef::new(range.start.row, last_col + 1),
            end: CellRef::new(read.end.row, range.end.col),
        };
        answer["more_columns"] = json!(more.to_string());
    }
}

/// A value as JSON.
fn stored_value(value: &CellValue) -> Value {
    match value {
        CellValue::Empty => Value::Null,
        CellValue::Number(number) => json!(number),
        CellValue::Text(text) => json!(text),
        CellValue::Bool(value) => json!(value),
        CellValue::Error(error) => json!(error.as_str()),
    }
}

/// Runs of neighbouring lines, written `5:8`, or `5` for one alone.
fn spans(lines: &[u32], name: impl Fn(u32) -> String) -> Vec<String> {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for &line in lines {
        match runs.last_mut() {
            Some(run) if run.1 + 1 == line => run.1 = line,
            _ => runs.push((line, line)),
        }
    }
    runs.into_iter()
        .take(MAX_LISTED)
        .map(|(start, end)| {
            if start == end {
                name(start)
            } else {
                format!("{}:{}", name(start), name(end))
            }
        })
        .collect()
}

/// The formulas of a range, each block that was filled from one formula
/// once.
fn formulas_in(sheet: &Sheet, range: CellRange) -> Vec<(CellRange, String)> {
    let mut formulas: BTreeMap<(u32, u32), &str> = BTreeMap::new();
    for at in range.iter() {
        if let Some(text) = sheet.cell(at).and_then(|cell| cell.formula_text()) {
            formulas.insert((at.col, at.row), text);
        }
    }
    // Down each column first, then the columns side by side.
    let mut runs: Vec<(CellRange, &str)> = Vec::new();
    let mut last: Option<&str> = None;
    for ((col, row), text) in formulas {
        let at = CellRef::new(row, col);
        match runs.last_mut() {
            Some((run, _))
                if run.end.col == col
                    && run.end.row + 1 == row
                    && last.map(|last| offset_text(last, 1, 0)).as_deref() == Some(text) =>
            {
                run.end.row = row;
            }
            _ => runs.push((CellRange::cell(at), text)),
        }
        last = Some(text);
    }
    let mut blocks: Vec<(CellRange, String)> = Vec::new();
    // The formula each block has in its last column, to carry on from.
    let mut edges: Vec<&str> = Vec::new();
    for (run, text) in runs {
        let beside = blocks.iter().zip(&edges).position(|((block, _), edge)| {
            block.end.col + 1 == run.start.col
                && (block.start.row, block.end.row) == (run.start.row, run.end.row)
                && offset_text(edge, 0, 1) == text
        });
        match beside {
            Some(index) => {
                blocks[index].0.end.col = run.end.col;
                edges[index] = text;
            }
            None => {
                blocks.push((run, text.to_owned()));
                edges.push(text);
            }
        }
    }
    blocks.sort_by_key(|(block, _)| block.start);
    blocks
}

/// The formatting of a range's cells, each kind of it once with the cells
/// that have it.
fn formats_in(workbook: &Workbook, sheet: &Sheet, range: CellRange) -> Value {
    let mut cells: BTreeMap<StyleId, Vec<CellRef>> = BTreeMap::new();
    for at in range.iter() {
        if let Some(cell) = sheet.cell(at)
            && !workbook.style(cell.style).is_default()
        {
            cells.entry(cell.style).or_default().push(at);
        }
    }
    let formats: Vec<Value> = cells
        .into_iter()
        .take(MAX_LISTED)
        .map(|(style, cells)| {
            let ranges: Vec<String> = blocks(&cells).iter().map(CellRange::to_string).collect();
            let mut entry = Map::new();
            entry.insert("cells".into(), json!(ranges.join(", ")));
            entry.extend(format_info(workbook.style(style)));
            Value::Object(entry)
        })
        .collect();
    Value::Array(formats)
}

/// Cells, given row by row, as few ranges: runs along each row, joined
/// down where they line up.
fn blocks(cells: &[CellRef]) -> Vec<CellRange> {
    let mut runs: Vec<CellRange> = Vec::new();
    for &at in cells {
        match runs.last_mut() {
            Some(run) if run.end.row == at.row && run.end.col + 1 == at.col => run.end.col = at.col,
            _ => runs.push(CellRange::cell(at)),
        }
    }
    let mut joined: Vec<CellRange> = Vec::new();
    // The last block over each run of columns.
    let mut open: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for run in runs {
        let columns = (run.start.col, run.end.col);
        match open.get(&columns) {
            Some(&index) if joined[index].end.row + 1 == run.start.row => {
                joined[index].end.row = run.end.row;
            }
            _ => {
                open.insert(columns, joined.len());
                joined.push(run);
            }
        }
    }
    joined
}

fn find_cells(args: &Args, open: &OpenWorkbook) -> Result<Value, ToolError> {
    let workbook = open.content;
    let query = args.required_str("query")?;
    if query.is_empty() {
        return Err(ToolError::new("`query` must not be empty."));
    }
    let formulas = args
        .choice("look_in", &[("shown", false), ("formulas", true)])?
        .unwrap_or(false);
    let looking = Looking {
        query,
        whole_cell: args.bool("whole_cell")?.unwrap_or(false),
        case_sensitive: args.bool("case_sensitive")?.unwrap_or(false),
    };
    let limit = args
        .integer("limit", 1, MAX_MATCHES)?
        .unwrap_or(DEFAULT_MATCHES) as usize;
    let (sheets, within): (Vec<&Sheet>, Option<CellRange>) = if args.str("range")?.is_some() {
        let (sheet, range) = range_of(args, open, "sheet", "range")?;
        (vec![sheet], Some(range))
    } else if args.str("sheet")?.is_some() {
        (vec![sheet_of(args, open, "sheet")?], None)
    } else {
        (workbook.sheets().iter().collect(), None)
    };
    let mut matches = Vec::new();
    let mut total = 0;
    for sheet in sheets {
        let filled: Vec<CellRef> = if formulas {
            let cells = sheet.cells().map(|(at, _)| at);
            cells.filter(|at| is_filled(sheet, *at)).collect()
        } else {
            workbook.filled(sheet.id()).map(|(at, _)| at).collect()
        };
        for at in filled {
            if within.is_some_and(|range| !range.contains(at)) {
                continue;
            }
            let cell = sheet.cell(at);
            let shown = workbook.display(sheet.id(), at);
            let text = match cell {
                Some(cell) if formulas => typed_text(cell),
                _ => shown.clone(),
            };
            let Some(place) = looking.find(&text).into_iter().next() else {
                continue;
            };
            total += 1;
            if matches.len() >= limit {
                continue;
            }
            let mut entry = json!({ "sheet": sheet.name(), "cell": at.to_string() });
            if formulas {
                entry["typed"] = json!(excerpt(&text, place, EXCERPT_CHARS));
                entry["shows"] = json!(excerpt(&shown, 0..0, 2 * EXCERPT_CHARS));
            } else {
                entry["shows"] = json!(excerpt(&text, place, EXCERPT_CHARS));
                if let Some(formula) = cell.and_then(|cell| cell.formula_text()) {
                    entry["formula"] = json!(short(&format!("={formula}")));
                }
            }
            matches.push(entry);
        }
    }
    Ok(json!({ "total": total, "matches": matches }))
}

/// Characters of context on each side of a match.
const EXCERPT_CHARS: usize = 100;

/// What a search looks for in a cell's text.
pub(super) struct Looking<'a> {
    pub query: &'a str,
    pub whole_cell: bool,
    pub case_sensitive: bool,
}

impl Looking<'_> {
    /// Where the text holds it.
    pub fn find(&self, text: &str) -> Vec<std::ops::Range<usize>> {
        let mut found = kernova_document::find_in_text(text, self.query, self.case_sensitive);
        if self.whole_cell {
            found.retain(|range| *range == (0..text.len()));
        }
        found
    }
}

/// What was typed into a cell: a formula with its `=`, or its value, a
/// number in full.
pub(super) fn typed_text(cell: &kernova_sheet::Cell) -> String {
    match &cell.content {
        CellContent::Formula { text, .. } => format!("={text}"),
        CellContent::Value(CellValue::Number(number)) => {
            kernova_sheet::formula::ast::number_text(*number)
        }
        CellContent::Value(value) => value.display(),
    }
}

fn get_selected_cells(_: &Args, open: &OpenWorkbook) -> Result<Value, ToolError> {
    let workbook = open.content;
    let sheet = shown_sheet(open);
    let selection = &open.selection;
    let active = if selection.active.is_valid() {
        selection.active
    } else {
        CellRef::new(0, 0)
    };
    let mut ranges: Vec<CellRange> = selection
        .ranges
        .iter()
        .copied()
        .filter(CellRange::is_valid)
        .collect();
    if ranges.is_empty() {
        ranges.push(CellRange::cell(active));
    }
    let mut cell = json!({
        "cell": active.to_string(),
        "shows": excerpt(&workbook.display(sheet.id(), active), 0..0, MAX_CELL_CHARS),
    });
    if let Some(formula) = sheet.cell(active).and_then(|cell| cell.formula_text()) {
        cell["formula"] = json!(format!("={formula}"));
    }
    let mut answer = json!({
        "sheet": sheet.name(),
        "selected": ranges
            .iter()
            .take(MAX_LISTED)
            .map(CellRange::to_string)
            .collect::<Vec<_>>(),
        "active_cell": cell,
    });
    let around = data_around(workbook, sheet, active);
    if around.len() > 1 {
        answer["data_around"] = json!(around.to_string());
    }
    // What the ranges hold, the one selected last first, while there is
    // room.
    let mut room = MAX_SELECTED;
    let mut contents = Vec::new();
    for range in ranges.iter().rev().take(MAX_SELECTED_RANGES) {
        let Some(range) = used_part(workbook, sheet, *range).filter(|range| {
            workbook
                .filled(sheet.id())
                .any(|(at, _)| range.contains(at))
        }) else {
            continue;
        };
        if room == 0 {
            break;
        }
        let how = Reading {
            stored: false,
            formats: false,
            most: room,
        };
        let mut block = json!({});
        read_block(workbook, sheet, range, &how, &mut block);
        room = room.saturating_sub(range.len());
        contents.push(block);
    }
    answer["contents"] = Value::Array(contents);
    Ok(answer)
}

/// The block of filled cells around `at`, reached diagonally too, as Excel
/// takes it for the table a cell is in.
fn data_around(workbook: &Workbook, sheet: &Sheet, at: CellRef) -> CellRange {
    let mut block = CellRange::cell(at);
    let Some(used) = workbook.used_range(sheet.id()) else {
        return block;
    };
    let filled = |rows: std::ops::RangeInclusive<u32>, cols: std::ops::RangeInclusive<u32>| {
        rows.into_iter().any(|row| {
            cols.clone()
                .any(|col| shows(workbook, sheet, CellRef::new(row, col)))
        })
    };
    loop {
        let before = block;
        // As far up and down as it goes before looking to the sides, so
        // that a long table is gone through once.
        let cols = block.start.col.saturating_sub(1)..=block.end.col + 1;
        while block.end.row < used.end.row
            && filled(block.end.row + 1..=block.end.row + 1, cols.clone())
        {
            block.end.row += 1;
        }
        while block.start.row > 0 && filled(block.start.row - 1..=block.start.row - 1, cols.clone())
        {
            block.start.row -= 1;
        }
        let rows = block.start.row.saturating_sub(1)..=block.end.row + 1;
        if block.start.col > 0 && filled(rows.clone(), block.start.col - 1..=block.start.col - 1) {
            block.start.col -= 1;
        }
        if block.end.col < used.end.col && filled(rows, block.end.col + 1..=block.end.col + 1) {
            block.end.col += 1;
        }
        if block == before {
            return block;
        }
    }
}
