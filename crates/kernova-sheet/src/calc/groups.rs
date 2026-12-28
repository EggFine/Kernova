//! The formulas of a workbook, ready to calculate. Those filled down a
//! column are one [`Group`]: they share what is worked out, and what one
//! cell's change means for all of them is found at once.

use super::hash::QuickMap;
use super::ranges::column;
use crate::formula::eval::Book;
use crate::formula::node::{AreaRef, Coord, Node, SheetRef};
use crate::formula::reads::{Reads, reads};
use crate::formula::tokens::references;
use crate::{CellRange, CellRef, MAX_COLS, MAX_ROWS};
use std::sync::Arc;

/// What a formula comes to once read, the same for every cell it is filled
/// down to.
#[derive(Debug)]
pub(crate) struct Code {
    pub node: Arc<Node>,
    pub reads: Reads,
    pattern: Pattern,
}

impl Code {
    /// Reads the formula of a cell; `None` if Kernova cannot evaluate it.
    pub fn read(text: &str, at: CellRef, book: &Book, sheet: usize) -> Option<Code> {
        let node = Arc::new(book.compile(text, at, sheet)?);
        let reads = reads(&node, book);
        Some(Code {
            node,
            reads,
            pattern: Pattern::new(text, at.row),
        })
    }
}

/// A formula's text, to tell quickly whether another cell of its column has
/// the same formula filled down: the same text but for the rows it refers
/// to, which are as much further down as the cell is.
#[derive(Debug)]
struct Pattern {
    /// The row it was read in.
    row: u32,
    /// What stands before each relative row, and that row as it is written.
    parts: Vec<(Box<str>, u32)>,
    rest: Box<str>,
}

impl Pattern {
    fn new(text: &str, row: u32) -> Pattern {
        let bytes = text.as_bytes();
        let mut parts = Vec::new();
        let mut from = 0;
        for found in references(text) {
            // After the sheet's name.
            let mut i = text[found.span.clone()]
                .rfind('!')
                .map_or(found.span.start, |at| found.span.start + at + 1);
            while i < found.span.end {
                if !bytes[i].is_ascii_digit() {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < found.span.end && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if start > 0 && bytes[start - 1] == b'$' {
                    continue;
                }
                if let Ok(written) = text[start..i].parse() {
                    parts.push((text[from..start].into(), written));
                    from = i;
                }
            }
        }
        Pattern {
            row,
            parts,
            rest: text[from..].into(),
        }
    }

    fn fits(&self, text: &str, row: u32) -> bool {
        let further = i64::from(row) - i64::from(self.row);
        let mut left = text.as_bytes();
        for (before, written) in &self.parts {
            let Some(after) = left.strip_prefix(before.as_bytes()) else {
                return false;
            };
            let digits = after.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits == 0 || digits > 7 || after[0] == b'0' {
                return false;
            }
            let row = after[..digits]
                .iter()
                .fold(0i64, |n, digit| n * 10 + i64::from(digit - b'0'));
            if row != i64::from(*written) + further {
                return false;
            }
            left = &after[digits..];
        }
        left == self.rest.as_bytes()
    }
}

/// A formula and the cells it is in: some rows of a column, without gaps.
#[derive(Clone, Debug)]
pub(crate) struct Group {
    pub sheet: usize,
    pub col: u32,
    pub first: u32,
    pub last: u32,
    pub code: Arc<Code>,
}

impl Group {
    pub fn rows(&self) -> u32 {
        self.last - self.first + 1
    }

    /// Everything its cells read, one range for each reference and sheet.
    pub fn footprints(&self) -> impl Iterator<Item = (usize, usize, CellRange)> + '_ {
        self.code
            .reads
            .areas
            .iter()
            .enumerate()
            .flat_map(|(which, area)| {
                let range = self.footprint(area);
                sheets(area.sheet, self.sheet).map(move |sheet| (which, sheet, range))
            })
    }

    fn footprint(&self, area: &AreaRef) -> CellRange {
        let (left, right) = self.cols(area);
        let (first, last) = match (self.row(area.top), self.row(area.bottom)) {
            (Some(top), Some(bottom)) => {
                let ends = [
                    top.of(self.first),
                    top.of(self.last),
                    bottom.of(self.first),
                    bottom.of(self.last),
                ];
                (
                    ends.into_iter().min().unwrap_or(0),
                    ends.into_iter().max().unwrap_or(0),
                )
            }
            _ => (0, i64::from(MAX_ROWS) - 1),
        };
        CellRange {
            start: CellRef::new(first as u32, left),
            end: CellRef::new(last as u32, right),
        }
    }

    fn cols(&self, area: &AreaRef) -> (u32, u32) {
        let range = area.range(CellRef::new(self.first, self.col));
        (range.start.col, range.end.col)
    }

    /// Where an end of a reference is, for all of the group; `None` if it
    /// comes in again on the other side of the sheet for some of it, as a
    /// name's can.
    fn row(&self, coord: Coord) -> Option<Row> {
        let max = i64::from(MAX_ROWS);
        let by = match coord {
            Coord::At(row) => return Some(Row::At(i64::from(row))),
            Coord::By(by) => i64::from(by),
            // No further than the sheet's last row, which for the others
            // may be more than they have.
            Coord::Upto(by) if i64::from(self.last) + i64::from(by) >= max => {
                return Some(Row::At(max - 1));
            }
            Coord::Upto(by) => i64::from(by),
        };
        [by, by - max, by + max]
            .into_iter()
            .find(|by| {
                let on_sheet = |row: u32| (0..max).contains(&(i64::from(row) + by));
                on_sheet(self.first) && on_sheet(self.last)
            })
            .map(Row::By)
    }

    /// Which of its cells read some of `range` through the reference
    /// `which`, a range that is on one of the reference's sheets.
    pub fn reading(&self, which: usize, range: CellRange) -> Option<(u32, u32)> {
        let area = self.code.reads.areas.get(which)?;
        let (left, right) = self.cols(area);
        if left > range.end.col || right < range.start.col {
            return None;
        }
        let all = (i64::from(self.first), i64::from(self.last));
        let (r1, r2) = (i64::from(range.start.row), i64::from(range.end.row));
        let (from, to) = match (self.row(area.top), self.row(area.bottom)) {
            (Some(Row::At(a)), Some(Row::At(b))) => {
                if a.min(b) > r2 || a.max(b) < r1 {
                    return None;
                }
                all
            }
            // The upper end reaches down to `r2` or not so far, and the
            // lower end as far as `r1`.
            (Some(Row::By(a)), Some(Row::By(b))) => (r1 - a.max(b), r2 - a.min(b)),
            (Some(Row::At(at)), Some(Row::By(by))) | (Some(Row::By(by)), Some(Row::At(at))) => {
                if at < r1 {
                    (r1 - by, all.1)
                } else if at > r2 {
                    (all.0, r2 - by)
                } else {
                    all
                }
            }
            _ => all,
        };
        let (from, to) = (from.max(all.0), to.min(all.1));
        (from <= to).then_some((from as u32, to as u32))
    }
}

/// A row, or how far one is from the formula's own.
#[derive(Clone, Copy)]
enum Row {
    At(i64),
    By(i64),
}

impl Row {
    fn of(self, own: u32) -> i64 {
        match self {
            Row::At(row) => row,
            Row::By(by) => i64::from(own) + by,
        }
    }
}

/// The sheets a reference is to, from one on `own`.
pub(crate) fn sheets(sheet: SheetRef, own: usize) -> std::ops::Range<usize> {
    match sheet {
        SheetRef::Own => own..own + 1,
        SheetRef::One(at) => at..at + 1,
        SheetRef::Span(a, b) => a.min(b)..a.max(b) + 1,
        SheetRef::None => 0..0,
    }
}

/// Every group of a workbook, by number and by where it is.
#[derive(Debug, Default)]
pub(crate) struct Groups {
    /// Numbers are not used again while the groups are kept: what refers to
    /// one that is gone finds nothing.
    list: Vec<Option<Group>>,
    /// The groups of each column of each sheet, from the top down.
    columns: QuickMap<(usize, u32), Vec<u32>>,
    gone: usize,
}

/// A cell whose formula has to be read again: its row and what it holds
/// now, if that is a formula.
pub(crate) type Changed<'a> = (u32, Option<&'a str>);

/// Some rows of a group, from one to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub group: u32,
    pub first: u32,
    pub last: u32,
}

/// Notes a run, together with the one before it if it goes on from it.
fn note(runs: &mut Vec<Run>, run: Run) {
    match runs.last_mut() {
        Some(before) if before.group == run.group && before.last + 1 == run.first => {
            before.last = run.last;
        }
        _ => runs.push(run),
    }
}

impl Groups {
    pub fn get(&self, id: u32) -> Option<&Group> {
        self.list.get(id as usize)?.as_ref()
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, &Group)> {
        (0..)
            .zip(&self.list)
            .filter_map(|(id, group)| Some((id, group.as_ref()?)))
    }

    /// Whether so many groups are gone that it is time to number them anew.
    pub fn is_worn(&self) -> bool {
        self.gone > 1000 && self.gone > self.list.len() / 2
    }

    fn add(&mut self, group: Group) -> u32 {
        self.list.push(Some(group));
        self.list.len() as u32 - 1
    }

    /// The group a cell's formula is in.
    pub fn at(&self, sheet: usize, at: CellRef) -> Option<u32> {
        let ids = self.columns.get(&(sheet, at.col))?;
        let i = ids.partition_point(|id| self.get(*id).is_some_and(|group| group.first <= at.row));
        let id = *ids.get(i.checked_sub(1)?)?;
        (self.get(id)?.last >= at.row).then_some(id)
    }

    /// The groups with cells in a column between two rows.
    pub fn in_rows(&self, sheet: usize, col: u32, first: u32, last: u32) -> &[u32] {
        let Some(ids) = self.columns.get(&(sheet, col)) else {
            return &[];
        };
        let from = ids.partition_point(|id| self.get(*id).is_some_and(|group| group.last < first));
        let to = ids.partition_point(|id| self.get(*id).is_some_and(|group| group.first <= last));
        &ids[from..to.max(from)]
    }

    /// The cells of a range that have formulas, as (sheet, column, row).
    pub fn cells_in(&self, sheet: usize, range: CellRange) -> Vec<(usize, u32, u32)> {
        let mut cells = Vec::new();
        for &(there, col) in self.columns.keys() {
            if there != sheet || col < range.start.col || col > range.end.col {
                continue;
            }
            for id in self.in_rows(sheet, col, range.start.row, range.end.row) {
                if let Some(group) = self.get(*id) {
                    let rows = group.first.max(range.start.row)..=group.last.min(range.end.row);
                    cells.extend(rows.map(|row| (sheet, col, row)));
                }
            }
        }
        cells
    }

    /// Takes in a whole sheet that has no groups yet, its formulas given
    /// row by row.
    pub fn load<'a>(
        &mut self,
        sheet: usize,
        formulas: impl Iterator<Item = (CellRef, &'a str)>,
        book: &Book,
    ) {
        // The last group of each column.
        let mut last: Vec<Option<u32>> = Vec::new();
        for (at, text) in formulas {
            let col = at.col as usize;
            if last.len() <= col {
                last.resize(col + 1, None);
            }
            if let Some(above) = last[col]
                && let Some(group) = &mut self.list[above as usize]
                && group.last + 1 == at.row
                && group.code.pattern.fits(text, at.row)
            {
                group.last = at.row;
                continue;
            }
            if let Some(code) = Code::read(text, at, book, sheet) {
                let id = self.add(Group {
                    sheet,
                    col: at.col,
                    first: at.row,
                    last: at.row,
                    code: Arc::new(code),
                });
                self.columns.entry((sheet, at.col)).or_default().push(id);
                last[col] = Some(id);
            }
        }
    }

    /// Takes in what some cells of a column hold now, given from the top
    /// down, and gives the formulas that are new to their groups.
    pub fn change(&mut self, sheet: usize, col: u32, changed: &[Changed], book: &Book) -> Vec<Run> {
        let old = self.columns.remove(&(sheet, col)).unwrap_or_default();
        let mut now: Vec<u32> = Vec::with_capacity(old.len() + 2);
        let mut fresh: Vec<Run> = Vec::new();
        let mut changed = changed.iter().peekable();
        for id in old {
            let Some(group) = self.list[id as usize].take() else {
                continue;
            };
            // Cells changed above it.
            while let Some((row, text)) = changed.next_if(|(row, _)| *row < group.first) {
                self.put(sheet, col, *row, *text, book, &mut now, &mut fresh);
            }
            if changed.peek().is_none_or(|(row, _)| *row > group.last) {
                self.keep(id, group, &mut now, &mut fresh);
                continue;
            }
            // What is left of it between those that changed. The first
            // piece goes on under its number.
            let mut number = Some(id);
            let mut from = group.first;
            while let Some((row, text)) = changed.next_if(|(row, _)| *row <= group.last) {
                if *row > from {
                    let piece = Group {
                        first: from,
                        last: row - 1,
                        ..group.clone()
                    };
                    self.piece(&mut number, piece, &mut now, &mut fresh);
                }
                self.put(sheet, col, *row, *text, book, &mut now, &mut fresh);
                from = row + 1;
            }
            if from <= group.last {
                let piece = Group {
                    first: from,
                    ..group
                };
                self.piece(&mut number, piece, &mut now, &mut fresh);
            }
            if number.is_some() {
                self.gone += 1;
            }
        }
        for (row, text) in changed {
            self.put(sheet, col, *row, *text, book, &mut now, &mut fresh);
        }
        if !now.is_empty() {
            self.columns.insert((sheet, col), now);
        }
        fresh.retain(|run| self.get(run.group).is_some());
        fresh
    }

    /// Puts a piece of a group that was cut up in its place.
    fn piece(
        &mut self,
        number: &mut Option<u32>,
        piece: Group,
        now: &mut Vec<u32>,
        fresh: &mut Vec<Run>,
    ) {
        match number.take() {
            Some(id) => self.keep(id, piece, now, fresh),
            None => {
                let id = self.list.len() as u32;
                self.list.push(None);
                let run = Run {
                    group: id,
                    first: piece.first,
                    last: piece.last,
                };
                self.keep(id, piece, now, fresh);
                note(fresh, run);
            }
        }
    }

    /// Puts a group at the end of the column, joined to the one above it if
    /// they go on from each other.
    fn keep(&mut self, id: u32, group: Group, now: &mut Vec<u32>, fresh: &mut Vec<Run>) {
        if let Some(&above) = now.last()
            && let Some(before) = &mut self.list[above as usize]
            && before.last + 1 == group.first
            && (Arc::ptr_eq(&before.code, &group.code) || goes_on(&before.code, &group))
        {
            before.last = group.last;
            let run = Run {
                group: above,
                first: group.first,
                last: group.last,
            };
            note(fresh, run);
            self.gone += 1;
            return;
        }
        self.list[id as usize] = Some(group);
        now.push(id);
    }

    /// Puts one cell at the end of the column.
    #[allow(clippy::too_many_arguments)]
    fn put(
        &mut self,
        sheet: usize,
        col: u32,
        row: u32,
        text: Option<&str>,
        book: &Book,
        now: &mut Vec<u32>,
        fresh: &mut Vec<Run>,
    ) {
        let Some(text) = text else {
            return;
        };
        if let Some(&above) = now.last()
            && let Some(group) = &mut self.list[above as usize]
            && group.last + 1 == row
            && group.code.pattern.fits(text, row)
        {
            group.last = row;
            let run = Run {
                group: above,
                first: row,
                last: row,
            };
            note(fresh, run);
            return;
        }
        if let Some(code) = Code::read(text, CellRef::new(row, col), book, sheet) {
            let id = self.add(Group {
                sheet,
                col,
                first: row,
                last: row,
                code: Arc::new(code),
            });
            now.push(id);
            let run = Run {
                group: id,
                first: row,
                last: row,
            };
            note(fresh, run);
        }
    }
}

/// Whether a group is the formula above it filled down.
fn goes_on(above: &Code, group: &Group) -> bool {
    let pattern = &group.code.pattern;
    let further = i64::from(pattern.row) - i64::from(above.pattern.row);
    above.pattern.rest == pattern.rest
        && above.pattern.parts.len() == pattern.parts.len()
        && above
            .pattern
            .parts
            .iter()
            .zip(&pattern.parts)
            .all(|((a, row), (b, now))| a == b && i64::from(*row) + further == i64::from(*now))
}

/// The cells of a group from one row to another.
pub(crate) fn cells_of(group: &Group, first: u32, last: u32) -> CellRange {
    debug_assert!(group.col < MAX_COLS);
    column(group.col, first, last)
}
