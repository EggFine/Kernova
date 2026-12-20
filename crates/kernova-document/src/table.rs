//! Tables.
//!
//! A table is not a block of its own. Its cells hold ordinary paragraphs,
//! each marked with the [`CellRef`] of its cell, and the table's
//! [`TableDef`] gives its grid of rows and columns. The paragraphs of a
//! table stand together in the document, cell by cell in reading order
//! (each row from left to right, rows from top to bottom), and every cell
//! has at least one paragraph. [`Document::edit`](crate::Document::edit)
//! refuses an edit that would break this.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Identifier of a table in [`Document::tables`](crate::Document::tables).
/// Displayed and parsed as `t<number>`, for example `t2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TableId(pub u32);

impl fmt::Display for TableId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "t{}", self.0)
    }
}

impl FromStr for TableId {
    type Err = std::num::ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.strip_prefix('t').unwrap_or(s).parse().map(TableId)
    }
}

/// The cell a paragraph is in: its table, and the ids of the cell's row and
/// column in the table's [`TableDef`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CellRef {
    pub table: TableId,
    pub row: u32,
    pub column: u32,
}

/// A column of a table.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableColumn {
    /// Named by the [`CellRef`]s of the column's cells; unique among the
    /// table's columns.
    pub id: u32,
    /// Width in points.
    pub width: f32,
}

/// A row of a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableRow {
    /// Named by the [`CellRef`]s of the row's cells; unique among the
    /// table's rows.
    pub id: u32,
    /// A heading row, which Word repeats at the top of each page the table
    /// runs onto, and Markdown writes as the table's header.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub header: bool,
}

/// A table's grid. Rows and columns have ids of their own, so that adding or
/// removing one leaves the cells of the others as they are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableDef {
    pub columns: Vec<TableColumn>,
    pub rows: Vec<TableRow>,
    /// Lines around every cell. Without them the editor shows faint grid
    /// lines that are not printed.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub borders: bool,
}

fn yes() -> bool {
    true
}

/// The largest number of rows or columns a table can have.
pub const MAX_TABLE_SIZE: usize = 1000;

impl TableDef {
    /// A table with borders of `rows` by `columns` cells, whose columns share
    /// `width` points equally.
    pub fn new(rows: usize, columns: usize, width: f32) -> Self {
        let columns = columns.max(1);
        let column_width = width / columns as f32;
        TableDef {
            columns: (0..columns)
                .map(|id| TableColumn {
                    id: id as u32,
                    width: column_width,
                })
                .collect(),
            rows: (0..rows.max(1))
                .map(|id| TableRow {
                    id: id as u32,
                    header: false,
                })
                .collect(),
            borders: true,
        }
    }

    /// The table's width in points.
    pub fn width(&self) -> f32 {
        self.columns.iter().map(|column| column.width).sum()
    }

    pub fn row_index(&self, id: u32) -> Option<usize> {
        self.rows.iter().position(|row| row.id == id)
    }

    pub fn column_index(&self, id: u32) -> Option<usize> {
        self.columns.iter().position(|column| column.id == id)
    }

    /// The row and column index of a cell of this table.
    pub fn cell_index(&self, cell: CellRef) -> Option<(usize, usize)> {
        Some((self.row_index(cell.row)?, self.column_index(cell.column)?))
    }

    /// The cell at a row and column index of the table `table`, this one.
    pub fn cell_at(&self, table: TableId, row: usize, column: usize) -> Option<CellRef> {
        Some(CellRef {
            table,
            row: self.rows.get(row)?.id,
            column: self.columns.get(column)?.id,
        })
    }

    /// Every cell of the table in reading order.
    pub fn cells(&self, table: TableId) -> impl Iterator<Item = CellRef> + '_ {
        self.rows.iter().flat_map(move |row| {
            self.columns.iter().map(move |column| CellRef {
                table,
                row: row.id,
                column: column.id,
            })
        })
    }

    /// An id for a new row.
    pub fn next_row_id(&self) -> u32 {
        self.rows.iter().map(|row| row.id + 1).max().unwrap_or(0)
    }

    /// An id for a new column.
    pub fn next_column_id(&self) -> u32 {
        self.columns
            .iter()
            .map(|column| column.id + 1)
            .max()
            .unwrap_or(0)
    }

    /// Whether the grid is usable: some rows and columns, not too many, ids
    /// unique and widths positive.
    pub fn is_valid(&self) -> bool {
        let unique = |ids: Vec<u32>| {
            let mut sorted = ids.clone();
            sorted.sort_unstable();
            sorted.dedup();
            sorted.len() == ids.len()
        };
        !self.rows.is_empty()
            && !self.columns.is_empty()
            && self.rows.len() <= MAX_TABLE_SIZE
            && self.columns.len() <= MAX_TABLE_SIZE
            && unique(self.rows.iter().map(|row| row.id).collect())
            && unique(self.columns.iter().map(|column| column.id).collect())
            && self
                .columns
                .iter()
                .all(|column| column.width.is_finite() && column.width > 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_through_text() {
        assert_eq!(TableId(3).to_string(), "t3");
        assert_eq!("t3".parse::<TableId>(), Ok(TableId(3)));
        assert!("tx".parse::<TableId>().is_err());
    }

    #[test]
    fn new_tables_share_the_width_and_list_cells_in_reading_order() {
        let table = TableDef::new(2, 3, 300.0);
        assert!(table.is_valid());
        assert_eq!(table.width(), 300.0);
        let cells: Vec<(u32, u32)> = table
            .cells(TableId(1))
            .map(|cell| (cell.row, cell.column))
            .collect();
        assert_eq!(cells, [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)]);
        assert_eq!(table.next_row_id(), 2);
        assert_eq!(table.next_column_id(), 3);
        let json = serde_json::to_string(&table).unwrap();
        assert!(!json.contains("borders"), "{json}");
        assert_eq!(serde_json::from_str::<TableDef>(&json).unwrap(), table);
    }

    #[test]
    fn grids_without_cells_or_with_repeated_ids_are_not_valid() {
        let mut table = TableDef::new(1, 2, 100.0);
        table.columns[1].id = 0;
        assert!(!table.is_valid());
        let mut table = TableDef::new(1, 1, 100.0);
        table.rows.clear();
        assert!(!table.is_valid());
        let mut table = TableDef::new(1, 1, 100.0);
        table.columns[0].width = 0.0;
        assert!(!table.is_valid());
    }
}
