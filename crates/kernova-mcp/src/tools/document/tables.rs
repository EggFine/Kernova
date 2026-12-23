//! Tables: reading one as a grid, and changing its rows, columns and cells.

use super::*;
use kernova_document::{LineId, MAX_TABLE_SIZE, View};

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[
    Tool {
        name: "read_table",
        title: "Read a table",
        description: "Reads a table as a grid: for each row whether it is a heading row, and for each cell its text and the ids of its paragraphs, which the paragraph tools change. A merged cell gives its row_span and column_span, and the cells it covers name it as merged_into. Also gives the table's size, borders and column widths in centimetres.",
        properties: || {
            json!({
                "table": id("Id of the table, such as \"t1\", from get_document or a paragraph's `cell`."),
                "from_row": { "type": "integer", "minimum": 0, "description": "The first row to read, from 0. Defaults to 0." },
                "rows": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_TABLE_ROWS,
                    "description": "How many rows to read. Defaults to all, up to 200.",
                },
            })
        },
        required: &["table"],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(read_table),
    },
    Tool {
        name: "edit_table",
        title: "Change a table",
        description: "Changes a table's rows and columns, merges cells or splits a merged cell, sets heading rows, borders or column widths, or deletes it. Merging puts the cells' text in the merged cell. New rows and columns are empty, and the answer gives the paragraph id of each new cell, row by row, to fill with replace_paragraph. To make a new table, insert Markdown with insert_paragraphs.",
        properties: || {
            json!({
                "table": id("Id of the table, such as \"t1\"."),
                "action": {
                    "type": "string",
                    "enum": [
                        "insert_rows",
                        "insert_columns",
                        "delete_rows",
                        "delete_columns",
                        "merge_cells",
                        "split_cell",
                        "set_header_rows",
                        "set_borders",
                        "set_column_widths",
                        "delete",
                    ],
                },
                "at": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "insert_rows and insert_columns: where the new ones go, as the index, from 0, of the row or column they go before. Defaults to after the last.",
                },
                "count": { "type": "integer", "minimum": 1, "maximum": 100, "description": "insert_rows and insert_columns: how many. Defaults to 1." },
                "indices": {
                    "type": "array",
                    "items": { "type": "integer", "minimum": 0 },
                    "minItems": 1,
                    "description": "delete_rows and delete_columns: the indices of the rows or columns to delete, from 0. Deleting all of them deletes the table.",
                },
                "rows": {
                    "type": "array",
                    "items": { "type": "integer", "minimum": 0 },
                    "description": "merge_cells: the first and last row of the cells to merge, from 0, such as [0, 1].",
                },
                "columns": {
                    "type": "array",
                    "items": { "type": "integer", "minimum": 0 },
                    "description": "merge_cells: the first and last column of the cells to merge, from 0.",
                },
                "row": { "type": "integer", "minimum": 0, "description": "split_cell: the row of a cell of the merged cell to split, from 0." },
                "column": { "type": "integer", "minimum": 0, "description": "split_cell: its column, from 0." },
                "header_rows": { "type": "integer", "minimum": 0, "description": "set_header_rows: how many rows at the top are heading rows, which repeat on each page in Word." },
                "borders": { "type": "boolean", "description": "set_borders: whether lines are drawn around the cells." },
                "widths_cm": {
                    "type": "array",
                    "items": { "type": "number" },
                    "description": "set_column_widths: the width of every column, in centimetres.",
                },
            })
        },
        required: &["table", "action"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(edit_table),
    },
];

/// The most rows `read_table` returns at once.
const MAX_TABLE_ROWS: u64 = 200;

fn read_table(args: &Args, open: &OpenDocument) -> Result<Value, ToolError> {
    let doc = open.content;
    let id = table_id(doc, args.required_str("table")?)?;
    let table = doc.table(id).expect("table_id checks it");
    let from = args
        .integer("from_row", 0, table.rows.len() as u64 - 1)?
        .unwrap_or(0) as usize;
    let count = args
        .integer("rows", 1, MAX_TABLE_ROWS)?
        .unwrap_or(MAX_TABLE_ROWS) as usize;
    let grid = table.area_grid();
    let rows: Vec<Value> = table
        .rows
        .iter()
        .enumerate()
        .skip(from)
        .take(count)
        .map(|(index, row)| {
            let cells: Vec<Value> = table
                .columns
                .iter()
                .enumerate()
                .map(|(column_index, column)| {
                    let (rows, columns) = grid.area_at(index, column_index);
                    if (rows.start, columns.start) != (index, column_index) {
                        return json!({
                            "merged_into": { "row": rows.start, "column": columns.start },
                        });
                    }
                    let blocks = doc.cell_blocks(CellRef {
                        table: id,
                        row: row.id,
                        column: column.id,
                    });
                    let text: Vec<String> = blocks
                        .iter()
                        .filter_map(|block| Some(doc.paragraph(*block)?.text()))
                        .collect();
                    let mut cell = json!({
                        "paragraphs": blocks.iter().map(BlockId::to_string).collect::<Vec<_>>(),
                        "text": text.join("\n"),
                    });
                    if rows.len() > 1 {
                        cell["row_span"] = json!(rows.len());
                    }
                    if columns.len() > 1 {
                        cell["column_span"] = json!(columns.len());
                    }
                    cell
                })
                .collect();
            json!({ "row": index, "header": row.header, "cells": cells })
        })
        .collect();
    let mut answer = table_size(doc, id);
    answer["cells"] = Value::Array(rows);
    let next = from + count;
    if next < table.rows.len() {
        answer["next_row"] = json!(next);
    }
    Ok(answer)
}

/// The widest a table column may be set, in centimetres.
const MAX_COLUMN_CM: f64 = 100.0;

fn edit_table(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let id = table_id(doc, args.required_str("table")?)?;
    let table = doc.table(id).expect("table_id checks it").clone();
    let (rows, columns) = (table.rows.len(), table.columns.len());
    // Rows that were taken out while changes were tracked are still in the
    // document's own table.
    let shown: Vec<LineId> = table.rows.iter().map(|row| row.id).collect();
    let whole_row = move |tx: &Tx, row| match tx.doc().table(id) {
        Some(whole) => tracked::whole_row(whole, &shown, row),
        None => row,
    };
    let action = args.required_str("action")?;
    let edit = match action {
        "insert_rows" | "insert_columns" => {
            let is_rows = action == "insert_rows";
            let len = if is_rows { rows } else { columns };
            let at = args.integer("at", 0, len as u64)?.unwrap_or(len as u64) as usize;
            let count = args.integer("count", 1, 100)?.unwrap_or(1) as usize;
            if len + count > MAX_TABLE_SIZE {
                return Err(ToolError::new(format!(
                    "A table has at most {MAX_TABLE_SIZE} rows and {MAX_TABLE_SIZE} columns."
                )));
            }
            PreparedEdit::new(move |tx| {
                let new = if is_rows {
                    tx.insert_rows(id, whole_row(tx, at), count)?
                } else {
                    tx.insert_columns(id, at, count)?
                };
                // The paragraph of each new cell, row by row.
                let doc = tracked::seen(tx.doc());
                let grid = doc.table(id).cloned().unwrap_or(table);
                let cells: Vec<Vec<String>> = grid
                    .rows
                    .iter()
                    .filter(|row| !is_rows || new.contains(&row.id))
                    .map(|row| {
                        grid.columns
                            .iter()
                            .filter(|column| is_rows || new.contains(&column.id))
                            .filter_map(|column| {
                                let cell = CellRef {
                                    table: id,
                                    row: row.id,
                                    column: column.id,
                                };
                                doc.cell_blocks(cell).first().map(BlockId::to_string)
                            })
                            .collect()
                    })
                    .collect();
                let mut answer = table_size(&doc, id);
                answer["new_cells"] = json!(cells);
                Ok(answer)
            })
        }
        "delete_rows" | "delete_columns" => {
            let is_rows = action == "delete_rows";
            let len = if is_rows { rows } else { columns };
            let indices = args
                .integer_list("indices", 0, len as u64 - 1)?
                .filter(|indices| !indices.is_empty())
                .ok_or_else(|| {
                    ToolError::new("`indices` is required: the row or column numbers, from 0.")
                })?;
            let ids: Vec<u64> = indices
                .iter()
                .map(|&index| {
                    if is_rows {
                        table.rows[index as usize].id
                    } else {
                        table.columns[index as usize].id
                    }
                })
                .collect();
            PreparedEdit::new(move |tx| {
                let every = if is_rows {
                    table.rows.iter().all(|row| ids.contains(&row.id))
                } else {
                    table.columns.iter().all(|column| ids.contains(&column.id))
                };
                if every {
                    tx.remove_table(id)?;
                    return Ok(json!({ "deleted_table": id.to_string() }));
                }
                if is_rows {
                    tx.remove_rows(id, &ids)?;
                } else {
                    tx.remove_columns(id, &ids)?;
                }
                Ok(size_now(tx, id))
            })
        }
        "set_header_rows" => {
            let count = args
                .integer("header_rows", 0, rows as u64)?
                .ok_or_else(|| {
                    ToolError::new(
                        "`header_rows` is required: how many rows at the top are headings.",
                    )
                })? as usize;
            PreparedEdit::new(move |tx| {
                let count = whole_row(tx, count);
                tx.update_table(id, |grid| {
                    for (index, row) in grid.rows.iter_mut().enumerate() {
                        row.header = index < count;
                    }
                })?;
                Ok(size_now(tx, id))
            })
        }
        "set_borders" => {
            let borders = args
                .bool("borders")?
                .ok_or_else(|| ToolError::new("`borders` is required: true or false."))?;
            PreparedEdit::new(move |tx| {
                tx.update_table(id, |grid| grid.borders = borders)?;
                Ok(size_now(tx, id))
            })
        }
        "set_column_widths" => {
            let widths = args
                .number_list("widths_cm")?
                .ok_or_else(|| ToolError::new("`widths_cm` is required."))?;
            if widths.len() != columns {
                return Err(ToolError::new(format!(
                    "`widths_cm` must give all {columns} columns a width."
                )));
            }
            if widths.iter().any(|w| !(0.2..=MAX_COLUMN_CM).contains(w)) {
                return Err(ToolError::new(format!(
                    "Each width must be from 0.2 to {MAX_COLUMN_CM} cm."
                )));
            }
            PreparedEdit::new(move |tx| {
                tx.update_table(id, |grid| {
                    for (column, width) in grid.columns.iter_mut().zip(&widths) {
                        column.width = *width as f32 * POINTS_PER_CM;
                    }
                })?;
                Ok(size_now(tx, id))
            })
        }
        "merge_cells" => {
            let span = |name: &str, len: usize| -> Result<std::ops::Range<usize>, ToolError> {
                let pair = args
                    .integer_list(name, 0, len as u64 - 1)?
                    .filter(|pair| pair.len() == 2 && pair[0] <= pair[1])
                    .ok_or_else(|| {
                        ToolError::new(format!(
                            "`{name}` is required: the first and last index, from 0, such as [0, 1]."
                        ))
                    })?;
                Ok(pair[0] as usize..pair[1] as usize + 1)
            };
            let (merge_rows, merge_columns) = (span("rows", rows)?, span("columns", columns)?);
            if merge_rows.len() * merge_columns.len() < 2 {
                return Err(ToolError::new("Give at least two cells to merge."));
            }
            PreparedEdit::new(move |tx| {
                let (first, last) = (merge_rows.start, merge_rows.end - 1);
                let merge_rows = whole_row(tx, first)..whole_row(tx, last) + 1;
                // What is in rows taken out in between is not to come back
                // with the merged cell.
                let blocks = tx.doc().table_blocks(id).unwrap_or_default();
                let blocks = tx.doc().blocks()[blocks].iter();
                let gone = blocks.filter(|block| !tx.doc().shows(block.id, View::Final));
                let gone: Vec<BlockId> = gone.map(|block| block.id).collect();
                let cell = tx.merge_cells(id, merge_rows, merge_columns)?;
                for block in tx.doc().cell_blocks(cell) {
                    if gone.contains(&block) {
                        tx.remove_block(block)?;
                    }
                }
                let mut answer = size_now(tx, id);
                answer["merged_cell"] = json!(id_strings(&tx.doc().cell_blocks(cell)));
                Ok(answer)
            })
        }
        "split_cell" => {
            let row = args.integer("row", 0, rows as u64 - 1)?;
            let column = args.integer("column", 0, columns as u64 - 1)?;
            let (Some(row), Some(column)) = (row, column) else {
                return Err(ToolError::new(
                    "`row` and `column` are required: a cell of the merged cell, from 0.",
                ));
            };
            let (area_rows, area_columns) = table.area_at(row as usize, column as usize);
            if area_rows.len() * area_columns.len() < 2 {
                return Err(ToolError::new("That cell is not a merged cell."));
            }
            PreparedEdit::new(move |tx| {
                let row = whole_row(tx, row as usize);
                tx.split_cell(id, row, column as usize)?;
                Ok(size_now(tx, id))
            })
        }
        "delete" => PreparedEdit::new(move |tx| {
            tx.remove_table(id)?;
            Ok(json!({ "deleted_table": id.to_string() }))
        }),
        other => {
            return Err(ToolError::new(format!(
                "Unknown action `{other}`; use insert_rows, insert_columns, delete_rows, delete_columns, merge_cells, split_cell, set_header_rows, set_borders, set_column_widths or delete."
            )));
        }
    };
    Ok(edit)
}

/// The same as an edit has left it.
fn size_now(tx: &Tx, id: TableId) -> Value {
    table_size(&tracked::seen(tx.doc()), id)
}

/// A table's id, size, heading rows and column widths.
pub(super) fn table_size(doc: &Document, id: TableId) -> Value {
    let Some(table) = doc.table(id) else {
        return json!({ "table": id.to_string() });
    };
    json!({
        "table": id.to_string(),
        "rows": table.rows.len(),
        "columns": table.columns.len(),
        "header_rows": table.rows.iter().take_while(|row| row.header).count(),
        "borders": table.borders,
        "column_widths_cm": table.columns.iter().map(|c| cm(c.width)).collect::<Vec<_>>(),
    })
}
