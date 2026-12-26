//! Tables.
//!
//! A table is not a block of its own. Its cells hold ordinary paragraphs,
//! each marked with the [`CellRef`] of its cell, and the table's
//! [`TableDef`] gives its grid of rows and columns. The paragraphs of a
//! table stand together in the document, cell by cell in reading order
//! (each row from left to right, rows from top to bottom), and every cell
//! has at least one paragraph. [`Document::edit`](crate::Document::edit)
//! refuses an edit that would break this.

use crate::step::{Lines, Setting};
use crate::{EditError, Rare, TrackedRow};
use kernova_history::{Change, make};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::str::FromStr;

/// Identifier of a table in [`Document::tables`](crate::Document::tables).
/// Displayed and parsed as `t<number>`, for example `t2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TableId(pub u64);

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

/// Names a row or a column of a table; unique among the table's rows, or its
/// columns.
pub type LineId = u64;

/// The cell a paragraph is in: its table, and the ids of the cell's row and
/// column in the table's [`TableDef`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CellRef {
    pub table: TableId,
    pub row: LineId,
    pub column: LineId,
}

/// A column of a table.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableColumn {
    /// Named by the [`CellRef`]s of the column's cells; unique among the
    /// table's columns.
    pub id: LineId,
    /// Width in points.
    pub width: f32,
}

/// A row of a table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableRow {
    /// Named by the [`CellRef`]s of the row's cells; unique among the
    /// table's rows.
    pub id: LineId,
    /// A heading row, which Word repeats at the top of each page the table
    /// runs onto, and Markdown writes as the table's header.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub header: bool,
    /// Who put the row in or took it out while changes were tracked.
    #[serde(default, skip_serializing_if = "Rare::is_empty")]
    pub tracked: Rare<TrackedRow>,
}

impl TableRow {
    /// A plain row.
    pub fn new(id: LineId) -> Self {
        TableRow {
            id,
            ..TableRow::default()
        }
    }
}

/// Cells merged into one: the cell at `row` and `column` (ids) takes the
/// place of `rows` rows and `columns` columns from it. The others are
/// covered: they have no paragraphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellMerge {
    pub row: LineId,
    pub column: LineId,
    pub rows: u32,
    pub columns: u32,
}

/// A rectangle of a table's grid, as ranges of row and column indices.
pub type Area = (Range<usize>, Range<usize>);

/// A single column of vertical text anchored outside the left text margin.
/// Offsets are in points from the page's left and top text margins.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MarginTable {
    pub x: f32,
    pub y: f32,
}

/// A table's grid. Rows and columns have ids of their own, so that adding or
/// removing one leaves the cells of the others as they are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin: Option<MarginTable>,
    pub columns: Vec<TableColumn>,
    pub rows: Vec<TableRow>,
    /// Lines around every cell. Without them the editor shows faint grid
    /// lines that are not printed.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub borders: bool,
    /// Merged cells, which do not overlap.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merges: Vec<CellMerge>,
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
            margin: None,
            columns: (0..columns)
                .map(|id| TableColumn {
                    id: id as LineId,
                    width: column_width,
                })
                .collect(),
            rows: (0..rows.max(1))
                .map(|id| TableRow::new(id as LineId))
                .collect(),
            borders: true,
            merges: Vec::new(),
        }
    }

    /// The table's width in points.
    pub fn width(&self) -> f32 {
        self.columns.iter().map(|column| column.width).sum()
    }

    pub fn row_index(&self, id: LineId) -> Option<usize> {
        self.rows.iter().position(|row| row.id == id)
    }

    pub fn column_index(&self, id: LineId) -> Option<usize> {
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

    /// Every cell of the table in reading order, without those covered by a
    /// merged cell: the cells that hold paragraphs.
    pub fn cells(&self, table: TableId) -> impl Iterator<Item = CellRef> + '_ {
        let grid = std::rc::Rc::new(self.area_grid());
        self.rows.iter().enumerate().flat_map(move |(r, row)| {
            let grid = grid.clone();
            self.columns
                .iter()
                .enumerate()
                .filter(move |(c, _)| !grid.is_covered(r, *c))
                .map(move |(_, column)| CellRef {
                    table,
                    row: row.id,
                    column: column.id,
                })
        })
    }

    /// The merged cells as areas of the grid, skipping any whose cell is
    /// gone.
    pub fn areas(&self) -> Vec<Area> {
        if self.merges.is_empty() {
            return Vec::new();
        }
        let (rows, columns) = self.index_maps();
        self.merges
            .iter()
            .filter_map(|merge| {
                let row = *rows.get(&merge.row)?;
                let column = *columns.get(&merge.column)?;
                Some((
                    row..row + merge.rows as usize,
                    column..column + merge.columns as usize,
                ))
            })
            .collect()
    }

    /// Sets the merged cells from areas of the grid, leaving out those of
    /// one cell or reaching past it. They are kept in reading order.
    pub fn set_areas(&mut self, areas: impl IntoIterator<Item = Area>) {
        let mut areas: Vec<Area> = areas
            .into_iter()
            .filter(|(rows, columns)| {
                rows.len() * columns.len() > 1
                    && rows.end <= self.rows.len()
                    && columns.end <= self.columns.len()
            })
            .collect();
        areas.sort_by_key(|(rows, columns)| (rows.start, columns.start));
        let merges = areas
            .into_iter()
            .map(|(rows, columns)| CellMerge {
                row: self.rows[rows.start].id,
                column: self.columns[columns.start].id,
                rows: rows.len() as u32,
                columns: columns.len() as u32,
            })
            .collect();
        self.merges = merges;
    }

    /// The index of each row id and of each column id.
    fn index_maps(&self) -> (HashMap<LineId, usize>, HashMap<LineId, usize>) {
        let rows = self.rows.iter().enumerate().map(|(i, row)| (row.id, i));
        let columns = self.columns.iter().enumerate();
        (
            rows.rev().collect(),
            columns.map(|(i, column)| (column.id, i)).rev().collect(),
        )
    }

    /// Where the merged cells are, worked out once for the whole grid. Use
    /// it rather than [`TableDef::area_at`] to look up many cells: each
    /// lookup is then quick however many cells are merged.
    pub fn area_grid(&self) -> AreaGrid {
        AreaGrid::new(self)
    }

    /// The area the cell at a row and column index takes: its merged cell's,
    /// or its own. To look up many cells, use [`TableDef::area_grid`].
    pub fn area_at(&self, row: usize, column: usize) -> Area {
        self.areas()
            .into_iter()
            .find(|(rows, columns)| rows.contains(&row) && columns.contains(&column))
            .unwrap_or((row..row + 1, column..column + 1))
    }

    /// Whether the cell at a row and column index is covered by a merged
    /// cell, and so has no paragraphs.
    pub fn is_covered(&self, row: usize, column: usize) -> bool {
        covered_in(&self.areas(), row, column)
    }

    /// The cell that holds the paragraphs of `cell`'s place: the merged
    /// cell covering it, or itself.
    pub fn anchor(&self, cell: CellRef) -> Option<CellRef> {
        let (row, column) = self.cell_index(cell)?;
        let (rows, columns) = self.area_at(row, column);
        self.cell_at(cell.table, rows.start, columns.start)
    }

    /// Like [`TableDef::anchor`], with the grid's merged cells worked out
    /// already, for looking up many cells.
    pub fn anchor_in(&self, grid: &AreaGrid, cell: CellRef) -> Option<CellRef> {
        let (row, column) = grid.cell_index(cell)?;
        let (rows, columns) = grid.area_at(row, column);
        self.cell_at(cell.table, rows.start, columns.start)
    }

    /// The grid with `ids` new rows before the row at `index`. A merged cell
    /// they go through grows.
    pub fn with_rows_inserted(&self, index: usize, ids: &[LineId]) -> TableDef {
        let mut grid = self.clone();
        let areas = self.areas();
        let rows = ids.iter().map(|&id| TableRow::new(id));
        grid.rows.splice(index..index, rows);
        let n = ids.len();
        grid.set_areas(
            areas
                .into_iter()
                .map(|(rows, columns)| (insert_into(rows, index, n), columns)),
        );
        grid
    }

    /// The grid with `ids` new columns of `width` points before the column
    /// at `index`. A merged cell they go through grows.
    pub fn with_columns_inserted(&self, index: usize, ids: &[LineId], width: f32) -> TableDef {
        let mut grid = self.clone();
        let areas = self.areas();
        let columns = ids.iter().map(|&id| TableColumn { id, width });
        grid.columns.splice(index..index, columns);
        let n = ids.len();
        grid.set_areas(
            areas
                .into_iter()
                .map(|(rows, columns)| (rows, insert_into(columns, index, n))),
        );
        grid
    }

    /// The grid without the rows `ids`. A merged cell shrinks, or goes with
    /// its last row.
    pub fn with_rows_removed(&self, ids: &[LineId]) -> TableDef {
        let mut grid = self.clone();
        let areas = self.areas();
        let keep: Vec<bool> = self.rows.iter().map(|row| !ids.contains(&row.id)).collect();
        grid.rows.retain(|row| !ids.contains(&row.id));
        grid.set_areas(
            areas
                .into_iter()
                .filter_map(|(rows, columns)| Some((remove_from(rows, &keep)?, columns))),
        );
        grid
    }

    /// The grid without the columns `ids`. A merged cell shrinks, or goes
    /// with its last column.
    pub fn with_columns_removed(&self, ids: &[LineId]) -> TableDef {
        let mut grid = self.clone();
        let areas = self.areas();
        let keep: Vec<bool> = self
            .columns
            .iter()
            .map(|column| !ids.contains(&column.id))
            .collect();
        grid.columns.retain(|column| !ids.contains(&column.id));
        grid.set_areas(
            areas
                .into_iter()
                .filter_map(|(rows, columns)| Some((rows, remove_from(columns, &keep)?))),
        );
        grid
    }

    /// The area `rows` by `columns` grown to take in whole every merged
    /// cell it touches, as Word merges.
    pub fn whole_area(&self, rows: Range<usize>, columns: Range<usize>) -> Area {
        let (mut rows, mut columns) = (rows, columns);
        let areas = self.areas();
        loop {
            let mut grown = false;
            for (r, c) in &areas {
                let touches = r.start < rows.end
                    && rows.start < r.end
                    && c.start < columns.end
                    && columns.start < c.end;
                let inside = rows.start <= r.start
                    && r.end <= rows.end
                    && columns.start <= c.start
                    && c.end <= columns.end;
                if touches && !inside {
                    rows = rows.start.min(r.start)..rows.end.max(r.end);
                    columns = columns.start.min(c.start)..columns.end.max(c.end);
                    grown = true;
                }
            }
            if !grown {
                return (rows, columns);
            }
        }
    }

    /// The grid with the cells of an area merged into one, taking in whole
    /// the merged cells it touches.
    pub fn with_merged(&self, rows: Range<usize>, columns: Range<usize>) -> TableDef {
        let (rows, columns) = self.whole_area(rows, columns);
        let mut areas: Vec<Area> = self
            .areas()
            .into_iter()
            .filter(|(r, c)| {
                !(rows.start <= r.start
                    && r.end <= rows.end
                    && columns.start <= c.start
                    && c.end <= columns.end)
            })
            .collect();
        areas.push((rows, columns));
        let mut grid = self.clone();
        grid.set_areas(areas);
        grid
    }

    /// The grid with the merged cell at a row and column index split back
    /// into its cells.
    pub fn with_split(&self, row: usize, column: usize) -> TableDef {
        let mut grid = self.clone();
        grid.set_areas(
            self.areas()
                .into_iter()
                .filter(|(rows, columns)| !(rows.contains(&row) && columns.contains(&column))),
        );
        grid
    }

    /// Whether it has no cells, as when one edit added the last columns that
    /// another left and those are taken back.
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty() || self.columns.is_empty()
    }

    /// Whether the grid is usable: some rows and columns, not too many, ids
    /// unique and widths positive.
    pub fn is_valid(&self) -> bool {
        let unique = |ids: Vec<LineId>| {
            let mut sorted = ids.clone();
            sorted.sort_unstable();
            sorted.dedup();
            sorted.len() == ids.len()
        };
        !self.is_empty()
            && self.rows.len() <= MAX_TABLE_SIZE
            && self.columns.len() <= MAX_TABLE_SIZE
            && unique(self.rows.iter().map(|row| row.id).collect())
            && unique(self.columns.iter().map(|column| column.id).collect())
            && self
                .columns
                .iter()
                .all(|column| column.width.is_finite() && column.width > 0.0)
            && self.merges_are_valid()
    }

    /// Whether every merged cell is in the grid, of more than one cell, and
    /// apart from the others.
    fn merges_are_valid(&self) -> bool {
        let areas = self.areas();
        if areas.len() != self.merges.len() {
            return false;
        }
        let fits = |(rows, columns): &Area| {
            rows.len() * columns.len() > 1
                && rows.end <= self.rows.len()
                && columns.end <= self.columns.len()
        };
        areas.iter().all(fits) && !self.area_grid().overlapping
    }
}

/// Changing a grid step by step; see [`Step`](crate::Step). Merged cells are
/// told by the rows and columns they start and end at, so that rows or
/// columns put inside one make it larger.
impl TableDef {
    /// Puts the merged cells in reading order, as two grids with the same
    /// ones are equal.
    pub(crate) fn sort_merges(&mut self) {
        if self.merges.len() < 2 {
            return;
        }
        let (rows, columns) = self.index_maps();
        self.merges.sort_by_key(|merge| {
            let row = rows.get(&merge.row).copied();
            (row, columns.get(&merge.column).copied())
        });
    }

    pub(crate) fn insert_lines(
        &mut self,
        after: Option<LineId>,
        lines: &Lines,
    ) -> Result<(), EditError> {
        let index = self.line_index_after(after, lines)?;
        let ids = lines.ids();
        if ids.iter().any(|id| self.line_index(lines, *id).is_some()) {
            return Err(EditError::Mismatch);
        }
        let areas = self.areas();
        let rows_go_in = match lines {
            Lines::Rows(rows) => {
                self.rows.splice(index..index, rows.iter().cloned());
                true
            }
            Lines::Columns(columns) => {
                self.columns.splice(index..index, columns.iter().copied());
                false
            }
        };
        self.set_areas(areas.into_iter().map(|(rows, columns)| match rows_go_in {
            true => (insert_into(rows, index, ids.len()), columns),
            false => (rows, insert_into(columns, index, ids.len())),
        }));
        Ok(())
    }

    pub(crate) fn delete_lines(
        &mut self,
        after: Option<LineId>,
        lines: &Lines,
    ) -> Result<(), EditError> {
        let start = self.line_index_after(after, lines)?;
        let end = start + lines.ids().len();
        let stand = match lines {
            Lines::Rows(rows) => self.rows.get(start..end) == Some(rows),
            Lines::Columns(columns) => self.columns.get(start..end) == Some(columns),
        };
        let areas = self.areas();
        let along = |area: &Area| match lines {
            Lines::Rows(_) => area.0.clone(),
            Lines::Columns(_) => area.1.clone(),
        };
        let gone = start..end;
        let cut = areas
            .iter()
            .map(along)
            .any(|range| gone.contains(&range.start) || (gone.contains(&(range.end - 1))));
        if !stand || cut {
            return Err(EditError::Mismatch);
        }
        // What is left of an area that has some of the lines inside it.
        let shrink = |range: Range<usize>| {
            let before = |index: usize| index - (index.min(end) - index.min(start));
            before(range.start)..before(range.end)
        };
        match lines {
            Lines::Rows(_) => drop(self.rows.drain(gone)),
            Lines::Columns(_) => drop(self.columns.drain(gone)),
        }
        self.set_areas(areas.into_iter().map(|(rows, columns)| match lines {
            Lines::Rows(_) => (shrink(rows), columns),
            Lines::Columns(_) => (rows, shrink(columns)),
        }));
        Ok(())
    }

    pub(crate) fn apply_setting(&mut self, setting: &Setting) -> bool {
        match setting {
            Setting::Table(_, change) => make(change, self),
            Setting::Row(_, id, change) => {
                let row = self.rows.iter_mut().find(|row| row.id == *id);
                row.is_some_and(|row| make(change, row))
            }
            Setting::Column(_, id, change) => {
                let column = self.columns.iter_mut().find(|column| column.id == *id);
                column.is_some_and(|column| make(change, column))
            }
            Setting::Merge(_, cell, change) => self.set_reach(*cell, change).is_some(),
            _ => false,
        }
    }

    /// The row and column each merged cell ends at, by the row and column it
    /// starts at, in reading order.
    pub(crate) fn reaches(&self) -> Vec<((LineId, LineId), (LineId, LineId))> {
        let areas = self.areas().into_iter();
        areas
            .filter_map(|(rows, columns)| {
                let cell = |row: usize, column: usize| {
                    Some((self.rows.get(row)?.id, self.columns.get(column)?.id))
                };
                let first = cell(rows.start, columns.start)?;
                Some((first, cell(rows.end - 1, columns.end - 1)?))
            })
            .collect()
    }

    /// Changes how far the merged cell at a row and column reaches, if it
    /// reaches as far as the change says it did.
    fn set_reach(
        &mut self,
        (row, column): (LineId, LineId),
        change: &Change<Option<(LineId, LineId)>>,
    ) -> Option<()> {
        let start = (self.row_index(row)?, self.column_index(column)?);
        let is_it = |merge: &CellMerge| (merge.row, merge.column) == (row, column);
        let area = |(last_row, last_column): (LineId, LineId)| {
            let end = (self.row_index(last_row)?, self.column_index(last_column)?);
            let fits = end.0 >= start.0 && end.1 >= start.1 && end != start;
            fits.then(|| CellMerge {
                row,
                column,
                rows: (end.0 - start.0 + 1) as u32,
                columns: (end.1 - start.1 + 1) as u32,
            })
        };
        let old = change.old.map(|end| area(end).ok_or(())).transpose().ok()?;
        let new = change.new.map(|end| area(end).ok_or(())).transpose().ok()?;
        if self.merges.iter().find(|merge| is_it(merge)).copied() != old {
            return None;
        }
        self.merges.retain(|merge| !is_it(merge));
        self.merges.extend(new);
        self.sort_merges();
        Some(())
    }

    fn line_index(&self, lines: &Lines, id: LineId) -> Option<usize> {
        match lines {
            Lines::Rows(_) => self.row_index(id),
            Lines::Columns(_) => self.column_index(id),
        }
    }

    fn line_index_after(&self, after: Option<LineId>, lines: &Lines) -> Result<usize, EditError> {
        match after {
            None => Ok(0),
            Some(id) => Ok(self.line_index(lines, id).ok_or(EditError::Mismatch)? + 1),
        }
    }
}

/// Where a table's merged cells are, from [`TableDef::area_grid`]: for each
/// cell of the grid, the merged cell that covers it, so that looking up
/// every cell of a table takes time in proportion to its size.
#[derive(Clone, Debug)]
pub struct AreaGrid {
    columns: usize,
    areas: Vec<Area>,
    /// For each cell, row by row, the index in `areas` of the merged cell
    /// covering it, or `u32::MAX` for none.
    cells: Vec<u32>,
    rows_by_id: HashMap<LineId, usize>,
    columns_by_id: HashMap<LineId, usize>,
    /// Whether some merged cells overlap; the first one listed then wins,
    /// as in [`TableDef::area_at`].
    overlapping: bool,
}

impl AreaGrid {
    fn new(table: &TableDef) -> Self {
        let (rows_by_id, columns_by_id) = table.index_maps();
        let areas = table.areas();
        let (row_count, columns) = (table.rows.len(), table.columns.len());
        let mut cells = vec![
            u32::MAX;
            if areas.is_empty() {
                0
            } else {
                row_count * columns
            }
        ];
        let mut overlapping = false;
        for (index, (rows, spanned)) in areas.iter().enumerate() {
            for row in rows.start..rows.end.min(row_count) {
                for column in spanned.start..spanned.end.min(columns) {
                    let cell = &mut cells[row * columns + column];
                    if *cell == u32::MAX {
                        *cell = index as u32;
                    } else {
                        overlapping = true;
                    }
                }
            }
        }
        AreaGrid {
            columns,
            areas,
            cells,
            rows_by_id,
            columns_by_id,
            overlapping,
        }
    }

    /// The area the cell at a row and column index takes: its merged cell's,
    /// or its own.
    pub fn area_at(&self, row: usize, column: usize) -> Area {
        self.merged(row, column)
            .cloned()
            .unwrap_or((row..row + 1, column..column + 1))
    }

    /// Whether the cell at a row and column index is covered by a merged
    /// cell, and so has no paragraphs.
    pub fn is_covered(&self, row: usize, column: usize) -> bool {
        self.merged(row, column)
            .is_some_and(|(rows, columns)| (row, column) != (rows.start, columns.start))
    }

    /// The row and column index of a cell of this table.
    pub fn cell_index(&self, cell: CellRef) -> Option<(usize, usize)> {
        Some((
            *self.rows_by_id.get(&cell.row)?,
            *self.columns_by_id.get(&cell.column)?,
        ))
    }

    fn merged(&self, row: usize, column: usize) -> Option<&Area> {
        if column >= self.columns {
            return None;
        }
        let index = *self.cells.get(row * self.columns + column)?;
        self.areas.get(index as usize)
    }
}

fn covered_in(areas: &[Area], row: usize, column: usize) -> bool {
    areas.iter().any(|(rows, columns)| {
        rows.contains(&row)
            && columns.contains(&column)
            && (row, column) != (rows.start, columns.start)
    })
}

/// A range of indices after `count` are inserted before `index`: it grows
/// if they go inside it, and moves if they go before it.
fn insert_into(range: Range<usize>, index: usize, count: usize) -> Range<usize> {
    if index <= range.start {
        range.start + count..range.end + count
    } else if index < range.end {
        range.start..range.end + count
    } else {
        range
    }
}

/// A range of indices after the indices not kept are removed, or `None` if
/// none of it is kept.
fn remove_from(range: Range<usize>, keep: &[bool]) -> Option<Range<usize>> {
    let before = keep[..range.start].iter().filter(|k| **k).count();
    let kept = keep[range.clone()].iter().filter(|k| **k).count();
    (kept > 0).then_some(before..before + kept)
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
        let cells: Vec<(LineId, LineId)> = table
            .cells(TableId(1))
            .map(|cell| (cell.row, cell.column))
            .collect();
        assert_eq!(cells, [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)]);
        let json = serde_json::to_string(&table).unwrap();
        assert!(!json.contains("borders"), "{json}");
        assert_eq!(serde_json::from_str::<TableDef>(&json).unwrap(), table);
    }

    #[test]
    fn merged_cells_cover_others_and_follow_rows_and_columns() {
        let table = TableDef::new(3, 3, 300.0).with_merged(0..2, 0..2);
        assert!(table.is_valid());
        let cells: Vec<(LineId, LineId)> = table
            .cells(TableId(1))
            .map(|cell| (cell.row, cell.column))
            .collect();
        assert_eq!(cells, [(0, 0), (0, 2), (1, 2), (2, 0), (2, 1), (2, 2)]);
        assert!(table.is_covered(1, 1) && !table.is_covered(0, 0));
        assert_eq!(table.area_at(1, 0), (0..2, 0..2));

        // A row inserted through it makes it taller; one above moves it.
        let taller = table.with_rows_inserted(1, &[7]);
        assert_eq!(taller.areas(), [(0..3, 0..2)]);
        let moved = table.with_rows_inserted(0, &[7]);
        assert_eq!(moved.areas(), [(1..3, 0..2)]);
        // Removing its first row keeps it, from the next row; removing a
        // column leaves a one-column merge.
        assert_eq!(table.with_rows_removed(&[0]).areas(), [(0..1, 0..2)]);
        assert_eq!(table.with_columns_removed(&[0]).areas(), [(0..2, 0..1)]);
        // Removing both of its rows or making it one cell drops it.
        assert!(table.with_rows_removed(&[0, 1]).merges.is_empty());
        assert!(
            table
                .with_rows_removed(&[0])
                .with_columns_removed(&[1])
                .merges
                .is_empty()
        );

        // Merging an area that touches a merged cell takes it in.
        let wider = table.with_merged(1..2, 1..3);
        assert_eq!(wider.areas(), [(0..2, 0..3)]);
        assert!(wider.with_split(1, 2).merges.is_empty());

        let mut overlapping = table.clone();
        overlapping.merges.push(CellMerge {
            row: 1,
            column: 1,
            rows: 2,
            columns: 1,
        });
        assert!(!overlapping.is_valid());
    }

    #[test]
    fn the_area_grid_agrees_with_area_at() {
        let mut table = TableDef::new(6, 5, 300.0);
        // Ids out of order, as after rows and columns are moved.
        table.rows.swap(0, 5);
        table.columns.swap(1, 3);
        table.set_areas([(0..2, 0..2), (2..3, 1..5), (4..6, 4..5)]);
        let grid = table.area_grid();
        for row in 0..6 {
            for column in 0..5 {
                assert_eq!(grid.area_at(row, column), table.area_at(row, column));
                assert_eq!(grid.is_covered(row, column), table.is_covered(row, column));
                let cell = table.cell_at(TableId(1), row, column).unwrap();
                assert_eq!(grid.cell_index(cell), table.cell_index(cell));
                assert_eq!(table.anchor_in(&grid, cell), table.anchor(cell));
            }
        }
        assert_eq!(grid.area_at(9, 9), (9..10, 9..10));
        assert!(table.is_valid());
    }

    #[test]
    fn many_merged_cells_stay_quick() {
        // A row of two-cell merges in each of 1000 rows: checking it, and
        // listing its cells, would take hours cell by cell.
        let mut table = TableDef::new(MAX_TABLE_SIZE, 40, 400.0);
        table.set_areas(
            (0..MAX_TABLE_SIZE)
                .flat_map(|row| (0..20).map(move |pair| (row..row + 1, pair * 2..pair * 2 + 2))),
        );
        assert_eq!(table.merges.len(), 20_000);
        assert!(table.is_valid());
        assert_eq!(table.cells(TableId(1)).count(), 20_000);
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
