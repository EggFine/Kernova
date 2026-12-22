//! Rows and columns: putting them in, taking them out, sizing and hiding
//! them.

use super::*;
use kernova_sheet::{MAX_COLUMN_WIDTH, MAX_ROW_HEIGHT};

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Workbook>] = &[Tool {
    name: "edit_rows_columns",
    title: "Change rows or columns",
    description: "Inserts, deletes, resizes, hides or shows whole rows or whole columns. Give either `rows` or `columns`. Formulas everywhere follow the cells that shift; those that pointed into deleted cells become #REF! and are listed under new_errors. Inserted rows and columns have no formats of their own; copy_cells with what: \"formats\" gives them their neighbour's.",
    properties: || {
        json!({
            "action": {
                "type": "string",
                "enum": ["insert", "delete", "resize", "hide", "show"],
                "description": "\"insert\" puts in as many empty ones as are named, before the first of them: with rows \"5:7\", three rows above row 5.",
            },
            "rows": { "type": "string", "description": "Row numbers, such as \"5\" or \"5:8\"." },
            "columns": { "type": "string", "description": "Column letters, such as \"C\" or \"C:E\"." },
            "size": {
                "type": "number",
                "minimum": 0,
                "description": "resize: the height of each row in points (15 is usual, 409 the most), or the width of each column in characters (8.43 is usual, 255 the most). Omit to go back to the usual size.",
            },
            "sheet": sheet_input(),
        })
    },
    required: &["action"],
    hints: Hints::DESTRUCTIVE,
    reach: Reach::OpenFile,
    run: Run::Edit(edit_rows_columns),
}];

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Insert,
    Delete,
    Resize,
    Hide,
    Show,
}

/// The rows or columns a call names: the sheet, whether they are rows, and
/// the first and last.
fn lines<'a>(
    args: &Args,
    open: &OpenWorkbook<'a>,
) -> Result<(&'a Sheet, bool, u32, u32), ToolError> {
    // A single row number is as clear as text.
    let written = |name: &str| -> Result<Option<String>, ToolError> {
        match args.get(name) {
            Some(Value::Number(number)) => Ok(Some(number.to_string())),
            _ => Ok(args.str(name)?.map(|text| text.trim().to_owned())),
        }
    };
    let (is_rows, text) = match (written("rows")?, written("columns")?) {
        (Some(rows), None) => (true, rows),
        (None, Some(columns)) => (false, columns),
        _ => {
            return Err(ToolError::new(
                "Give either `rows`, such as \"5:8\", or `columns`, such as \"C:E\".",
            ));
        }
    };
    let sheet = sheet_of(args, open, "sheet")?;
    // One line alone is written once, but a range of it twice.
    let (name, named) = split_address(&text);
    let whole = if named.contains(':') {
        text.clone()
    } else {
        format!("{text}:{named}")
    };
    let bad = || {
        ToolError::new(if is_rows {
            format!("{text:?} is not rows. Write them as \"5\" or \"5:8\", from 1 to {MAX_ROWS}.")
        } else {
            format!("{text:?} is not columns. Write them as \"C\" or \"C:E\", from A to XFD.")
        })
    };
    let (on, range) = match name {
        Some(_) => cells_written(open.content, sheet, &whole)?,
        None => (sheet, whole.parse::<CellRange>().map_err(|_| bad())?),
    };
    if args.str("sheet")?.is_some() && on.id() != sheet.id() {
        return Err(ToolError::new(format!(
            "`sheet` names {:?} but {text:?} is on {:?}. Give one of them.",
            sheet.name(),
            on.name()
        )));
    }
    let (first, last, is_whole) = if is_rows {
        (
            range.start.row,
            range.end.row,
            range.start.col == 0 && range.end.col == MAX_COLS - 1,
        )
    } else {
        (
            range.start.col,
            range.end.col,
            range.start.row == 0 && range.end.row == MAX_ROWS - 1,
        )
    };
    // "A:C" given as rows reads as a range too, but not of whole rows.
    if !is_whole {
        return Err(bad());
    }
    Ok((on, is_rows, first, last))
}

fn edit_rows_columns(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let action = args
        .choice(
            "action",
            &[
                ("insert", Action::Insert),
                ("delete", Action::Delete),
                ("resize", Action::Resize),
                ("hide", Action::Hide),
                ("show", Action::Show),
            ],
        )?
        .ok_or_else(|| ToolError::new("`action` is required."))?;
    let (sheet, is_rows, first, last) = lines(args, open)?;
    let count = last - first + 1;
    let size = args.number("size")?;
    if size.is_some() && action != Action::Resize {
        return Err(ToolError::new("`size` is for the action \"resize\"."));
    }
    let id = sheet.id();
    let named = if is_rows {
        CellRange {
            start: CellRef::new(first, 0),
            end: CellRef::new(last, MAX_COLS - 1),
        }
    } else {
        CellRange {
            start: CellRef::new(0, first),
            end: CellRef::new(MAX_ROWS - 1, last),
        }
    };
    let kind = if is_rows { "rows" } else { "columns" };
    let mut answer = json!({ "sheet": sheet.name(), kind: named.to_string(), "count": count });
    match action {
        Action::Insert => {
            let max = if is_rows { MAX_ROWS } else { MAX_COLS };
            let line = |at: CellRef| if is_rows { at.row } else { at.col };
            let pushed = sheet
                .cells()
                .any(|(at, _)| line(at) >= first && line(at) + count >= max);
            if pushed || first + count >= max {
                return Err(ToolError::new(format!(
                    "Inserting {count} {kind} there would push cells past the sheet's edge. Insert fewer, or clear the last {kind} first."
                )));
            }
            let was = move |on: SheetId, at: CellRef| {
                if on != id || line(at) < first + count {
                    at
                } else if is_rows {
                    CellRef::new(at.row - count, at.col)
                } else {
                    CellRef::new(at.row, at.col - count)
                }
            };
            return plan_moving(
                open,
                move |tx| {
                    if is_rows {
                        tx.insert_rows(id, first, count)
                    } else {
                        tx.insert_columns(id, first, count)
                    }
                },
                Moved::From(&was),
                |after| {
                    answer["used_range"] = used(after, id);
                    answer
                },
            );
        }
        Action::Delete => {
            answer["deleted_filled_cells"] = json!(filled_in(sheet, named));
            let line = |at: CellRef| if is_rows { at.row } else { at.col };
            let was = move |on: SheetId, at: CellRef| {
                if on != id || line(at) < first {
                    at
                } else if is_rows {
                    CellRef::new(at.row + count, at.col)
                } else {
                    CellRef::new(at.row, at.col + count)
                }
            };
            return plan_moving(
                open,
                move |tx| {
                    if is_rows {
                        tx.delete_rows(id, first, count)
                    } else {
                        tx.delete_columns(id, first, count)
                    }
                },
                Moved::From(&was),
                |after| {
                    answer["used_range"] = used(after, id);
                    answer
                },
            );
        }
        Action::Resize | Action::Hide | Action::Show => {}
    }
    let hidden = |line: &u32| {
        let sizes = if is_rows {
            &sheet.props().rows
        } else {
            &sheet.props().columns
        };
        sizes.get(line).is_some_and(|size| *size <= 0.0)
    };
    let (lines, size): (Vec<u32>, Option<f64>) = match action {
        Action::Show => {
            let sizes = if is_rows {
                &sheet.props().rows
            } else {
                &sheet.props().columns
            };
            let lines: Vec<u32> = sizes
                .range(first..=last)
                .map(|(line, _)| *line)
                .filter(hidden)
                .collect();
            if lines.is_empty() {
                let filtered = is_rows
                    && (first..=last)
                        .take(MAX_LINES as usize)
                        .any(|row| sheet.filtered_out(row));
                return Err(ToolError::new(if filtered {
                    "Those rows are hidden by the sheet's filter. set_filter with action \"clear\" shows them."
                        .to_owned()
                } else {
                    format!("None of those {kind} is hidden.")
                }));
            }
            answer["count"] = json!(lines.len());
            (lines, None)
        }
        _ if count > MAX_LINES => {
            return Err(ToolError::new(format!(
                "Resize or hide at most {MAX_LINES} {kind} at once."
            )));
        }
        Action::Hide => ((first..=last).collect(), Some(0.0)),
        _ => {
            let (max, unit) = if is_rows {
                (MAX_ROW_HEIGHT, "points")
            } else {
                (MAX_COLUMN_WIDTH, "characters")
            };
            if let Some(size) = size
                && !(size > 0.0 && size <= max)
            {
                return Err(ToolError::new(format!(
                    "`size` must be more than 0 and at most {max} {unit}. To hide {kind}, use the action \"hide\"."
                )));
            }
            answer["size"] = json!(size);
            ((first..=last).collect(), size)
        }
    };
    if lines.len() > MAX_LINES as usize {
        return Err(ToolError::new(format!(
            "Show at most {MAX_LINES} hidden {kind} at once."
        )));
    }
    plan(
        open,
        move |tx| {
            lines.iter().try_for_each(|line| {
                if is_rows {
                    tx.set_row_height(id, *line, size)
                } else {
                    tx.set_column_width(id, *line, size)
                }
            })
        },
        |_| answer,
    )
}

/// The range a sheet uses, for an answer.
fn used(workbook: &Workbook, sheet: SheetId) -> Value {
    json!(
        workbook
            .sheet(sheet)
            .and_then(Sheet::used_range)
            .map(|range| range.to_string())
    )
}
