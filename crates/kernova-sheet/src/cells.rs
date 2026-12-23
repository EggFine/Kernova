//! Where a sheet keeps its cells.
//!
//! Cells lie row by row in blocks of a few thousand. A block says on which
//! row it starts, so rows put in above it move all of it at once, and
//! copies of a sheet share the blocks until one of them changes a cell
//! there: a copy of a workbook to save in the background costs next to
//! nothing.

use crate::cell::{MAX_COLS, MAX_ROWS};
use crate::{Cell, CellContent, CellRange, CellRef};
use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::sync::{Arc, OnceLock};

/// A block with more cells than this is split in two between rows.
const FULL: usize = 4096;
/// Neighbours with fewer than this between them are put together.
const SMALL: usize = 1024;

/// The cells of a sheet by place, in rows from the top and from left to
/// right in each.
#[derive(Clone, Default)]
pub struct Cells {
    /// In the order of their rows, none empty, their rows not mixed.
    blocks: Vec<Block>,
    len: usize,
}

#[derive(Clone)]
struct Block {
    /// The row its rows are counted from.
    start: u32,
    /// The first and the last of them, here to be found quickly.
    ends: (u32, u32),
    held: Arc<Held>,
}

#[derive(Clone, Default)]
struct Held {
    /// Those that hold a cell, in order.
    rows: Vec<Row>,
    len: usize,
    /// How many of the cells hold a formula.
    formulas: usize,
    /// The first and the last column with a cell, once asked for.
    cols: OnceLock<(u32, u32)>,
}

#[derive(Clone)]
struct Row {
    /// Counted from the block's start.
    row: u32,
    /// By column, in order; never empty.
    cells: Vec<(u32, Cell)>,
}

fn is_formula(cell: &Cell) -> bool {
    matches!(cell.content, CellContent::Formula { .. })
}

impl Held {
    fn of(rows: Vec<Row>) -> Held {
        let cells = || rows.iter().flat_map(|row| &row.cells);
        Held {
            len: cells().count(),
            formulas: cells().filter(|(_, cell)| is_formula(cell)).count(),
            rows,
            cols: OnceLock::new(),
        }
    }

    /// To put cells in or take them out, unlike [`Arc::make_mut`].
    fn reshape(held: &mut Arc<Held>) -> &mut Held {
        let held = Arc::make_mut(held);
        held.cols = OnceLock::new();
        held
    }

    fn cols(&self) -> (u32, u32) {
        *self.cols.get_or_init(|| {
            let ends = self.rows.iter().filter_map(|line| {
                let (first, last) = (line.cells.first()?, line.cells.last()?);
                Some((first.0, last.0))
            });
            let both = ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
            both.unwrap_or_default()
        })
    }

    fn ends(&self) -> (u32, u32) {
        let row = |line: Option<&Row>| line.map_or(0, |line| line.row);
        (row(self.rows.first()), row(self.rows.last()))
    }

    /// The line of a row, by its number in the block. Most often there are
    /// no gaps, so it is looked for there first.
    fn line(&self, row: u32) -> Option<usize> {
        let first = self.rows.first()?.row;
        let guess = row.checked_sub(first)? as usize;
        if self.rows.get(guess).is_some_and(|line| line.row == row) {
            return Some(guess);
        }
        self.rows.binary_search_by_key(&row, |line| line.row).ok()
    }
}

impl Row {
    fn place(&self, col: u32) -> Option<usize> {
        let first = self.cells.first()?.0;
        let guess = col.checked_sub(first)? as usize;
        if self
            .cells
            .get(guess)
            .is_some_and(|(there, _)| *there == col)
        {
            return Some(guess);
        }
        self.cells.binary_search_by_key(&col, |(col, _)| *col).ok()
    }
}

impl Block {
    /// A block of rows counted from `start`.
    fn of(start: u32, rows: Vec<Row>) -> Block {
        let held = Held::of(rows);
        Block {
            start,
            ends: held.ends(),
            held: Arc::new(held),
        }
    }

    fn first(&self) -> u32 {
        self.start + self.ends.0
    }

    fn last(&self) -> u32 {
        self.start + self.ends.1
    }

    /// The part above `row`, counted from the top of the sheet, and the
    /// rest.
    fn split(self, row: u32) -> (Option<Block>, Option<Block>) {
        if self.last() < row {
            return (Some(self), None);
        }
        if self.first() >= row {
            return (None, Some(self));
        }
        let start = self.start;
        let mut held = Arc::unwrap_or_clone(self.held);
        let at = held.rows.partition_point(|line| start + line.row < row);
        let rest = held.rows.split_off(at);
        (
            Some(Block::of(start, held.rows)),
            Some(Block::of(start, rest)),
        )
    }
}

impl Cells {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The block that holds `row`, or the one a cell put on it would go to;
    /// `None` without any.
    fn block_for(&self, row: u32) -> Option<usize> {
        let after = self.blocks.partition_point(|block| block.first() <= row);
        (!self.blocks.is_empty()).then(|| after.saturating_sub(1))
    }

    pub fn get(&self, at: &CellRef) -> Option<&Cell> {
        let block = &self.blocks[self.block_for(at.row)?];
        let row = at.row.checked_sub(block.start)?;
        let line = &block.held.rows[block.held.line(row)?];
        Some(&line.cells[line.place(at.col)?].1)
    }

    /// Changes what a cell holds, keeping count of the formulas.
    pub fn update<T>(&mut self, at: &CellRef, f: impl FnOnce(&mut Cell) -> T) -> Option<T> {
        self.get(at)?;
        let index = self.block_for(at.row)?;
        let block = &mut self.blocks[index];
        let row = at.row - block.start;
        let held = Arc::make_mut(&mut block.held);
        let row = held.line(row)?;
        let place = held.rows[row].place(at.col)?;
        let cell = &mut held.rows[row].cells[place].1;
        let was = usize::from(is_formula(cell));
        let done = f(cell);
        held.formulas = held.formulas + usize::from(is_formula(cell)) - was;
        Some(done)
    }

    /// Puts a cell in, and gives the one that was there.
    pub fn insert(&mut self, at: CellRef, cell: Cell) -> Option<Cell> {
        if self.get(&at).is_some() {
            return self.update(&at, |there| std::mem::replace(there, cell));
        }
        self.len += 1;
        let formulas = usize::from(is_formula(&cell));
        let Some(index) = self.block_for(at.row) else {
            let line = Row {
                row: at.row,
                cells: vec![(at.col, cell)],
            };
            self.blocks.push(Block::of(0, vec![line]));
            return None;
        };
        let block = &mut self.blocks[index];
        if at.row < block.start {
            // Only above the first: the block then starts from the top.
            let held = Arc::make_mut(&mut block.held);
            for line in &mut held.rows {
                line.row += block.start;
            }
            block.ends = held.ends();
            block.start = 0;
        }
        let row = at.row - block.start;
        let held = Held::reshape(&mut block.held);
        held.len += 1;
        held.formulas += formulas;
        match held.rows.binary_search_by_key(&row, |line| line.row) {
            Ok(found) => {
                let cells = &mut held.rows[found].cells;
                let place = cells.partition_point(|(col, _)| *col < at.col);
                cells.insert(place, (at.col, cell));
            }
            Err(place) => held.rows.insert(
                place,
                Row {
                    row,
                    cells: vec![(at.col, cell)],
                },
            ),
        }
        block.ends = held.ends();
        if held.len > FULL && held.rows.len() > 1 {
            self.halve(index);
        }
        None
    }

    /// Splits a block between rows, near half of its cells.
    fn halve(&mut self, index: usize) {
        let block = &self.blocks[index];
        // Rows are put in at the end more than anywhere else: what comes
        // before stays nearly full then.
        let at_end = index + 1 == self.blocks.len();
        let wanted = block.held.len * if at_end { 7 } else { 4 } / 8;
        let mut before = 0;
        let rows = &block.held.rows;
        let split = rows.iter().skip(1).zip(rows).find(|(_, line)| {
            before += line.cells.len();
            before >= wanted
        });
        let row = split.map_or(rows[rows.len() - 1].row, |(next, _)| next.row);
        let row = block.start + row;
        self.split_at(row);
    }

    /// Sees to it that no block has rows on both sides of the line above
    /// `row`, and gives how many blocks are above it.
    fn split_at(&mut self, row: u32) -> usize {
        let index = self.blocks.partition_point(|block| block.last() < row);
        if index < self.blocks.len() && self.blocks[index].first() < row {
            let parts = self.blocks.remove(index).split(row);
            let parts = [parts.0, parts.1].into_iter().flatten();
            self.blocks.splice(index..index, parts);
            return index + 1;
        }
        index
    }

    /// Puts the blocks around a place together while they are small.
    fn tidy(&mut self, index: usize) {
        let mut at = index.saturating_sub(1);
        while at + 1 < self.blocks.len() && at <= index {
            let (one, next) = (&self.blocks[at], &self.blocks[at + 1]);
            if one.held.len + next.held.len > SMALL {
                at += 1;
                continue;
            }
            let next = self.blocks.remove(at + 1);
            let start = self.blocks[at].start;
            let held = Held::reshape(&mut self.blocks[at].held);
            // Rows of the next block may be counted from above this start.
            let by = i64::from(next.start) - i64::from(start);
            for mut line in Arc::unwrap_or_clone(next.held).rows {
                line.row = (i64::from(line.row) + by) as u32;
                held.len += line.cells.len();
                held.formulas += line.cells.iter().filter(|(_, c)| is_formula(c)).count();
                held.rows.push(line);
            }
            self.blocks[at].ends = held.ends();
        }
    }

    pub fn remove(&mut self, at: &CellRef) -> Option<Cell> {
        self.get(at)?;
        let index = self.block_for(at.row)?;
        let block = &mut self.blocks[index];
        let held = Held::reshape(&mut block.held);
        let row = at.row - block.start;
        let row = held.line(row)?;
        let place = held.rows[row].place(at.col)?;
        let cells = &mut held.rows[row].cells;
        let (_, cell) = cells.remove(place);
        if cells.is_empty() {
            held.rows.remove(row);
        }
        held.len -= 1;
        held.formulas -= usize::from(is_formula(&cell));
        block.ends = held.ends();
        self.len -= 1;
        if block.held.len == 0 {
            self.blocks.remove(index);
        }
        Some(cell)
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (CellRef, &Cell)> {
        self.blocks.iter().flat_map(|block| {
            block.held.rows.iter().flat_map(|line| {
                let row = block.start + line.row;
                let cells = line.cells.iter();
                cells.map(move |(col, cell)| (CellRef::new(row, *col), cell))
            })
        })
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = CellRef> {
        self.iter().map(|(at, _)| at)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &Cell> {
        self.iter().map(|(_, cell)| cell)
    }

    /// The cells in a range, row by row.
    pub fn range(&self, range: CellRange) -> impl Iterator<Item = (CellRef, &Cell)> {
        let from = (self.blocks).partition_point(|block| block.last() < range.start.row);
        let blocks = self.blocks[from..].iter();
        blocks
            .take_while(move |block| block.first() <= range.end.row)
            .flat_map(move |block| {
                let rows = &block.held.rows;
                let from = rows.partition_point(|line| block.start + line.row < range.start.row);
                let to = rows.partition_point(|line| block.start + line.row <= range.end.row);
                rows[from..to].iter().flat_map(move |line| {
                    let row = block.start + line.row;
                    let cells = &line.cells;
                    let from = cells.partition_point(|(col, _)| *col < range.start.col);
                    let to = cells.partition_point(|(col, _)| *col <= range.end.col);
                    let cells = cells[from..to].iter();
                    cells.map(move |(col, cell)| (CellRef::new(row, *col), cell))
                })
            })
    }

    /// The cells that hold formulas, with their text, passing over what
    /// holds none.
    pub fn formulas(&self) -> impl Iterator<Item = (CellRef, &str)> {
        self.formula_cells()
            .filter_map(|(at, cell)| Some((at, cell.formula_text()?)))
    }

    /// How many cells hold a formula.
    pub(crate) fn formula_count(&self) -> usize {
        self.blocks.iter().map(|block| block.held.formulas).sum()
    }

    /// As [`formula_cells`](Cells::formula_cells), of a range.
    pub(crate) fn formula_cells_in(
        &self,
        range: CellRange,
    ) -> impl Iterator<Item = (CellRef, &Cell)> {
        let from = (self.blocks).partition_point(|block| block.last() < range.start.row);
        let blocks = self.blocks[from..].iter();
        blocks
            .take_while(move |block| block.first() <= range.end.row)
            .filter(|block| block.held.formulas > 0)
            .flat_map(move |block| {
                block.held.rows.iter().flat_map(move |line| {
                    let row = block.start + line.row;
                    let inside = (range.start.row..=range.end.row).contains(&row);
                    let cells = line.cells.iter().filter(move |_| inside);
                    cells
                        .filter(|(_, cell)| is_formula(cell))
                        .map(move |(col, cell)| (CellRef::new(row, *col), cell))
                        .filter(move |(at, _)| range.contains(*at))
                })
            })
    }

    pub(crate) fn formula_cells(&self) -> impl Iterator<Item = (CellRef, &Cell)> {
        let blocks = self.blocks.iter().filter(|block| block.held.formulas > 0);
        blocks.flat_map(|block| {
            block.held.rows.iter().flat_map(|line| {
                let row = block.start + line.row;
                let cells = line.cells.iter().filter(|(_, cell)| is_formula(cell));
                cells.map(move |(col, cell)| (CellRef::new(row, *col), cell))
            })
        })
    }

    /// Rewrites the text of every formula that `f` gives another for.
    pub(crate) fn rewrite_formulas(&mut self, mut f: impl FnMut(CellRef, &str) -> Option<String>) {
        for block in &mut self.blocks {
            if block.held.formulas == 0 {
                continue;
            }
            // Blocks whose formulas all stay go on being shared.
            let mut new = Vec::new();
            for (r, line) in block.held.rows.iter().enumerate() {
                for (c, (col, cell)) in line.cells.iter().enumerate() {
                    if let CellContent::Formula { text, .. } = &cell.content
                        && let Some(text) = f(CellRef::new(block.start + line.row, *col), text)
                    {
                        new.push((r, c, text));
                    }
                }
            }
            if new.is_empty() {
                continue;
            }
            let held = Arc::make_mut(&mut block.held);
            for (r, c, new) in new {
                if let CellContent::Formula { text, .. } = &mut held.rows[r].cells[c].1.content {
                    *text = new;
                }
            }
        }
    }

    /// Changes the style ids `f` gives others for.
    pub(crate) fn restyle(&mut self, f: impl Fn(u32) -> u32) {
        for block in &mut self.blocks {
            let mut cells = block.held.rows.iter().flat_map(|line| &line.cells);
            if cells.all(|(_, cell)| f(cell.style.0) == cell.style.0) {
                continue;
            }
            let held = Arc::make_mut(&mut block.held);
            for (_, cell) in held.rows.iter_mut().flat_map(|line| &mut line.cells) {
                cell.style.0 = f(cell.style.0);
            }
        }
    }

    /// The smallest range that every cell is in.
    pub fn bounds(&self) -> Option<CellRange> {
        let (first, last) = (self.blocks.first()?.first(), self.blocks.last()?.last());
        let cols = self.blocks.iter().map(|block| block.held.cols());
        let (left, right) = cols.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        Some(CellRange::new(
            CellRef::new(first, left),
            CellRef::new(last, right),
        ))
    }

    /// The last row and the last column that hold a cell, if any do.
    pub fn last(&self) -> Option<(u32, u32)> {
        let end = self.bounds()?.end;
        Some((end.row, end.col))
    }

    /// Whether any cell is on one of `count` rows from `at`.
    pub(crate) fn any_in_rows(&self, at: u32, count: u32) -> bool {
        let end = at.saturating_add(count - 1).min(MAX_ROWS - 1);
        let whole = CellRange::new(CellRef::new(at, 0), CellRef::new(end, MAX_COLS - 1));
        self.range(whole).next().is_some()
    }

    /// Whether any cell is in one of `count` columns from `at`.
    pub(crate) fn any_in_columns(&self, at: u32, count: u32) -> bool {
        let end = at.saturating_add(count);
        let mut rows = self.blocks.iter().flat_map(|block| &block.held.rows);
        rows.any(|line| {
            let from = line.cells.partition_point(|(col, _)| *col < at);
            line.cells.get(from).is_some_and(|(col, _)| *col < end)
        })
    }

    /// Moves the rows from `at` on down, or up over rows without cells.
    pub(crate) fn shift_rows(&mut self, at: u32, count: i64) {
        let empty = if count < 0 { (-count) as u32 } else { 0 };
        let index = self.split_at(at + empty);
        for block in &mut self.blocks[index..] {
            let start = i64::from(block.start) + count;
            if start < 0 {
                // Its own rows start further down.
                let first = block.ends.0;
                let held = Arc::make_mut(&mut block.held);
                for line in &mut held.rows {
                    line.row -= first;
                }
                block.ends = held.ends();
                block.start += first;
            }
            block.start = (i64::from(block.start) + count) as u32;
        }
        self.tidy(index);
    }

    /// Moves the columns from `at` on right, or left over columns without
    /// cells.
    pub(crate) fn shift_columns(&mut self, at: u32, count: i64) {
        for block in &mut self.blocks {
            let mut rows = block.held.rows.iter();
            if rows.all(|line| line.cells.last().is_none_or(|(col, _)| *col < at)) {
                continue;
            }
            for line in &mut Held::reshape(&mut block.held).rows {
                let from = line.cells.partition_point(|(col, _)| *col < at);
                for (col, _) in &mut line.cells[from..] {
                    *col = (i64::from(*col) + count) as u32;
                }
            }
        }
    }

    /// Puts the rows of a range, or its columns, in another order: the first
    /// goes to the place `places[0]`, counted from the start of the range.
    pub(crate) fn reorder(&mut self, range: CellRange, rows: bool, places: &[u32]) {
        let from = self.split_at(range.start.row);
        let to = self.split_at(range.end.row + 1);
        let blocks: Vec<Block> = self.blocks.drain(from..to).collect();
        // Every row of the range, as its cells are afterwards.
        let mut lines: Vec<Vec<(u32, Cell)>> = Vec::new();
        lines.resize_with(range.rows() as usize, Vec::new);
        let put = |line: &mut Vec<(u32, Cell)>, mut cells: Vec<(u32, Cell)>| {
            if line.is_empty() {
                *line = cells;
            } else {
                line.append(&mut cells);
                line.sort_unstable_by_key(|(col, _)| *col);
            }
        };
        for block in blocks {
            for Row { row, mut cells } in Arc::unwrap_or_clone(block.held).rows {
                let row = (block.start + row - range.start.row) as usize;
                let (first, last) = (range.start.col, range.end.col);
                if !rows {
                    for (col, _) in &mut cells {
                        if (first..=last).contains(col) {
                            *col = first + places[(*col - first) as usize];
                        }
                    }
                    cells.sort_unstable_by_key(|(col, _)| *col);
                    lines[row] = cells;
                    continue;
                }
                let start = cells.partition_point(|(col, _)| *col < first);
                let end = cells.partition_point(|(col, _)| *col <= last);
                let to = places[row] as usize;
                if (start, end) == (0, cells.len()) {
                    put(&mut lines[to], cells);
                } else {
                    let moved: Vec<(u32, Cell)> = cells.drain(start..end).collect();
                    put(&mut lines[row], cells);
                    put(&mut lines[to], moved);
                }
            }
        }
        let mut made: Vec<Block> = Vec::new();
        let (mut held, mut len) = (Vec::new(), 0);
        for (row, cells) in lines.into_iter().enumerate() {
            if cells.is_empty() {
                continue;
            }
            if len > 0 && len + cells.len() > FULL {
                made.push(Block::of(range.start.row, std::mem::take(&mut held)));
                len = 0;
            }
            len += cells.len();
            let row = row as u32;
            held.push(Row { row, cells });
        }
        if len > 0 {
            made.push(Block::of(range.start.row, held));
        }
        let end = from + made.len();
        self.blocks.splice(from..from, made);
        self.tidy(end);
        self.tidy(from);
    }

    /// Takes the cells of a range out.
    pub(crate) fn take(&mut self, range: CellRange) -> Vec<(CellRef, Cell)> {
        let places: Vec<CellRef> = self.range(range).map(|(at, _)| at).collect();
        places
            .into_iter()
            .filter_map(|at| Some((at, self.remove(&at)?)))
            .collect()
    }
}

impl<'a> IntoIterator for &'a Cells {
    type Item = (CellRef, &'a Cell);
    type IntoIter = Box<dyn DoubleEndedIterator<Item = (CellRef, &'a Cell)> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

impl Extend<(CellRef, Cell)> for Cells {
    fn extend<I: IntoIterator<Item = (CellRef, Cell)>>(&mut self, cells: I) {
        for (at, cell) in cells {
            self.insert(at, cell);
        }
    }
}

impl FromIterator<(CellRef, Cell)> for Cells {
    fn from_iter<I: IntoIterator<Item = (CellRef, Cell)>>(cells: I) -> Self {
        let mut all = Cells::default();
        all.extend(cells);
        all
    }
}

impl PartialEq for Cells {
    fn eq(&self, other: &Self) -> bool {
        // How the cells are split into blocks says nothing.
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl fmt::Debug for Cells {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl Serialize for Cells {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len))?;
        for (at, cell) in self.iter() {
            map.serialize_entry(&at, cell)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Cells {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries;

        impl<'de> Visitor<'de> for Entries {
            type Value = Cells;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("cells by their addresses")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Cells, A::Error> {
                let mut cells = Cells::default();
                while let Some((at, cell)) = map.next_entry()? {
                    cells.insert(at, cell);
                }
                Ok(cells)
            }
        }

        deserializer.deserialize_map(Entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Value;
    use std::collections::BTreeMap;

    fn number(n: u64) -> Cell {
        Cell {
            content: CellContent::Value(Value::Number(n as f64)),
            ..Cell::default()
        }
    }

    fn formula(n: u64) -> Cell {
        Cell {
            content: CellContent::Formula {
                text: format!("A{}", n + 1),
                cached: Value::Empty,
                fills: None,
            },
            ..Cell::default()
        }
    }

    impl Cells {
        fn check(&self) {
            let mut last = None;
            for block in &self.blocks {
                assert!(!block.held.rows.is_empty());
                let held = Held::of(block.held.rows.clone());
                assert_eq!(held.len, block.held.len);
                assert_eq!(held.formulas, block.held.formulas);
                assert_eq!(held.cols(), block.held.cols());
                assert_eq!(held.ends(), block.ends);
                assert!(block.held.len <= FULL || block.held.rows.len() == 1);
                assert!(last.is_none_or(|last| last < block.first()));
                last = Some(block.last());
                assert!(block.held.rows.is_sorted_by_key(|line| line.row));
                for line in &block.held.rows {
                    assert!(!line.cells.is_empty() && line.cells.is_sorted_by_key(|(c, _)| *c));
                }
            }
            assert_eq!(self.len, self.iter().count());
        }
    }

    /// Everything the cells can do, side by side with a plain map.
    #[test]
    fn they_do_as_a_map_does() {
        for seed in 1..=12u64 {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut random = |below: u64| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state % below
            };
            let rows = [30, 3_000, 200_000][seed as usize % 3];
            let mut cells = Cells::default();
            let mut map: BTreeMap<CellRef, Cell> = BTreeMap::new();
            for step in 0..6_000u64 {
                let at = CellRef::new(random(rows) as u32, random(9) as u32);
                match random(41) {
                    0..=26 => {
                        let cell = if random(3) == 0 {
                            formula(step)
                        } else {
                            number(step)
                        };
                        assert_eq!(cells.insert(at, cell.clone()), map.insert(at, cell));
                    }
                    27..=36 => assert_eq!(cells.remove(&at), map.remove(&at)),
                    37 => {
                        let count = 1 + random(5) as u32;
                        if random(2) == 0 {
                            let moved = |at: CellRef| CellRef::new(at.row + count, at.col);
                            cells.shift_rows(at.row, i64::from(count));
                            map = std::mem::take(&mut map)
                                .into_iter()
                                .map(|(c, v)| (if c.row >= at.row { moved(c) } else { c }, v))
                                .collect();
                        } else {
                            let gone = |c: &CellRef| c.row >= at.row && c.row < at.row + count;
                            let range = CellRange::new(
                                CellRef::new(at.row, 0),
                                CellRef::new(at.row + count - 1, 20),
                            );
                            cells.take(range);
                            assert!(!cells.any_in_rows(at.row, count));
                            cells.shift_rows(at.row, -i64::from(count));
                            map.retain(|c, _| !gone(c));
                            map = std::mem::take(&mut map)
                                .into_iter()
                                .map(|(c, v)| {
                                    let up = CellRef::new(c.row.wrapping_sub(count), c.col);
                                    (if c.row >= at.row { up } else { c }, v)
                                })
                                .collect();
                        }
                    }
                    38 => {
                        let was = cells.clone();
                        cells.shift_columns(at.col, 2);
                        assert!(!cells.any_in_columns(at.col, 2));
                        cells.check();
                        cells.shift_columns(at.col, -2);
                        assert!(cells == was);
                    }
                    39 => {
                        let to = CellRef::new(
                            at.row + random(5) as u32 * random(300) as u32,
                            random(9) as u32,
                        );
                        let range = CellRange::new(at, to);
                        let rows = random(2) == 0;
                        let count = if rows { range.rows() } else { range.cols() };
                        let mut places: Vec<u32> = (0..count).collect();
                        for i in 1..places.len() {
                            places.swap(i, random(i as u64 + 1) as usize);
                        }
                        cells.reorder(range, rows, &places);
                        let start = range.start;
                        let moved = |at: CellRef| match range.contains(at) {
                            true if rows => {
                                let row = places[(at.row - start.row) as usize];
                                CellRef::new(start.row + row, at.col)
                            }
                            true => {
                                let col = places[(at.col - start.col) as usize];
                                CellRef::new(at.row, start.col + col)
                            }
                            false => at,
                        };
                        let cells = std::mem::take(&mut map).into_iter();
                        map = cells.map(|(at, cell)| (moved(at), cell)).collect();
                    }
                    _ => {
                        let to = CellRef::new(random(rows) as u32, random(9) as u32);
                        let range = CellRange::new(at, to);
                        let seen: Vec<_> = cells.range(range).collect();
                        let kept = map.iter().filter(|(at, _)| range.contains(**at));
                        assert!(seen.into_iter().eq(kept.map(|(at, cell)| (*at, cell))));
                    }
                }
                assert_eq!(cells.get(&at), map.get(&at));
                if step % 500 == 0 {
                    cells.check();
                    assert!(cells.iter().eq(map.iter().map(|(at, cell)| (*at, cell))));
                }
            }
            assert_eq!(cells.len(), map.len());
            let ends = map.keys().map(|at| (at.row, at.col));
            let last = ends.reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)));
            assert_eq!(cells.last(), last);
            let json = serde_json::to_string(&cells).unwrap();
            assert_eq!(json, serde_json::to_string(&map).unwrap());
            assert!(serde_json::from_str::<Cells>(&json).unwrap() == cells);
        }
    }

    #[test]
    fn copies_share_what_neither_changes() {
        let mut cells: Cells = (0..50_000)
            .map(|n| (CellRef::new(n / 10, n % 10), number(n.into())))
            .collect();
        let copy = cells.clone();
        cells.insert(CellRef::new(2_500, 3), formula(1));
        cells.shift_rows(1_000, 7);
        let shared = |block: &&Block| {
            let mut all = copy.blocks.iter();
            all.any(|other| Arc::ptr_eq(&other.held, &block.held))
        };
        let own = cells.blocks.len() - cells.blocks.iter().filter(shared).count();
        assert!(own <= 3, "{own} of {}", cells.blocks.len());
        assert_eq!(copy.formulas().count(), 0);
        assert_eq!(cells.formulas().count(), 1);
        cells.check();
    }
}
