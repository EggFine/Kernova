//! Tables on slides: their cells' texts, rows, columns and looks.

use super::measure::placed;
use super::shapes::table_size;
use super::text::{Written, check_length, paragraphs_like, picked};
use super::*;
use kernova_slides::{
    DEFAULT_TABLE_STYLE, MAX_TABLE_SIZE, RunFormat, Table, TableCell, TableRow, TextBody,
};
use std::ops::RangeInclusive;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Presentation>] = &[
    Tool {
        name: "set_slide_table_cells",
        title: "Set a slide table's cells",
        description: "Sets the texts of a block of a table's cells, from its top left one. The new texts look like the ones they replace. The table does not grow: add rows or columns with edit_slide_table first.",
        properties: || {
            json!({
                "table": id("Id of the table's shape, such as \"sh4\"."),
                "row": { "type": "integer", "minimum": 0, "description": "The first row to set, from 0. Defaults to 0." },
                "column": { "type": "integer", "minimum": 0, "description": "The first column to set, from 0. Defaults to 0." },
                "rows": {
                    "type": "array",
                    "items": {
                        "type": "array",
                        "items": { "anyOf": [{ "type": "string" }, { "type": "null" }] },
                    },
                    "minItems": 1,
                    "description": "The rows, each an array of texts from left to right: \"\" empties a cell and null leaves it as it is. \"\\n\" starts a new paragraph.",
                },
            })
        },
        required: &["table", "rows"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(set_slide_table_cells),
    },
    Tool {
        name: "edit_slide_table",
        title: "Change a slide table",
        description: "Changes a table's rows and columns, merges cells or splits a merged one, sizes its columns and rows, fills cells or sets its style. Rows and columns count from 0. New rows and columns are empty and look like the ones before them. Merging joins the cells' texts. Text is set with set_slide_table_cells and formatted with format_slide_text; edit_shapes deletes the table.",
        properties: || {
            json!({
                "table": id("Id of the table's shape, such as \"sh4\"."),
                "action": {
                    "type": "string",
                    "enum": [
                        "insert_rows",
                        "insert_columns",
                        "delete_rows",
                        "delete_columns",
                        "merge_cells",
                        "split_cell",
                        "set_column_widths",
                        "set_row_heights",
                        "fill_cells",
                        "set_style",
                    ],
                },
                "at": { "type": "integer", "minimum": 0, "description": "insert_rows and insert_columns: the index of the row or column they go before. Defaults to after the last." },
                "count": { "type": "integer", "minimum": 1, "maximum": 100, "description": "insert_rows and insert_columns: how many. Defaults to 1." },
                "indices": {
                    "type": "array",
                    "items": { "type": "integer", "minimum": 0 },
                    "minItems": 1,
                    "description": "delete_rows and delete_columns: the indices of the rows or columns to delete.",
                },
                "rows": span_input("merge_cells and fill_cells: the first and last row, such as [0, 1]. fill_cells takes all rows without it."),
                "columns": span_input("merge_cells and fill_cells: the first and last column. fill_cells takes all columns without it."),
                "row": { "type": "integer", "minimum": 0, "description": "split_cell: the row of the merged cell." },
                "column": { "type": "integer", "minimum": 0, "description": "split_cell: its column." },
                "widths_cm": { "type": "array", "items": { "type": "number" }, "description": "set_column_widths: the width of every column." },
                "heights_cm": { "type": "array", "items": { "type": "number" }, "description": "set_row_heights: the least height of every row. Text makes a row taller." },
                "color": { "type": "string", "description": "fill_cells: \"#RRGGBB\", or \"\" for the style's own." },
                "header_row": { "type": "boolean", "description": "set_style: whether the first row stands out as headings." },
                "banded_rows": { "type": "boolean", "description": "set_style: whether every other row is shaded." },
                "styled": { "type": "boolean", "description": "set_style: false for a table without any fills and lines, true for PowerPoint's usual style." },
            })
        },
        required: &["table", "action"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(edit_slide_table),
    },
];

/// The widest column and the tallest row, in centimetres.
const MAX_SIDE_CM: f64 = 200.0;

/// Rows of texts an agent wrote, `None` for null. Numbers and logical
/// values are taken as they read.
pub(super) fn texts_of(
    args: &Args,
    name: &str,
) -> Result<Option<Vec<Vec<Option<String>>>>, ToolError> {
    let Some(value) = args.get(name) else {
        return Ok(None);
    };
    let error = || {
        ToolError::new(format!(
            "`{name}` must be an array of rows, each an array of texts: [[\"a\", \"b\"], [\"c\", \"d\"]]."
        ))
    };
    let mut length = 0;
    let rows = value
        .as_array()
        .ok_or_else(error)?
        .iter()
        .map(|row| {
            row.as_array()
                .ok_or_else(error)?
                .iter()
                .map(|cell| {
                    let text = match cell {
                        Value::Null => None,
                        Value::String(text) => Some(text.clone()),
                        Value::Number(_) | Value::Bool(_) => Some(cell.to_string()),
                        _ => return Err(error()),
                    };
                    length += text.as_ref().map_or(0, String::len);
                    Ok(text)
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    check_length(length)?;
    Ok(Some(rows))
}

/// The table the argument `table` names, with its shape.
fn table_of<'a>(
    args: &Args,
    presentation: &'a Presentation,
) -> Result<(&'a Shape, &'a Table), ToolError> {
    let shape = shape_with(presentation, args.required_str("table")?)?;
    match &shape.kind {
        ShapeKind::Table(table) => Ok((shape, table)),
        _ => Err(ToolError::new(format!(
            "{} is not a table. read_slides gives each shape's kind.",
            shape.id
        ))),
    }
}

fn set_slide_table_cells(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let (shape, table) = table_of(args, open.content)?;
    let (rows, columns) = (table.rows.len(), table.columns.len());
    let top = args.integer("row", 0, rows as u64 - 1)?.unwrap_or(0) as usize;
    let left = args.integer("column", 0, columns as u64 - 1)?.unwrap_or(0) as usize;
    let texts = texts_of(args, "rows")?.ok_or_else(|| {
        ToolError::new("`rows` is required: the texts, such as [[\"a\", \"b\"], [\"c\", \"d\"]].")
    })?;
    let wide = texts.iter().map(Vec::len).max().unwrap_or(0);
    if top + texts.len() > rows || left + wide > columns {
        return Err(ToolError::new(format!(
            "{} rows by {wide} columns from row {top}, column {left} go past the table, which has {rows} rows and {columns} columns. Add rows or columns with edit_slide_table first.",
            texts.len()
        )));
    }
    let covered = table.covered();
    let mut table = table.clone();
    let mut set = 0;
    for (r, row) in texts.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            let Some(text) = text else {
                continue;
            };
            let (row, column) = (top + r, left + c);
            if covered[row][column] {
                if text.is_empty() {
                    continue;
                }
                return Err(ToolError::new(format!(
                    "The cell at row {row}, column {column} is covered by a merged cell and does not show. Give null for it."
                )));
            }
            let lines: Vec<Written> = text
                .replace("\r\n", "\n")
                .split('\n')
                .map(Written::plain)
                .collect();
            let cell = &mut table.rows[row].cells[column].text;
            cell.paragraphs = paragraphs_like(&lines, cell, &RunFormat::default());
            set += 1;
        }
    }
    if set == 0 {
        return Err(ToolError::new(
            "`rows` sets no cell: give at least one text that is not null.",
        ));
    }
    put_table(open, shape.id, table, json!({ "set": set }))
}

/// Puts a changed table in its shape, whose size its columns and rows give.
fn put_table(
    open: &OpenPresentation,
    id: ShapeId,
    table: Table,
    mut answer: Value,
) -> Result<PreparedEdit, ToolError> {
    answer["rows"] = json!(table.rows.len());
    answer["columns"] = json!(table.columns.len());
    plan(
        open,
        move |tx| {
            tx.update_shape(id, |shape| {
                let size = table_size(&table);
                // A table whose cells alone changed keeps the frame it
                // has.
                if let ShapeKind::Table(old) = &shape.kind
                    && table_size(old) != size
                {
                    (shape.frame.width, shape.frame.height) = size;
                }
                shape.kind = ShapeKind::Table(table.clone());
            })
        },
        |after| {
            answer["table"] = placed(after, id);
            answer
        },
    )
}

/// Builds a table anew from some of its rows and columns, by their old
/// indices, `None` being a new one that looks like the one before it (or
/// after it, at the start). A merged cell goes on over what is left of it
/// and what comes between.
fn rebuilt(table: &Table, rows: &[Option<usize>], columns: &[Option<usize>]) -> Table {
    let like = |lines: &[Option<usize>], at: usize| -> usize {
        lines[..=at]
            .iter()
            .rev()
            .chain(&lines[at..])
            .find_map(|line| *line)
            .unwrap_or(0)
    };
    let covered = table.covered();
    let mut new = Table {
        columns: (0..columns.len())
            .map(|at| table.columns[like(columns, at)])
            .collect(),
        rows: Vec::with_capacity(rows.len()),
        ..table.clone()
    };
    for (r, row) in rows.iter().enumerate() {
        let old_row = like(rows, r);
        let cells = columns
            .iter()
            .enumerate()
            .map(|(c, column)| {
                let old = &table.rows[old_row].cells[like(columns, c)];
                match (row, column) {
                    (Some(_), Some(_)) => TableCell {
                        row_span: 1,
                        column_span: 1,
                        ..old.clone()
                    },
                    _ => TableCell {
                        text: TextBody {
                            paragraphs: paragraphs_like(
                                &[Written::plain("")],
                                &old.text,
                                &RunFormat::default(),
                            ),
                            ..old.text.clone()
                        },
                        fill: old.fill,
                        ..TableCell::default()
                    },
                }
            })
            .collect();
        new.rows.push(TableRow {
            height: table.rows[old_row].height,
            cells,
        });
    }
    // Where a stretch of old lines lies now, with what came in between.
    let now =
        |lines: &[Option<usize>], old: std::ops::Range<usize>| -> Option<RangeInclusive<usize>> {
            let within = |line: &Option<usize>| line.is_some_and(|line| old.contains(&line));
            let first = lines.iter().position(within)?;
            let last = lines.iter().rposition(within)?;
            Some(first..=last)
        };
    for (r, row) in table.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate() {
            if covered[r][c] || (cell.row_span <= 1 && cell.column_span <= 1) {
                continue;
            }
            let across = now(columns, c..c + cell.column_span as usize);
            let down = now(rows, r..r + cell.row_span as usize);
            if let (Some(down), Some(across)) = (down, across) {
                new.rows[*down.start()].cells[*across.start()] = TableCell {
                    row_span: (down.end() - down.start() + 1) as u32,
                    column_span: (across.end() - across.start() + 1) as u32,
                    ..cell.clone()
                };
            }
        }
    }
    new
}

/// Refuses the arguments that the action does not take, which would
/// otherwise be passed over in silence.
fn check_action(args: &Args, action: &str) -> Result<(), ToolError> {
    let takes: &[&str] = match action {
        "insert_rows" | "insert_columns" => &["at", "count"],
        "delete_rows" | "delete_columns" => &["indices"],
        "merge_cells" => &["rows", "columns"],
        "split_cell" => &["row", "column"],
        "set_column_widths" => &["widths_cm"],
        "set_row_heights" => &["heights_cm"],
        "fill_cells" => &["rows", "columns", "color"],
        "set_style" => &["header_row", "banded_rows", "styled"],
        _ => {
            return Err(ToolError::new(format!(
                "Unknown action {action:?}; use insert_rows, insert_columns, delete_rows, delete_columns, merge_cells, split_cell, set_column_widths, set_row_heights, fill_cells or set_style."
            )));
        }
    };
    let all = [
        "at",
        "count",
        "indices",
        "rows",
        "columns",
        "row",
        "column",
        "widths_cm",
        "heights_cm",
        "color",
        "header_row",
        "banded_rows",
        "styled",
    ];
    match all
        .iter()
        .find(|name| args.get(name).is_some() && !takes.contains(name))
    {
        Some(name) => Err(ToolError::new(format!(
            "`{name}` does not go with {action}, which takes {}.",
            takes.join(", ")
        ))),
        None => Ok(()),
    }
}

fn edit_slide_table(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let (shape, table) = table_of(args, presentation)?;
    let (rows, columns) = (table.rows.len(), table.columns.len());
    let action = args.required_str("action")?;
    check_action(args, action)?;
    let every = |count: usize| (0..count).map(Some).collect::<Vec<_>>();
    let new = match action {
        "insert_rows" | "insert_columns" => {
            let is_rows = action == "insert_rows";
            let old = if is_rows { rows } else { columns };
            let at = args.integer("at", 0, old as u64)?.unwrap_or(old as u64) as usize;
            let count = args.integer("count", 1, 100)?.unwrap_or(1) as usize;
            if old + count > MAX_TABLE_SIZE {
                return Err(ToolError::new(format!(
                    "A table has at most {MAX_TABLE_SIZE} rows and {MAX_TABLE_SIZE} columns."
                )));
            }
            let mut lines = every(old);
            lines.splice(at..at, std::iter::repeat_n(None, count));
            if is_rows {
                rebuilt(table, &lines, &every(columns))
            } else {
                let mut new = rebuilt(table, &every(rows), &lines);
                // Columns that do not fit the slide share the width the
                // table had.
                let (before, now) = (table_size(table).0, table_size(&new).0);
                if shape.frame.x + now > presentation.slide_size().width && before > 0 {
                    for width in &mut new.columns {
                        *width = (*width as f64 * before as f64 / now as f64).round() as i64;
                    }
                }
                new
            }
        }
        "delete_rows" | "delete_columns" => {
            let is_rows = action == "delete_rows";
            let old = if is_rows { rows } else { columns };
            let indices = args
                .integer_list("indices", 0, old as u64 - 1)?
                .filter(|indices| !indices.is_empty())
                .ok_or_else(|| {
                    ToolError::new("`indices` is required: the row or column numbers, from 0.")
                })?;
            let kept: Vec<Option<usize>> = (0..old)
                .filter(|line| !indices.contains(&(*line as u64)))
                .map(Some)
                .collect();
            if kept.is_empty() {
                return Err(ToolError::new(
                    "That would leave nothing of the table. Delete the shape with edit_shapes instead.",
                ));
            }
            if is_rows {
                rebuilt(table, &kept, &every(columns))
            } else {
                rebuilt(table, &every(rows), &kept)
            }
        }
        "merge_cells" => {
            let (Some(down), Some(across)) = (
                span_of(args, "rows", rows)?,
                span_of(args, "columns", columns)?,
            ) else {
                return Err(ToolError::new(
                    "`rows` and `columns` are required: the first and last of the cells to merge, such as [0, 0] and [1, 3].",
                ));
            };
            merged(table, down, across)?
        }
        "split_cell" => {
            let row = args.integer("row", 0, rows as u64 - 1)?;
            let column = args.integer("column", 0, columns as u64 - 1)?;
            let (Some(row), Some(column)) = (row, column) else {
                return Err(ToolError::new(
                    "`row` and `column` are required: a cell of the merged cell, from 0.",
                ));
            };
            let (row, column) = (row as usize, column as usize);
            let owner = areas(table)
                .into_iter()
                .find(|(down, across)| down.contains(&row) && across.contains(&column))
                .ok_or_else(|| ToolError::new("That cell is not a merged cell."))?;
            let mut new = table.clone();
            let cell = &mut new.rows[*owner.0.start()].cells[*owner.1.start()];
            (cell.row_span, cell.column_span) = (1, 1);
            new
        }
        "set_column_widths" | "set_row_heights" => {
            let is_rows = action == "set_row_heights";
            let (name, count, kind) = if is_rows {
                ("heights_cm", rows, "rows a height")
            } else {
                ("widths_cm", columns, "columns a width")
            };
            let lengths = args
                .number_list(name)?
                .filter(|lengths| lengths.len() == count)
                .ok_or_else(|| ToolError::new(format!("`{name}` must give all {count} {kind}.")))?;
            if lengths
                .iter()
                .any(|length| !(0.1..=MAX_SIDE_CM).contains(length))
            {
                return Err(ToolError::new(format!(
                    "Each of `{name}` must be from 0.1 to {MAX_SIDE_CM} cm."
                )));
            }
            let mut new = table.clone();
            if is_rows {
                for (row, height) in new.rows.iter_mut().zip(&lengths) {
                    row.height = emu(*height);
                }
            } else {
                for (column, width) in new.columns.iter_mut().zip(&lengths) {
                    *column = emu(*width);
                }
            }
            new
        }
        "fill_cells" => {
            let color = args.color("color")?.ok_or_else(|| {
                ToolError::new("`color` is required: \"#RRGGBB\", or \"\" for the style's own.")
            })?;
            let (down, across) = cells_of(args, table)?;
            let mut new = table.clone();
            for cell in picked(&mut new, &down, &across) {
                cell.fill = color;
            }
            new
        }
        _ => {
            let header = args.bool("header_row")?;
            let banded = args.bool("banded_rows")?;
            let styled = args.bool("styled")?;
            if header.is_none() && banded.is_none() && styled.is_none() {
                return Err(ToolError::new(
                    "Nothing to change: give header_row, banded_rows or styled.",
                ));
            }
            let mut new = table.clone();
            new.first_row = header.unwrap_or(new.first_row);
            new.band_rows = banded.unwrap_or(new.band_rows);
            match styled {
                Some(false) => new.style = None,
                Some(true) if new.style.is_none() => {
                    new.style = Some(DEFAULT_TABLE_STYLE.to_owned());
                }
                _ => {}
            }
            new
        }
    };
    put_table(open, shape.id, new, json!({}))
}

/// The merged cells of a table, by the rows and columns they cover.
fn areas(table: &Table) -> Vec<(RangeInclusive<usize>, RangeInclusive<usize>)> {
    let covered = table.covered();
    let mut areas = Vec::new();
    for (r, row) in table.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate() {
            if !covered[r][c] && (cell.row_span > 1 || cell.column_span > 1) {
                areas.push((
                    r..=r + cell.row_span as usize - 1,
                    c..=c + cell.column_span as usize - 1,
                ));
            }
        }
    }
    areas
}

/// The table with cells merged into one, which gets the texts of all of
/// them.
fn merged(
    table: &Table,
    down: RangeInclusive<usize>,
    across: RangeInclusive<usize>,
) -> Result<Table, ToolError> {
    let (tall, wide) = (
        down.end() - down.start() + 1,
        across.end() - across.start() + 1,
    );
    if tall * wide < 2 {
        return Err(ToolError::new("Give at least two cells to merge."));
    }
    let apart = |a: &RangeInclusive<usize>, b: &RangeInclusive<usize>| {
        a.end() < b.start() || b.end() < a.start()
    };
    let holds = |a: &RangeInclusive<usize>, b: &RangeInclusive<usize>| {
        a.start() <= b.start() && b.end() <= a.end()
    };
    for (rows, columns) in areas(table) {
        let beside = apart(&down, &rows) || apart(&across, &columns);
        if !beside && !(holds(&down, &rows) && holds(&across, &columns)) {
            return Err(ToolError::new(format!(
                "The merge would cut through the merged cell at row {}, column {}. Take in all of it, or split it first.",
                rows.start(),
                columns.start()
            )));
        }
    }
    let covered = table.covered();
    let mut new = table.clone();
    let mut paragraphs = Vec::new();
    for row in down.clone() {
        for column in across.clone() {
            let cell = &mut new.rows[row].cells[column];
            (cell.row_span, cell.column_span) = (1, 1);
            if !covered[row][column] && !cell.text.is_empty() {
                paragraphs.extend(cell.text.paragraphs.clone());
            }
            if (row, column) != (*down.start(), *across.start()) {
                cell.text = TextBody::default();
            }
        }
    }
    let first = &mut new.rows[*down.start()].cells[*across.start()];
    if !paragraphs.is_empty() {
        first.text.paragraphs = paragraphs;
    }
    (first.row_span, first.column_span) = (tall as u32, wide as u32);
    Ok(new)
}
