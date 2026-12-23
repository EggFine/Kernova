//! What cells hold: setting, replacing and clearing it.

use super::read::{Looking, typed_text};
use super::*;
use kernova_sheet::{CellStyle, Input, parse_input};
use serde_json::Map;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Workbook>] = &[
    Tool {
        name: "set_cells",
        title: "Set cells",
        description: "Sets a block of cells from its top left one, each as if a person typed it: \"=SUM(B2:B9)\" is a formula, \"1,200\", \"15%\" and \"2026-03-01\" are numbers that also set the cell's number format if it has none, \"'007\" is the text 007. null leaves a cell as it is and \"\" clears it; formats stay. Empty cells right under or right of a table take on its look, as in Excel: the heading's fill, the numbers' format, borders; format_cells is only for what should differ. Returns what the new formulas show, and under new_errors every formula in the workbook that now shows an error. To carry one formula down a column, set the first and use fill_cells.",
        properties: || {
            json!({
                "cell": range_input("The top left cell, such as \"A1\" or \"汇总!B2\"."),
                "rows": {
                    "type": "array",
                    "items": {
                        "type": "array",
                        "items": {
                            "anyOf": [
                                { "type": "string" },
                                { "type": "number" },
                                { "type": "boolean" },
                                { "type": "null" },
                            ],
                        },
                    },
                    "minItems": 1,
                    "description": "The rows, each an array of its cells from left to right: [[\"产品\", \"数量\"], [\"笔\", 12]].",
                },
                "sheet": sheet_input(),
            })
        },
        required: &["cell", "rows"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(set_cells),
    },
    Tool {
        name: "replace_in_cells",
        title: "Replace in cells",
        description: "Replaces text in what was typed into cells, formulas included, and types the result in again: \"100元\" with \"元\" replaced by \"\" becomes the number 100. Works on one range, one sheet or, with all_sheets, the whole workbook. Numbers are matched as typed, without their number format, so dates cannot be found this way.",
        properties: || {
            json!({
                "find": { "type": "string", "description": "The text to replace." },
                "replace": { "type": "string", "description": "The new text. Empty to delete." },
                "range": range_input("The cells to work on. Omit for all of the sheet."),
                "sheet": sheet_input(),
                "all_sheets": { "type": "boolean", "description": "Work on every sheet. Defaults to false." },
                "whole_cell": { "type": "boolean", "description": "Only cells that hold nothing but `find`. Defaults to false." },
                "case_sensitive": { "type": "boolean", "description": "Match upper and lower case exactly. Defaults to true." },
            })
        },
        required: &["find", "replace"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(replace_in_cells),
    },
    Tool {
        name: "clear_cells",
        title: "Clear cells",
        description: "Clears what cells hold, how they look, or both. The cells stay where they are; edit_rows_columns takes rows and columns out.",
        properties: || {
            json!({
                "range": range_input("The cells to clear: \"B2:D10\", whole columns \"C:C\", whole rows \"5:8\", or several ranges separated by commas."),
                "sheet": sheet_input(),
                "what": {
                    "type": "string",
                    "enum": ["contents", "formats", "all"],
                    "description": "\"contents\" (the default) keeps the formats, \"formats\" keeps the contents.",
                },
            })
        },
        required: &["range"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(clear_cells),
    },
];

/// The most cells one `set_cells` call sets.
const MAX_SET: usize = 20_000;
/// The longest text a cell holds, as in Excel.
const MAX_TEXT: usize = 32_767;

/// What a cell is set to.
#[derive(Clone, Debug)]
enum Set {
    /// Text to read as typed.
    Typed(String),
    /// A value given as such.
    Value(CellValue),
}

impl Set {
    fn put(&self, tx: &mut Tx<'_>, sheet: SheetId, at: CellRef) -> Result<(), EditError> {
        match self {
            Set::Typed(text) => tx.set_input(sheet, at, text),
            Set::Value(value) => tx.set_value(sheet, at, value.clone()),
        }
    }

    fn input(&self) -> Input {
        match self {
            Set::Typed(text) => parse_input(text),
            Set::Value(value) => Input::Value(value.clone()),
        }
    }
}

/// Text to type into `at`, refused where the workbook would refuse it.
fn check_typed(at: impl std::fmt::Display + Copy, text: &str) -> Result<(), ToolError> {
    match parse_input(text) {
        Input::Formula(_) => check_formula(at, text),
        Input::Value(CellValue::Text(text)) if text.chars().count() > MAX_TEXT => {
            Err(ToolError::new(format!(
                "The text for {at} is too long: a cell holds at most {MAX_TEXT} characters."
            )))
        }
        _ => Ok(()),
    }
}

fn set_cells(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let (sheet, start) = cell_of(args, open, "sheet", "cell")?;
    let rows = args
        .get("rows")
        .ok_or_else(|| ToolError::new("`rows` is required."))?
        .as_array()
        .ok_or_else(|| {
            ToolError::new("`rows` must be an array of rows, each an array of cells: [[\"a\", 1], [\"b\", 2]].")
        })?;
    let mut sets: Vec<(CellRef, Set)> = Vec::new();
    let mut given = 0usize;
    let mut width = 0;
    for (down, row) in rows.iter().enumerate() {
        let cells = row.as_array().ok_or_else(|| {
            ToolError::new(format!(
                "Row {} of `rows` is not an array. Give each row as an array of cells: [[\"a\", 1], [\"b\", 2]].",
                down + 1
            ))
        })?;
        given += cells.len();
        width = width.max(cells.len());
        if given > MAX_SET {
            return Err(ToolError::new(format!(
                "Set at most {MAX_SET} cells at once; make several calls for more."
            )));
        }
        for (across, cell) in cells.iter().enumerate() {
            if cell.is_null() {
                continue;
            }
            let at = start
                .offset(down as i64, across as i64)
                .ok_or_else(|| {
                    ToolError::new(format!(
                        "The rows go past the sheet's edge from {start}: a sheet has rows 1 to {MAX_ROWS} and columns A to XFD."
                    ))
                })?;
            let set = match cell {
                Value::String(text) => {
                    check_typed(at, text)?;
                    Set::Typed(text.clone())
                }
                Value::Bool(value) => Set::Value(CellValue::Bool(*value)),
                Value::Number(number) => Set::Value(CellValue::Number(
                    number
                        .as_f64()
                        .filter(|number| number.is_finite())
                        .ok_or_else(|| {
                            ToolError::new(format!("The number for {at} is too large."))
                        })?,
                )),
                _ => {
                    return Err(ToolError::new(format!(
                        "The cell for {at} must be text, a number, true, false or null."
                    )));
                }
            };
            let clears = matches!(&set, Set::Typed(text) if text.is_empty());
            if let Some(merge) = covered_by(sheet, at)
                && !clears
            {
                return Err(ToolError::new(format!(
                    "{at} is hidden under the merged cells {merge}, which show only what {} holds. Set {0}, give null for the others, or take the cells apart with merge_cells.",
                    merge.start
                )));
            }
            sets.push((at, set));
        }
    }
    if sets.is_empty() {
        return Err(ToolError::new(
            "`rows` sets no cell: give at least one that is not null.",
        ));
    }
    let id = sheet.id();
    let range = CellRange {
        start,
        end: CellRef::new(
            start.row + rows.len() as u32 - 1,
            start.col + width as u32 - 1,
        ),
    };
    let mut answer = Map::new();
    answer.insert("sheet".into(), json!(sheet.name()));
    answer.insert("range".into(), json!(range.to_string()));
    answer.insert("set".into(), json!(sets.len()));
    answer.insert(
        "replaced".into(),
        json!(sets.iter().filter(|(at, _)| is_filled(sheet, *at)).count()),
    );
    let formulas: Vec<CellRef> = sets
        .iter()
        .filter(
            |(_, set)| matches!(set, Set::Typed(text) if text.len() > 1 && text.starts_with('=')),
        )
        .map(|(at, _)| *at)
        .collect();
    let inputs = sets.iter().map(|(at, set)| (*at, set.input()));
    let looks = open.content.looks_beside(id, inputs);
    if !looks.is_empty() {
        answer.insert("formatted_as_beside".into(), json!(looks.len()));
    }
    let writes = sets.clone();
    plan(
        open,
        move |tx| {
            // Before what is typed, which brings a number format only to a
            // cell that has none.
            for (at, look) in &looks {
                tx.set_style(id, CellRange::cell(*at), look.clone())?;
            }
            writes.iter().try_for_each(|(at, set)| set.put(tx, id, *at))
        },
        |after| {
            describe_formulas(&mut answer, after, id, &formulas);
            Value::Object(answer)
        },
    )
}

/// Adds what formulas show to an answer, and which of their functions
/// Kernova does not work out.
fn describe_formulas(
    answer: &mut Map<String, Value>,
    after: &Workbook,
    sheet: SheetId,
    formulas: &[CellRef],
) {
    if formulas.is_empty() {
        return;
    }
    let results: Map<String, Value> = formulas
        .iter()
        .take(MAX_RESULTS)
        .map(|at| (at.to_string(), json!(short(&after.display(sheet, *at)))))
        .collect();
    answer.insert("results".into(), Value::Object(results));
    let mut unknown: Vec<String> = formulas
        .iter()
        .filter_map(|at| after.sheet(sheet)?.cell(*at)?.formula_text())
        .flat_map(unknown_functions)
        .collect();
    unknown.sort();
    unknown.dedup();
    if !unknown.is_empty() {
        unknown.truncate(MAX_RESULTS);
        answer.insert("unknown_functions".into(), json!(unknown));
        answer.insert(
            "known_functions".into(),
            json!(kernova_sheet::formula::FUNCTIONS.join(" ")),
        );
        answer.insert(
            "note".into(),
            json!("Kernova cannot work out unknown_functions and shows #NAME? for them. Use known_functions instead."),
        );
    }
}

fn replace_in_cells(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let workbook = open.content;
    let looking = Looking {
        query: args.required_str("find")?,
        whole_cell: args.bool("whole_cell")?.unwrap_or(false),
        case_sensitive: args.bool("case_sensitive")?.unwrap_or(true),
    };
    if looking.query.is_empty() {
        return Err(ToolError::new("The text to find must not be empty."));
    }
    let with = args.required_str("replace")?;
    let all = args.bool("all_sheets")?.unwrap_or(false);
    let has_range = args.str("range")?.is_some();
    if all && (has_range || args.str("sheet")?.is_some()) {
        return Err(ToolError::new(
            "Give either all_sheets: true, or a `sheet` or `range`.",
        ));
    }
    let (sheets, within): (Vec<&Sheet>, Option<CellRange>) = if all {
        (workbook.sheets().iter().collect(), None)
    } else if has_range {
        let (sheet, range) = range_of(args, open, "sheet", "range")?;
        (vec![sheet], Some(range))
    } else {
        (vec![sheet_of(args, open, "sheet")?], None)
    };
    let mut writes: Vec<(SheetId, CellRef, Set)> = Vec::new();
    let mut places = 0;
    let mut cells = Vec::new();
    for sheet in sheets {
        for (at, cell) in sheet.cells() {
            if within.is_some_and(|range| !range.contains(at)) || !is_filled(sheet, at) {
                continue;
            }
            let text = typed_text(cell);
            let found = looking.find(&text);
            if found.is_empty() {
                continue;
            }
            places += found.len();
            let mut new = text.clone();
            for range in found.into_iter().rev() {
                new.replace_range(range, with);
            }
            let place = address(sheet, at);
            check_typed(&place, &new)?;
            // Text that could be a number, such as '007, was made text on
            // purpose and stays so.
            let kept_as_text = matches!(&cell.content, CellContent::Value(CellValue::Text(text))
                if !matches!(parse_input(text), Input::Value(CellValue::Text(same)) if same == *text));
            let set = if kept_as_text && !new.is_empty() {
                Set::Value(CellValue::Text(new))
            } else {
                Set::Typed(new)
            };
            writes.push((sheet.id(), at, set));
            if cells.len() < MAX_RESULTS {
                cells.push(place);
            }
        }
    }
    if writes.is_empty() {
        return Err(ToolError::new(format!(
            "The text {:?} is in no cell there. It must match what was typed, not a number's format; use find_cells to look for it.",
            looking.query
        )));
    }
    check_count(writes.len() as u64)?;
    let answer = json!({ "replaced": places, "changed_cells": writes.len(), "cells": cells });
    plan(
        open,
        move |tx| {
            writes
                .iter()
                .try_for_each(|(sheet, at, set)| set.put(tx, *sheet, *at))
        },
        |_| answer,
    )
}

fn clear_cells(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    #[derive(Clone, Copy, PartialEq)]
    enum What {
        Contents,
        Formats,
        All,
    }
    let (sheet, ranges) = ranges_of(args, open)?;
    let what = args
        .choice(
            "what",
            &[
                ("contents", What::Contents),
                ("formats", What::Formats),
                ("all", What::All),
            ],
        )?
        .unwrap_or(What::Contents);
    // Only cells that hold something or have a format are there to clear.
    let ranges: Vec<CellRange> = ranges
        .into_iter()
        .filter_map(|range| used_part(open.content, sheet, range))
        .collect();
    let cells: Vec<CellRef> = sheet
        .cells()
        .map(|(at, _)| at)
        .filter(|at| ranges.iter().any(|range| range.contains(*at)))
        .collect();
    let cleared = cells
        .iter()
        .filter(|at| what == What::Formats || is_filled(sheet, **at))
        .count();
    let id = sheet.id();
    let answer = json!({
        "sheet": sheet.name(),
        "cleared": ranges.iter().map(CellRange::to_string).collect::<Vec<_>>(),
        "cells": cleared,
    });
    plan(
        open,
        move |tx| {
            if what == What::Formats {
                for at in &cells {
                    tx.update_style(id, CellRange::cell(*at), |style| {
                        *style = CellStyle::default()
                    })?;
                }
                return Ok(());
            }
            for range in &ranges {
                match what {
                    What::All => tx.clear(id, *range)?,
                    _ => tx.clear_contents(id, *range)?,
                }
            }
            Ok(())
        },
        |_| answer,
    )
}
