//! Carrying cells on: filling a series or a formula, copying a range and
//! moving one.

use super::*;
use kernova_sheet::{DateUnit, FillDirection, PasteOptions, PasteWhat, Series, SeriesType};

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Workbook>] = &[
    Tool {
        name: "fill_cells",
        title: "Fill cells",
        description: "Fills cells from the ones they start with, as dragging Excel's fill handle does (自动填充, 序列): a formula goes down or across with its relative references moving along, so one call fills a whole column of formulas. Two or more numbers, a date, a weekday or month name and text with a number in it carry on as a series; one number alone is repeated, unless `series` says how to go on. The formats of the starting cells go along.",
        properties: || {
            json!({
                "from": range_input("The cells to start from, already filled: \"C2\", or \"A2:A3\" to carry on the step between two numbers."),
                "to": range_input("Where to fill to, next to `from` or taking it in, one way only: \"C2:C100\", or the last cell, \"C100\"."),
                "sheet": sheet_input(),
                "series": {
                    "type": "string",
                    "enum": ["auto", "copy", "linear", "growth", "days", "weekdays", "months", "years"],
                    "description": "\"auto\" (the default) carries on what the cells show; \"copy\" repeats them; \"linear\" adds `step` each time, \"growth\" multiplies by it; the others step dates.",
                },
                "step": { "type": "number", "description": "The step of a series from \"linear\" on. Defaults to 1." },
                "stop": { "type": "number", "description": "A series from \"linear\" on goes no further than this value." },
            })
        },
        required: &["from", "to"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(fill_cells),
    },
    Tool {
        name: "copy_cells",
        title: "Copy cells",
        description: "Copies a range to another place, on the same sheet or another, as copy and paste do: relative references in formulas move with each cell. `what` copies only the values, formulas, formats or column widths (选择性粘贴). What the target held is replaced; `replaced` counts those cells.",
        properties: || {
            json!({
                "from": range_input("The cells to copy."),
                "to": range_input("The top left cell to copy to, or a range that is a whole number of copies wide and tall, to repeat them over it."),
                "sheet": sheet_input(),
                "to_sheet": { "type": "string", "description": "The sheet to copy to, by its name or its id. Omit for the sheet copied from." },
                "what": {
                    "type": "string",
                    "enum": ["all", "values", "formulas", "formats", "column_widths"],
                    "description": "\"all\" is the default. \"values\" puts down what formulas give in place of the formulas.",
                },
                "transpose": { "type": "boolean", "description": "Swap rows and columns (转置). Defaults to false." },
                "skip_blanks": { "type": "boolean", "description": "Leave what is there where the copied cell is empty. Defaults to false." },
            })
        },
        required: &["from", "to"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(copy_cells),
    },
    Tool {
        name: "move_cells",
        title: "Move cells",
        description: "Moves a range to another place, as cut and paste do: its content and formats leave the old cells empty, and every formula that refers to the moved cells follows them. What the target held is lost; `replaced` counts those cells.",
        properties: || {
            json!({
                "from": range_input("The cells to move."),
                "to": range_input("The cell their top left one moves to."),
                "sheet": sheet_input(),
                "to_sheet": { "type": "string", "description": "The sheet to move to, by its name or its id. Omit for the sheet they are on." },
            })
        },
        required: &["from", "to"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(move_cells),
    },
];

/// Which way `to` goes on from `from`, if it reaches past it one way and
/// leaves no gap: the direction, both together, and the cells to fill.
fn way(from: CellRange, to: CellRange) -> Option<(FillDirection, CellRange, CellRange)> {
    let whole = from.around(to);
    let same_cols = (whole.start.col, whole.end.col) == (from.start.col, from.end.col);
    let same_rows = (whole.start.row, whole.end.row) == (from.start.row, from.end.row);
    let mut rest = whole;
    let direction = if same_cols && !same_rows {
        if whole.start.row == from.start.row {
            rest.start.row = from.end.row + 1;
            FillDirection::Down
        } else if whole.end.row == from.end.row {
            rest.end.row = from.start.row - 1;
            FillDirection::Up
        } else {
            return None;
        }
    } else if same_rows && !same_cols {
        if whole.start.col == from.start.col {
            rest.start.col = from.end.col + 1;
            FillDirection::Right
        } else if whole.end.col == from.end.col {
            rest.end.col = from.start.col - 1;
            FillDirection::Left
        } else {
            return None;
        }
    } else {
        return None;
    };
    // One cell alone says how far to go.
    let covers = to.contains(rest.start) && to.contains(rest.end);
    (covers || to.start == to.end).then_some((direction, whole, rest))
}

fn fill_cells(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Auto,
        Copy,
        Series(SeriesType),
    }
    let (sheet, from) = range_of(args, open, "sheet", "from")?;
    let (on, to) = range_of(args, open, "sheet", "to")?;
    if sheet.id() != on.id() {
        return Err(ToolError::new(
            "`from` and `to` must be on one sheet. copy_cells copies to another.",
        ));
    }
    let kind = args
        .choice(
            "series",
            &[
                ("auto", Kind::Auto),
                ("copy", Kind::Copy),
                ("linear", Kind::Series(SeriesType::Linear)),
                ("growth", Kind::Series(SeriesType::Growth)),
                ("days", Kind::Series(SeriesType::Date(DateUnit::Day))),
                (
                    "weekdays",
                    Kind::Series(SeriesType::Date(DateUnit::Weekday)),
                ),
                ("months", Kind::Series(SeriesType::Date(DateUnit::Month))),
                ("years", Kind::Series(SeriesType::Date(DateUnit::Year))),
            ],
        )?
        .unwrap_or(Kind::Auto);
    let step = args.number("step")?;
    let stop = args.number("stop")?;
    let Some((direction, whole, rest)) = way(from, to) else {
        return Err(ToolError::new(format!(
            "{to} does not carry on from {from}. `to` must have the same columns and go on below or above, or the same rows and go on to a side, such as from \"C2\" to \"C2:C100\"."
        )));
    };
    check_count(whole.len())?;
    if filled_in(sheet, from) == 0 {
        return Err(ToolError::new(format!(
            "{from} is empty, so there is nothing to fill from. Set its cells first."
        )));
    }
    if let Some(merge) = sheet.props().merges.iter().find(|m| m.intersects(&whole)) {
        return Err(ToolError::new(format!(
            "The merged cells {merge} are in the way. Take them apart with merge_cells first."
        )));
    }
    let id = sheet.id();
    let replaced = filled_in(sheet, rest);
    let answer = |after: &Workbook| {
        json!({
            "sheet": sheet.name(),
            "filled": rest.to_string(),
            "replaced": replaced,
            "first": short(&after.display(id, rest.start)),
            "last": short(&after.display(id, rest.end)),
        })
    };
    let Kind::Series(kind) = kind else {
        if step.is_some() || stop.is_some() {
            return Err(ToolError::new(
                "`step` and `stop` are for the series \"linear\", \"growth\", \"days\", \"weekdays\", \"months\" and \"years\".",
            ));
        }
        return plan(
            open,
            move |tx| match kind {
                Kind::Auto => tx.auto_fill(id, from, whole),
                _ => {
                    // Copies counted from the edge that touches, whichever
                    // way they go.
                    let mut target = whole;
                    let rows = whole.rows() % from.rows();
                    let cols = whole.cols() % from.cols();
                    match direction {
                        FillDirection::Up if rows > 0 => {
                            let part = CellRange {
                                start: whole.start,
                                end: CellRef::new(whole.start.row + rows - 1, whole.end.col),
                            };
                            let tail = CellRange {
                                start: CellRef::new(from.end.row + 1 - rows, from.start.col),
                                end: from.end,
                            };
                            target.start.row += rows;
                            tx.fill(id, tail, part)?;
                        }
                        FillDirection::Left if cols > 0 => {
                            let part = CellRange {
                                start: whole.start,
                                end: CellRef::new(whole.end.row, whole.start.col + cols - 1),
                            };
                            let tail = CellRange {
                                start: CellRef::new(from.start.row, from.end.col + 1 - cols),
                                end: from.end,
                            };
                            target.start.col += cols;
                            tx.fill(id, tail, part)?;
                        }
                        _ => {}
                    }
                    tx.fill(id, from, target)
                }
            },
            answer,
        );
    };
    let rows = match direction {
        FillDirection::Down => false,
        FillDirection::Right => true,
        FillDirection::Up | FillDirection::Left => {
            return Err(ToolError::new(
                "A series with a step goes down or to the right. Start from the other end, with a negative step if it counts down.",
            ));
        }
    };
    if (rows && from.cols() > 1) || (!rows && from.rows() > 1) {
        return Err(ToolError::new(
            "A series with a step starts from one cell in each row or column. Give only that in `from`.",
        ));
    }
    let numeric = from
        .iter()
        .any(|at| matches!(open.content.value(id, at), CellValue::Number(_)));
    if !numeric {
        return Err(ToolError::new(format!(
            "{from} holds no number or date for the series to start from."
        )));
    }
    let step = step.unwrap_or(1.0);
    if !step.is_finite() || stop.is_some_and(|stop| !stop.is_finite()) {
        return Err(ToolError::new(
            "`step` and `stop` must be ordinary numbers.",
        ));
    }
    if step == 0.0 {
        return Err(ToolError::new(
            "`step` must not be 0. To repeat a cell, use the series \"copy\".",
        ));
    }
    if let SeriesType::Date(unit) = kind {
        if step.fract() != 0.0 || step.abs() > 10_000.0 {
            return Err(ToolError::new(
                "`step` of a date series must be a whole number of at most 10000.",
            ));
        }
        // Weekdays are counted from the start for each cell, one by one.
        let along = f64::from(if rows { whole.cols() } else { whole.rows() });
        let lines = f64::from(if rows { whole.rows() } else { whole.cols() });
        if unit == DateUnit::Weekday && along * along * lines * step.abs() > 2e8 {
            return Err(ToolError::new(
                "That is too long a series of weekdays for one call. Fill it in parts, each from the last cell of the one before.",
            ));
        }
    }
    let series = Series {
        rows,
        kind,
        step,
        stop,
    };
    plan(open, move |tx| tx.fill_series(id, whole, series), answer)
}

/// The sheet `to_sheet` names, or the one `from` is on, and the cells `to`
/// gives there.
fn target<'a>(
    args: &Args,
    open: &OpenWorkbook<'a>,
    from: &'a Sheet,
) -> Result<(&'a Sheet, CellRange), ToolError> {
    let given = args
        .str("to_sheet")?
        .map(|name| named_sheet(open.content, name))
        .transpose()?;
    let (sheet, range) = cells_written(
        open.content,
        given.unwrap_or(from),
        args.required_str("to")?,
    )?;
    if given.is_some_and(|given| given.id() != sheet.id()) {
        return Err(ToolError::new(
            "`to_sheet` and `to` name different sheets. Give one of them.",
        ));
    }
    Ok((sheet, range))
}

/// Where a block `rows` by `cols` ends whose top left is `at`: refused past
/// the sheet's edge.
fn block_at(at: CellRef, rows: u32, cols: u32) -> Result<CellRange, ToolError> {
    let end = CellRef::new(
        at.row.saturating_add(rows - 1),
        at.col.saturating_add(cols - 1),
    );
    if !end.is_valid() {
        return Err(ToolError::new(format!(
            "{rows} rows by {cols} columns from {at} go past the sheet's edge."
        )));
    }
    Ok(CellRange { start: at, end })
}

fn copy_cells(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let (sheet, written) = range_of(args, open, "sheet", "from")?;
    let (to_sheet, mut to) = target(args, open, sheet)?;
    let options = PasteOptions {
        what: args
            .choice(
                "what",
                &[
                    ("all", PasteWhat::All),
                    ("values", PasteWhat::Values),
                    ("formulas", PasteWhat::Formulas),
                    ("formats", PasteWhat::Formats),
                    ("column_widths", PasteWhat::ColumnWidths),
                ],
            )?
            .unwrap_or_default(),
        transpose: args.bool("transpose")?.unwrap_or(false),
        skip_blanks: args.bool("skip_blanks")?.unwrap_or(false),
    };
    let widths = options.what == PasteWhat::ColumnWidths;
    if widths && (options.transpose || options.skip_blanks) {
        return Err(ToolError::new(
            "`transpose` and `skip_blanks` do not go with \"column_widths\".",
        ));
    }
    let from = if widths {
        // The widths are the same from any row.
        CellRange {
            start: CellRef::new(0, written.start.col),
            end: CellRef::new(0, written.end.col),
        }
    } else {
        workable(open.content, sheet, written)?
    };
    if widths {
        to = CellRange {
            start: CellRef::new(0, to.start.col),
            end: CellRef::new(0, to.end.col),
        };
    } else if from != written {
        // Only the part of whole rows or columns that is used is copied,
        // so the target is where it starts.
        to = CellRange::cell(to.start);
    }
    let (tall, wide) = if options.transpose {
        (from.cols(), from.rows())
    } else {
        (from.rows(), from.cols())
    };
    // As many copies as fit the target, one if it is not a whole number of
    // them.
    let (down, across) = if to.rows().is_multiple_of(tall) && to.cols().is_multiple_of(wide) {
        (to.rows() / tall, to.cols() / wide)
    } else {
        (1, 1)
    };
    check_count(
        u64::from(down)
            .saturating_mul(u64::from(across))
            .saturating_mul(from.len()),
    )?;
    if widths && wide.saturating_mul(across) > MAX_LINES {
        return Err(ToolError::new(format!(
            "Copy the widths of at most {MAX_LINES} columns at once."
        )));
    }
    let to = block_at(to.start, tall * down, wide * across)?;
    let (id, to_id) = (sheet.id(), to_sheet.id());
    let mut answer = json!({
        "from": address(sheet, from),
        "to": address(to_sheet, to),
    });
    if matches!(
        options.what,
        PasteWhat::All | PasteWhat::Values | PasteWhat::Formulas
    ) {
        answer["replaced"] = json!(filled_in(to_sheet, to));
    }
    plan(
        open,
        move |tx| tx.paste(id, from, to_id, to, options).map(|_| ()),
        |_| answer,
    )
}

fn move_cells(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let (sheet, from) = range_of(args, open, "sheet", "from")?;
    let from = workable(open.content, sheet, from)?;
    let (to_sheet, to) = target(args, open, sheet)?;
    let to = block_at(to.start, from.rows(), from.cols())?;
    let (id, to_id) = (sheet.id(), to_sheet.id());
    if id == to_id && from == to {
        return Err(ToolError::new("The cells are there already."));
    }
    if let Some(merge) = sheet.props().merges.iter().find(|merge| {
        merge.intersects(&from) && !(from.contains(merge.start) && from.contains(merge.end))
    }) {
        return Err(ToolError::new(format!(
            "{from} takes in only a part of the merged cells {merge}. Move all of them, or take them apart with merge_cells first."
        )));
    }
    let replaced = to_sheet
        .cells()
        .filter(|(at, _)| {
            to.contains(*at) && is_filled(to_sheet, *at) && !(id == to_id && from.contains(*at))
        })
        .count();
    let answer = json!({
        "from": address(sheet, from),
        "to": address(to_sheet, to),
        "replaced": replaced,
    });
    let was = move |on: SheetId, at: CellRef| {
        if on == to_id && to.contains(at) {
            CellRef::new(
                at.row - to.start.row + from.start.row,
                at.col - to.start.col + from.start.col,
            )
        } else {
            at
        }
    };
    plan_moving(
        open,
        move |tx| tx.move_range(id, from, to_id, to.start),
        Moved::From(&was),
        |_| answer,
    )
}
