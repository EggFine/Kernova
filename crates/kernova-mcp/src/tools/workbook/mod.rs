//! The tools for workbooks.
//!
//! Sheets go by the name on their tab, or by their stable [`SheetId`],
//! written `ws2`. Cells are written as the user sees them: `B2:D10`, rows
//! counted from 1 and columns by their letters.

mod cells;
mod copy;
mod data;
mod format;
mod lines;
pub mod part;
#[cfg(test)]
mod part_tests;
mod read;
mod sheets;

use super::args::{Args, ToolError};
use super::files::Files;
use super::registry::{self, File, Hints, Open, Reach, Run, Tool};
use super::text::excerpt;
use kernova_sheet::formula::ast::needs_quotes;
use kernova_sheet::{
    CellContent, CellRange, CellRef, EditError, MAX_COLS, MAX_ROWS, Origin, Sheet, SheetId, Tx,
    Value as CellValue, Workbook,
};
use serde_json::{Value, json};

impl File for Workbook {
    type Selection = WorkbookSelection;
    type Tx<'a> = Tx<'a>;
    type EditError = EditError;

    const GROUPS: &'static [&'static [Tool<Self>]] = &[
        read::TOOLS,
        cells::TOOLS,
        copy::TOOLS,
        format::TOOLS,
        lines::TOOLS,
        sheets::TOOLS,
        data::TOOLS,
        Files::<Self>::TOOLS,
    ];

    fn make(&mut self, edit: registry::PreparedEdit<Self>) -> Result<Value, EditError> {
        Ok(self.edit(Origin::Ai, |tx| edit.apply(tx))?.0)
    }
}

/// What the user has selected in a workbook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkbookSelection {
    /// The sheet shown, which tools work on when a call names none.
    pub sheet: SheetId,
    /// The ranges selected on it, the one selected last at the end.
    pub ranges: Vec<CellRange>,
    /// The cell that typing goes into.
    pub active: CellRef,
}

impl WorkbookSelection {
    /// The ranges selected on a sheet, and the cell typing goes into.
    pub fn new(sheet: SheetId, ranges: Vec<CellRange>, active: CellRef) -> Self {
        WorkbookSelection {
            sheet,
            ranges,
            active,
        }
    }

    /// One cell selected.
    pub fn cell(sheet: SheetId, at: CellRef) -> Self {
        WorkbookSelection::new(sheet, vec![CellRange::cell(at)], at)
    }
}

type OpenWorkbook<'a> = Open<'a, Workbook>;
type PreparedEdit = registry::PreparedEdit<Workbook>;

/// The most cells one call styles, fills, copies or sorts.
const MAX_CELLS: u64 = 200_000;
/// The most rows or columns one call sizes or hides. The workbook keeps
/// every sheet's sizes before and after each one.
const MAX_LINES: u32 = 1_000;
/// The most formulas an answer lists with what they show.
const MAX_RESULTS: usize = 50;
/// The most sheets, names, or ranges of one kind an answer lists.
const MAX_LISTED: usize = 200;

// ----- What several tools take -----------------------------------------------------

/// An argument that names a sheet.
fn sheet_input() -> Value {
    json!({
        "type": "string",
        "description": "The sheet, by its name or its id, such as \"ws2\". Omit for the one the user is looking at.",
    })
}

/// An argument that is one range.
fn range_input(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

/// The sheet called `written`, by its name or its id.
fn named_sheet<'a>(workbook: &'a Workbook, written: &str) -> Result<&'a Sheet, ToolError> {
    workbook
        .sheet_by_name(written)
        .or_else(|| workbook.sheet_by_name(written.trim()))
        .or_else(|| {
            let written = written.trim();
            let id = written.starts_with("ws").then(|| written.parse().ok())??;
            workbook.sheet(id)
        })
        .ok_or_else(|| {
            let names: Vec<String> = workbook
                .sheets()
                .iter()
                .take(30)
                .map(|sheet| format!("{:?}", sheet.name()))
                .collect();
            ToolError::new(format!(
                "There is no sheet {written:?}. The workbook has: {}.",
                names.join(", ")
            ))
        })
}

/// The sheet the user is looking at.
fn shown_sheet<'a>(open: &OpenWorkbook<'a>) -> &'a Sheet {
    let workbook = open.content;
    workbook
        .sheet(open.selection.sheet)
        .or_else(|| workbook.sheet(workbook.active()))
        .unwrap_or(&workbook.sheets()[0])
}

/// The sheet the argument `name` names, or the one the user is looking at.
fn sheet_of<'a>(args: &Args, open: &OpenWorkbook<'a>, name: &str) -> Result<&'a Sheet, ToolError> {
    match args.str(name)? {
        Some(written) => named_sheet(open.content, written),
        None => Ok(shown_sheet(open)),
    }
}

/// Splits `'销售 1'!B2` into the sheet's name and the cells.
fn split_address(written: &str) -> (Option<String>, &str) {
    let Some((sheet, cells)) = written.rsplit_once('!') else {
        return (None, written.trim());
    };
    let sheet = sheet.trim();
    let name = match sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        Some(quoted) => quoted.replace("''", "'"),
        None => sheet.to_owned(),
    };
    (Some(name), cells.trim())
}

/// The cells an agent wrote, such as `B2:D10`, `销售!C:C` or a defined
/// name, on the sheet they name or else on `sheet`.
fn cells_written<'a>(
    workbook: &'a Workbook,
    sheet: &'a Sheet,
    written: &str,
) -> Result<(&'a Sheet, CellRange), ToolError> {
    let (name, cells) = split_address(written);
    let sheet = match &name {
        Some(name) => named_sheet(workbook, name)?,
        None => sheet,
    };
    if let Ok(range) = cells.parse::<CellRange>() {
        return Ok((sheet, range));
    }
    if name.is_none()
        && let Some((id, range)) = workbook.name_range(cells)
        && let Some(sheet) = workbook.sheet(id)
    {
        return Ok((sheet, range));
    }
    Err(ToolError::new(format!(
        "{cells:?} is not cells of a sheet. Write a cell as \"B2\", a range as \"B2:D10\", whole columns as \"C:C\" and whole rows as \"5:8\"; a sheet has rows 1 to {MAX_ROWS} and columns A to XFD."
    )))
}

/// The one range the argument `name` gives, on the sheet it names, else on
/// the sheet of the argument `sheet`.
fn range_of<'a>(
    args: &Args,
    open: &OpenWorkbook<'a>,
    sheet: &str,
    name: &str,
) -> Result<(&'a Sheet, CellRange), ToolError> {
    let written = args.required_str(name)?;
    let on = sheet_of(args, open, sheet)?;
    let (found, range) = cells_written(open.content, on, written)?;
    if args.str(sheet)?.is_some() && found.id() != on.id() {
        return Err(ToolError::new(format!(
            "`{sheet}` names {:?} but `{name}` is on {:?}. Give one of them.",
            on.name(),
            found.name()
        )));
    }
    Ok((found, range))
}

/// The ranges the argument `range` gives, separated by commas, all on one
/// sheet.
fn ranges_of<'a>(
    args: &Args,
    open: &OpenWorkbook<'a>,
) -> Result<(&'a Sheet, Vec<CellRange>), ToolError> {
    let written = args.required_str("range")?;
    let given = sheet_of(args, open, "sheet")?;
    let mut on: Option<&Sheet> = args.str("sheet")?.is_some().then_some(given);
    let mut ranges = Vec::new();
    for part in split_list(written) {
        let (sheet, range) = cells_written(open.content, on.unwrap_or(given), part)?;
        if on.is_some_and(|on| on.id() != sheet.id()) {
            return Err(ToolError::new(
                "The ranges are on different sheets. Make one call for each sheet.",
            ));
        }
        on = Some(sheet);
        ranges.push(range);
    }
    if ranges.len() > 1000 {
        return Err(ToolError::new("Give at most 1000 ranges at once."));
    }
    Ok((on.unwrap_or(given), ranges))
}

/// Splits a list at the commas outside quotes, which sheet names may have.
fn split_list(written: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    for (at, c) in written.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            ',' | '，' if !quoted => {
                parts.push(&written[start..at]);
                start = at + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&written[start..]);
    parts
}

/// The one cell the argument `name` gives.
fn cell_of<'a>(
    args: &Args,
    open: &OpenWorkbook<'a>,
    sheet: &str,
    name: &str,
) -> Result<(&'a Sheet, CellRef), ToolError> {
    let (sheet, range) = range_of(args, open, sheet, name)?;
    if range.start != range.end {
        return Err(ToolError::new(format!(
            "`{name}` must be one cell, such as \"{}\".",
            range.start
        )));
    }
    Ok((sheet, range.start))
}

/// The range without the empty rows and columns that whole columns, whole
/// rows and ranges running to the sheet's end take in: `None` if nothing
/// is left.
fn used_part(workbook: &Workbook, sheet: &Sheet, range: CellRange) -> Option<CellRange> {
    let mut end = range.end;
    if end.row == MAX_ROWS - 1 || end.col == MAX_COLS - 1 {
        let used = workbook.used_range(sheet.id())?;
        if end.row == MAX_ROWS - 1 {
            end.row = used.end.row;
        }
        if end.col == MAX_COLS - 1 {
            end.col = used.end.col;
        }
    }
    (end.row >= range.start.row && end.col >= range.start.col).then_some(CellRange {
        start: range.start,
        end,
    })
}

/// The [`used_part`] of a range whose cells one call changes each: refused
/// if nothing is left or it holds too many.
fn workable(workbook: &Workbook, sheet: &Sheet, range: CellRange) -> Result<CellRange, ToolError> {
    let part = used_part(workbook, sheet, range).ok_or_else(|| {
        ToolError::new(format!(
            "{range} is empty on {:?}, so there is nothing to work on. Give the cells themselves, such as \"B2:B20\".",
            sheet.name()
        ))
    })?;
    check_count(part.len())?;
    Ok(part)
}

/// The smallest range that holds both.
fn both(a: CellRange, b: CellRange) -> CellRange {
    CellRange {
        start: CellRef::new(a.start.row.min(b.start.row), a.start.col.min(b.start.col)),
        end: CellRef::new(a.end.row.max(b.end.row), a.end.col.max(b.end.col)),
    }
}

fn check_count(cells: u64) -> Result<(), ToolError> {
    if cells > MAX_CELLS {
        return Err(ToolError::new(format!(
            "That is {cells} cells; one call changes at most {MAX_CELLS}. Give a smaller range: get_workbook gives the range each sheet uses."
        )));
    }
    Ok(())
}

/// A cell or range written with its sheet: `'销售 1'!B2`.
fn address(sheet: &Sheet, cells: impl std::fmt::Display) -> String {
    let name = sheet.name();
    if needs_quotes(name) {
        format!("'{}'!{cells}", name.replace('\'', "''"))
    } else {
        format!("{name}!{cells}")
    }
}

/// Text an answer gives beside others, cut if it is long.
fn short(text: &str) -> String {
    excerpt(text, 0..0, 200)
}

/// Whether a cell holds something, rather than nothing or only a format.
fn is_filled(sheet: &Sheet, at: CellRef) -> bool {
    sheet
        .cell(at)
        .is_some_and(|cell| cell.content != CellContent::Value(CellValue::Empty))
}

/// Whether a cell shows something: what it holds, or what a formula in
/// another cell gives there.
fn shows(workbook: &Workbook, sheet: &Sheet, at: CellRef) -> bool {
    is_filled(sheet, at) || workbook.spill_at(sheet.id(), at).is_some()
}

/// How many cells of a range hold something.
fn filled_in(sheet: &Sheet, range: CellRange) -> usize {
    sheet
        .cells()
        .filter(|(at, _)| range.contains(*at) && is_filled(sheet, *at))
        .count()
}

/// The merged range that hides a cell under its top left one.
fn covered_by(sheet: &Sheet, at: CellRef) -> Option<CellRange> {
    sheet.merge_at(at).filter(|merge| merge.start != at)
}

/// A formula an agent wrote, with its `=`, for the cell `at`: refused if
/// Kernova cannot read it.
fn check_formula(at: impl std::fmt::Display, written: &str) -> Result<(), ToolError> {
    /// Reading and working out a formula goes one call deeper for each
    /// operator in a row, so a very long one could use up the stack.
    const MAX_OPERATORS: usize = 500;
    // Quoted, as it may come from the file.
    let shown = format!("{:?}", short(written));
    let mut quoted = false;
    let operators = written
        .chars()
        .filter(|c| {
            quoted ^= *c == '"';
            !quoted && "+-*/^&=<>%".contains(*c)
        })
        .count();
    if operators > MAX_OPERATORS {
        return Err(ToolError::new(format!(
            "The formula for {at} has more than {MAX_OPERATORS} operators. Use a function over a range, such as SUM, or split it over several cells."
        )));
    }
    match kernova_sheet::formula::parse(written) {
        Ok(_) => Ok(()),
        Err(kernova_sheet::formula::ParseError::Unsupported(what)) => Err(ToolError::new(format!(
            "The formula for {at} uses what Kernova cannot read yet ({what}): {shown}. Write it without table references and references to other files."
        ))),
        Err(error) => Err(ToolError::new(format!(
            "The formula for {at} is not valid ({error}): {shown}. Check its parentheses, quotes and separators; arguments are separated by commas. To put it in as text, start it with an apostrophe."
        ))),
    }
}

/// The functions of a formula that Kernova does not work out.
fn unknown_functions(formula: &str) -> Vec<String> {
    let mut unknown = Vec::new();
    if let Ok(formula) = kernova_sheet::formula::parse(formula) {
        formula.visit_calls(&mut |name| {
            if !kernova_sheet::formula::is_known(name) {
                unknown.push(name.to_owned());
            }
        });
    }
    unknown
}

// ----- Making an edit --------------------------------------------------------------

/// Where the cells an edit leaves came from, to tell a formula that breaks
/// from one that showed an error all along.
enum Moved<'a> {
    /// Each cell is where it was.
    No,
    /// The place before of each cell.
    From(&'a dyn Fn(SheetId, CellRef) -> CellRef),
    /// Any cell may have come from any other.
    Anywhere,
}

/// An edit worked out on a copy of the workbook first, so that whatever
/// the workbook refuses is refused now, and the answer tells what formulas
/// show after it: during the edit itself they are not worked out again yet.
fn plan(
    open: &OpenWorkbook,
    change: impl Fn(&mut Tx<'_>) -> Result<(), EditError> + 'static,
    answer: impl FnOnce(&Workbook) -> Value,
) -> Result<PreparedEdit, ToolError> {
    plan_moving(open, change, Moved::No, answer)
}

/// [`plan`] for an edit that moves cells.
fn plan_moving(
    open: &OpenWorkbook,
    change: impl Fn(&mut Tx<'_>) -> Result<(), EditError> + 'static,
    moved: Moved<'_>,
    answer: impl FnOnce(&Workbook) -> Value,
) -> Result<PreparedEdit, ToolError> {
    let mut after = open.content.clone();
    let ((), made) = after
        .edit(Origin::Mcp, &change)
        .map_err(|error| refused(open.content, &error))?;
    let mut answer = answer(&after);
    if made.is_empty() {
        answer["changed"] = json!(false);
    } else if let Some(errors) = new_errors(open.content, &after, &moved) {
        answer["new_errors"] = errors;
    }
    Ok(PreparedEdit::new(move |tx| {
        change(tx)?;
        Ok(answer)
    }))
}

/// Why the workbook does not take an edit, for the agent. The tools check
/// what they can foresee first, with more to say about it.
fn refused(workbook: &Workbook, error: &EditError) -> ToolError {
    let name = |id: &SheetId| {
        workbook
            .sheet(*id)
            .map_or_else(|| id.to_string(), |sheet| format!("{:?}", sheet.name()))
    };
    ToolError::new(match error {
        EditError::SheetNotFound(id) => format!("There is no sheet {}.", name(id)),
        EditError::OutOfRange(at) => format!(
            "{at} is outside the sheet, which has rows 1 to {MAX_ROWS} and columns A to XFD."
        ),
        EditError::InvalidFormula(why) => format!("A formula is not valid ({why})."),
        EditError::InvalidSheetName(name) => bad_sheet_name(name),
        EditError::DuplicateSheetName(name) => {
            format!("The workbook already has a sheet called {name:?}.")
        }
        EditError::LastSheet => "A workbook keeps at least one sheet.".to_owned(),
        EditError::LastVisibleSheet => "A workbook keeps at least one sheet shown.".to_owned(),
        EditError::InvalidIndex(index) => format!("There is no place {} there.", index + 1),
        other => format!("The workbook does not allow this: {other}"),
    })
}

fn bad_sheet_name(name: &str) -> String {
    format!(
        "{name:?} cannot be a sheet's name: a name has 1 to 31 characters, none of : \\ / ? * [ ], and no apostrophe at its start or end."
    )
}

/// The formulas that show an error since an edit, the first
/// [`MAX_RESULTS`] of them; `None` if there are none.
fn new_errors(before: &Workbook, after: &Workbook, moved: &Moved<'_>) -> Option<Value> {
    let errors = |workbook: &Workbook| -> usize {
        workbook
            .sheets()
            .iter()
            .flat_map(Sheet::cells)
            .filter(|(_, cell)| {
                cell.formula_text().is_some() && matches!(cell.computed(), CellValue::Error(_))
            })
            .count()
    };
    if matches!(moved, Moved::Anywhere) && errors(after) <= errors(before) {
        return None;
    }
    let mut found = Vec::new();
    let mut total = 0;
    for sheet in after.sheets() {
        let old = before.sheet(sheet.id());
        for (at, cell) in sheet.cells() {
            let CellValue::Error(error) = cell.computed() else {
                continue;
            };
            if cell.formula_text().is_none() {
                continue;
            }
            let was = match moved {
                Moved::From(place) => place(sheet.id(), at),
                Moved::No | Moved::Anywhere => at,
            };
            let had = old
                .and_then(|old| old.cell(was))
                .filter(|cell| cell.formula_text().is_some())
                .is_some_and(|cell| *cell.computed() == CellValue::Error(*error));
            if had {
                continue;
            }
            total += 1;
            if found.len() < MAX_RESULTS {
                found.push(json!({ "cell": address(sheet, at), "shows": error.as_str() }));
            }
        }
    }
    (total > 0).then(|| json!({ "total": total, "cells": found }))
}

#[cfg(test)]
mod tests;
