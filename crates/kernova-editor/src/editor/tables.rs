//! Tables: inserting and changing them, their cells and their column edges.

use super::{EditKind, Editor, Selection, input::delete_selection};
use crate::layout;
use gpui_kit::{Context, Pixels, Point, Window, px};
use kernova_document::{CellRef, Paragraph, Position, TableDef, TableId, Tx, View};

/// The cell the cursor is in, and its table's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TablePlace {
    pub table: TableId,
    pub row: usize,
    pub column: usize,
    pub rows: usize,
    pub columns: usize,
    /// Whether the cursor's row is a heading row.
    pub header: bool,
    pub borders: bool,
    /// Whether the selection reaches over more than one cell of the table,
    /// which can then be merged.
    pub spans_cells: bool,
    /// Whether the cursor is in a merged cell, which can be split.
    pub merged: bool,
}

/// A change to the table the selection is in, for its rows and columns: the
/// ones the selection spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableCommand {
    InsertRowAbove,
    InsertRowBelow,
    InsertColumnLeft,
    InsertColumnRight,
    DeleteRows,
    DeleteColumns,
    DeleteTable,
    /// Makes the rows heading rows, or ordinary ones if they all are.
    ToggleHeaderRows,
    ToggleBorders,
    /// Merges the cells the selection reaches over into one.
    MergeCells,
    /// Splits the merged cell at the cursor back into its cells.
    SplitCell,
}

/// The right edge of a table column, which can be dragged to make the
/// column wider or narrower.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ColumnBorder {
    pub(super) table: TableId,
    /// The column, by index, whose right edge it is.
    pub(super) column: usize,
    pub(super) page: usize,
    /// The edge's place from its page's left edge, and the top and bottom of
    /// the table on the page, at 100%.
    pub(super) x: Pixels,
    pub(super) top: Pixels,
    pub(super) bottom: Pixels,
}

/// The narrowest a column can be dragged, in points: half a centimetre.
const MIN_COLUMN_PT: f32 = 72.0 / 2.54 * 0.5;

impl Editor {
    /// The table column edge at a point in window coordinates: the right
    /// edge of a cell within three pixels of it.
    pub(super) fn column_border_at(&self, at: Point<Pixels>) -> Option<ColumnBorder> {
        let layout = self.layout.as_ref()?;
        let (page, at) = self.on_page(layout, self.to_content(at));
        let near = px(3.) / self.zoom;
        let text = self.text_view()?;
        let (cells, corner) = text.cells(page);
        let at = at - corner;
        let cell = cells.iter().find(|cell| {
            at.y >= cell.bounds.top()
                && at.y <= cell.bounds.bottom()
                && (at.x - cell.bounds.right()).abs() <= near
        })?;
        let (top, bottom) = cells.iter().filter(|other| other.table == cell.table).fold(
            (cell.bounds.top(), cell.bounds.bottom()),
            |(top, bottom), other| {
                (
                    top.min(other.bounds.top()),
                    bottom.max(other.bounds.bottom()),
                )
            },
        );
        Some(ColumnBorder {
            table: cell.table,
            column: cell.column + cell.column_span - 1,
            page,
            x: corner.x + cell.bounds.right(),
            top: corner.y + top,
            bottom: corner.y + bottom,
        })
    }

    /// Moves a column edge by `delta`, at 100%: the column and the one after
    /// it share the change, or the last column takes it alone.
    pub(super) fn resize_column(
        &mut self,
        border: ColumnBorder,
        delta: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(table) = self.doc.table(border.table) else {
            return;
        };
        // Tables wider than the text between the margins are drawn smaller.
        let content = self.text_width();
        let fit = (content / table.width()).min(1.0);
        let points = f32::from(delta) / (layout::PX_PER_PT * fit);
        let mut widths: Vec<f32> = table.columns.iter().map(|column| column.width).collect();
        let column = border.column;
        if column >= widths.len() || points.abs() < 0.1 {
            return;
        }
        if column + 1 < widths.len() {
            let points = points
                .max(MIN_COLUMN_PT - widths[column])
                .min(widths[column + 1] - MIN_COLUMN_PT);
            widths[column] += points;
            widths[column + 1] -= points;
        } else {
            widths[column] = (widths[column] + points).max(MIN_COLUMN_PT);
        }
        let id = border.table;
        self.edit(EditKind::Untracked, window, cx, move |tx, selection| {
            tx.update_table(id, |grid| {
                for (column, width) in grid.columns.iter_mut().zip(&widths) {
                    column.width = *width;
                }
            })?;
            Ok(selection)
        });
    }

    /// Whether two positions are in different table cells, or one in a
    /// table and the other not: Backspace and Delete do not join them.
    pub(super) fn crosses_cells(&self, a: Position, b: Position) -> bool {
        let cell = |at: Position| self.doc.paragraph(at.block).and_then(|p| p.cell);
        cell(a) != cell(b)
    }

    /// Removes the empty paragraph at `at` that stands beside a table, as
    /// Backspace or Delete there does, and moves the cursor to `to`, into
    /// the table. A paragraph with text, in a cell or the last one, stays.
    pub(super) fn remove_empty_beside_table(
        &mut self,
        at: Position,
        to: Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let removable = self
            .doc
            .paragraph(at.block)
            .is_some_and(|p| p.is_empty() && p.cell.is_none())
            && self
                .text_blocks()
                .last()
                .is_some_and(|last| last.id != at.block);
        if removable {
            self.edit(EditKind::Other, window, cx, |tx, _| {
                tx.remove_block(at.block)?;
                Ok(Selection::collapsed(to))
            });
        }
    }

    /// Selects the text of the next or previous cell, as Tab and Shift+Tab
    /// do in a table. Tab in the last cell adds a row. False outside tables.
    pub(super) fn move_to_cell(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.commit_composition();
        let head = self.selection.head;
        let Some(cell) = self.doc.paragraph(head.block).and_then(|p| p.cell) else {
            return false;
        };
        let Some(table) = self.doc.table(cell.table).cloned() else {
            return false;
        };
        let cells: Vec<CellRef> = table.cells(cell.table).collect();
        let Some(index) = cells.iter().position(|other| *other == cell) else {
            return false;
        };
        if forward && index + 1 == cells.len() {
            self.edit(EditKind::Other, window, cx, |tx, _| {
                let rows = tx.insert_rows(cell.table, table.rows.len(), 1)?;
                let first = CellRef {
                    table: cell.table,
                    row: rows[0],
                    column: table.columns[0].id,
                };
                let block = tx.doc().cell_blocks(first)[0];
                Ok(Selection::collapsed(Position::new(block, 0)))
            });
            return true;
        }
        let Some(target) = (if forward {
            Some(index + 1)
        } else {
            index.checked_sub(1)
        }) else {
            return true;
        };
        let Some(&target) = cells.get(target) else {
            return true;
        };
        let blocks = self.doc.cell_blocks(target);
        let (Some(&first), Some(&last)) = (blocks.first(), blocks.last()) else {
            return true;
        };
        let end = self.doc.paragraph(last).map_or(0, Paragraph::len);
        let selection = Selection {
            anchor: Position::new(first, 0),
            head: Position::new(last, end),
            upstream: false,
        };
        self.select(selection, window, cx);
        true
    }

    /// Inserts an empty table of `rows` by `columns` in place of the
    /// selection, as wide as the text between the margins, and puts the
    /// cursor in its first cell. Nothing happens in a table.
    pub fn insert_table(
        &mut self,
        rows: usize,
        columns: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let width = self.text_width();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let (_, first) = tx.insert_table(at, TableDef::new(rows, columns, width))?;
            Ok(Selection::collapsed(first))
        });
    }

    /// Changes the table the selection is in. Nothing happens outside one.
    pub fn table_command(
        &mut self,
        command: TableCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (start, end) = self.ordered_selection();
        let cell_at = |at: Position| self.doc.paragraph(at.block).and_then(|p| p.cell);
        let Some(first) = cell_at(start) else {
            return;
        };
        let id = first.table;
        let last = cell_at(end)
            .filter(|cell| cell.table == id)
            .unwrap_or(first);
        let Some(table) = self.doc.table(id).cloned() else {
            return;
        };
        let (Some((row0, column0)), Some((row1, column1))) =
            (table.cell_index(first), table.cell_index(last))
        else {
            return;
        };
        // The rows and columns the selected cells take, merged ones whole.
        let (first_rows, first_columns) = table.area_at(row0, column0);
        let (last_rows, last_columns) = table.area_at(row1, column1);
        let rows = first_rows.start.min(last_rows.start)..first_rows.end.max(last_rows.end);
        let columns =
            first_columns.start.min(last_columns.start)..first_columns.end.max(last_columns.end);
        let row_ids: Vec<u64> = table.rows[rows.clone()].iter().map(|r| r.id).collect();
        let column_ids: Vec<u64> = table.columns[columns.clone()]
            .iter()
            .map(|c| c.id)
            .collect();
        // The start of a cell after the change, or of what is there now.
        let start_of = |tx: &Tx<'_>, row: usize, column: usize| -> Position {
            let grid = tx.doc().table(id);
            let cell = grid.and_then(|grid| {
                let row = row.min(grid.rows.len().checked_sub(1)?);
                let column = column.min(grid.columns.len().checked_sub(1)?);
                grid.anchor(grid.cell_at(id, row, column)?)
            });
            match cell.and_then(|cell| tx.doc().cell_blocks(cell).first().copied()) {
                Some(block) => Position::new(block, 0),
                None => tx.doc().start(),
            }
        };
        let is_tracked = match command {
            TableCommand::InsertRowAbove
            | TableCommand::InsertRowBelow
            | TableCommand::DeleteRows
            | TableCommand::DeleteTable => true,
            TableCommand::DeleteColumns => column_ids.len() == table.columns.len(),
            TableCommand::InsertColumnLeft
            | TableCommand::InsertColumnRight
            | TableCommand::ToggleHeaderRows
            | TableCommand::ToggleBorders
            | TableCommand::MergeCells
            | TableCommand::SplitCell => false,
        };
        let kind = match is_tracked {
            true => EditKind::Other,
            false => EditKind::Untracked,
        };
        self.edit(kind, window, cx, move |tx, selection| {
            Ok(match command {
                TableCommand::InsertRowAbove => {
                    tx.insert_rows(id, rows.start, rows.len())?;
                    Selection::collapsed(start_of(tx, rows.start, column0))
                }
                TableCommand::InsertRowBelow => {
                    tx.insert_rows(id, rows.end, rows.len())?;
                    Selection::collapsed(start_of(tx, rows.end, column0))
                }
                TableCommand::InsertColumnLeft => {
                    tx.insert_columns(id, columns.start, columns.len())?;
                    Selection::collapsed(start_of(tx, row0, columns.start))
                }
                TableCommand::InsertColumnRight => {
                    tx.insert_columns(id, columns.end, columns.len())?;
                    Selection::collapsed(start_of(tx, row0, columns.end))
                }
                TableCommand::DeleteRows if row_ids.len() == table.rows.len() => {
                    Selection::collapsed(tx.remove_table(id)?)
                }
                TableCommand::DeleteRows => {
                    tx.remove_rows(id, &row_ids)?;
                    // Rows that are only marked as taken out are still there.
                    let grid = tx.doc().table(id);
                    let left = grid.and_then(|grid| {
                        let is_left = |row: &usize| grid.rows[*row].is_shown(View::Final);
                        let mut below = rows.start.min(grid.rows.len())..grid.rows.len();
                        let above = || (0..rows.start.min(grid.rows.len())).rfind(is_left);
                        below.find(is_left).or_else(above)
                    });
                    Selection::collapsed(start_of(tx, left.unwrap_or(rows.start), column0))
                }
                TableCommand::DeleteColumns if column_ids.len() == table.columns.len() => {
                    Selection::collapsed(tx.remove_table(id)?)
                }
                TableCommand::DeleteColumns => {
                    tx.remove_columns(id, &column_ids)?;
                    Selection::collapsed(start_of(tx, row0, columns.start))
                }
                TableCommand::DeleteTable => Selection::collapsed(tx.remove_table(id)?),
                TableCommand::ToggleHeaderRows => {
                    let all = table.rows[rows.clone()].iter().all(|row| row.header);
                    tx.update_table(id, |grid| {
                        for row in &mut grid.rows[rows.clone()] {
                            row.header = !all;
                        }
                    })?;
                    selection
                }
                TableCommand::ToggleBorders => {
                    tx.update_table(id, |grid| grid.borders = !grid.borders)?;
                    selection
                }
                TableCommand::MergeCells => {
                    tx.merge_cells(id, rows.clone(), columns.clone())?;
                    Selection::collapsed(start_of(tx, rows.start, columns.start))
                }
                TableCommand::SplitCell => {
                    tx.split_cell(id, row0, column0)?;
                    Selection::collapsed(start_of(tx, row0, column0))
                }
            })
        });
    }
}
