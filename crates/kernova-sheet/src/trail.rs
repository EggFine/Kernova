//! Where the cells of the file a workbook came from have gone.
//!
//! The workbook holds its cells, and they move with every edit. The file
//! holds things about cells that the workbook does not know: a comment on
//! one, a chart drawn from a column, a conditional format over a table.
//! While the workbook has its [`SourceFile`](crate::SourceFile), each edit
//! that moves cells is noted as a [`Change`], undone and redone with the
//! edit, and saving follows the changes from first to last to put those
//! things where their cells are now.

use crate::cell::{MAX_COLS, MAX_ROWS};
use crate::formula::refs::{Axis, Move, Shift};
use crate::formula::{Area, Template};
use crate::meet::meet_changes;
use crate::{CellRange, CellRef, SheetId};
use kernova_history::Side;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

/// An edit that moved cells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Change {
    /// Rows (or columns) put in at `at`, or taken out for a `count` below
    /// zero.
    Shift {
        sheet: SheetId,
        rows: bool,
        at: u32,
        count: i64,
    },
    /// A range cut and pasted, its top left to `at`, over what was there.
    Move {
        from: SheetId,
        range: CellRange,
        to: SheetId,
        at: CellRef,
    },
    /// The rows (or columns) of `range` in another order: the first went to
    /// the place `places[0]`, counted from the start of the range.
    Sort {
        sheet: SheetId,
        range: CellRange,
        rows: bool,
        places: Vec<u32>,
    },
}

/// What became of cells a reference names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Followed {
    Same,
    Moved(SheetId, Area),
    Gone,
}

impl Change {
    /// Whether an edit could have made it, for one read from a file.
    pub(crate) fn is_possible(&self) -> bool {
        let on_sheet = |at: CellRef| at.row < MAX_ROWS && at.col < MAX_COLS;
        let is_range = |range: &CellRange| {
            on_sheet(range.end)
                && range.start.row <= range.end.row
                && range.start.col <= range.end.col
        };
        match self {
            Change::Shift {
                rows, at, count, ..
            } => {
                let last = if *rows { MAX_ROWS } else { MAX_COLS };
                *at < last && count.unsigned_abs() <= u64::from(last)
            }
            Change::Move { range, at, .. } => {
                is_range(range)
                    && on_sheet(*at)
                    && at.row + range.rows() <= MAX_ROWS
                    && at.col + range.cols() <= MAX_COLS
            }
            Change::Sort {
                range,
                rows,
                places,
                ..
            } => {
                let count = if *rows { range.rows() } else { range.cols() };
                let mut seen = vec![false; places.len()];
                is_range(range)
                    && places.len() == count as usize
                    && places.iter().all(|place| {
                        seen.get_mut(*place as usize)
                            .is_some_and(|seen| !std::mem::replace(seen, true))
                    })
            }
        }
    }

    /// The change that takes this one back.
    pub fn inverted(&self) -> Change {
        match self {
            Change::Shift {
                sheet,
                rows,
                at,
                count,
            } => Change::Shift {
                sheet: *sheet,
                rows: *rows,
                at: *at,
                count: -count,
            },
            Change::Move {
                from,
                range,
                to,
                at,
            } => Change::Move {
                from: *to,
                range: CellRange::new(
                    *at,
                    CellRef::new(at.row + range.rows() - 1, at.col + range.cols() - 1),
                ),
                to: *from,
                at: range.start,
            },
            Change::Sort {
                sheet,
                range,
                rows,
                places,
            } => {
                let mut back = vec![0; places.len()];
                for (old, new) in places.iter().enumerate() {
                    back[*new as usize] = old as u32;
                }
                Change::Sort {
                    sheet: *sheet,
                    range: *range,
                    rows: *rows,
                    places: back,
                }
            }
        }
    }

    /// The sheet it is on, and the one a cut goes to: the same otherwise.
    pub fn sheets(&self) -> (SheetId, SheetId) {
        match *self {
            Change::Shift { sheet, .. } | Change::Sort { sheet, .. } => (sheet, sheet),
            Change::Move { from, to, .. } => (from, to),
        }
    }

    fn shift(&self) -> Option<Shift> {
        match *self {
            Change::Shift {
                rows, at, count, ..
            } => Some(Shift {
                axis: if rows { Axis::Rows } else { Axis::Cols },
                at,
                count,
            }),
            _ => None,
        }
    }

    fn block(&self) -> Option<Move> {
        match *self {
            Change::Move { range, at, .. } => Some(Move {
                top: range.start.row,
                left: range.start.col,
                bottom: range.end.row,
                right: range.end.col,
                rows: i64::from(at.row) - i64::from(range.start.row),
                cols: i64::from(at.col) - i64::from(range.start.col),
            }),
            _ => None,
        }
    }

    /// The range a cut and paste wrote over.
    pub(crate) fn landed(&self) -> Option<(SheetId, CellRange)> {
        match *self {
            Change::Move { range, to, at, .. } => Some((
                to,
                CellRange::new(
                    at,
                    CellRef::new(at.row + range.rows() - 1, at.col + range.cols() - 1),
                ),
            )),
            _ => None,
        }
    }

    /// Where a cell went; `None` if it was deleted or written over.
    pub fn cell(&self, sheet: SheetId, at: CellRef) -> Option<(SheetId, CellRef)> {
        match self {
            Change::Shift {
                sheet: own, rows, ..
            } if *own == sheet => {
                let shift = self.shift()?;
                let place = if *rows {
                    CellRef::new(shift.one(at.row)?, at.col)
                } else {
                    CellRef::new(at.row, shift.one(at.col)?)
                };
                Some((sheet, place))
            }
            Change::Move {
                from, range, to, ..
            } => {
                let block = self.block()?;
                if *from == sheet && range.contains(at) {
                    return Some((*to, at.offset(block.rows, block.cols)?));
                }
                let (landed, over) = self.landed()?;
                (landed != sheet || !over.contains(at)).then_some((sheet, at))
            }
            Change::Sort {
                sheet: own,
                range,
                rows,
                places,
            } if *own == sheet && range.contains(at) => Some((
                sheet,
                if *rows {
                    let place = places.get((at.row - range.start.row) as usize)?;
                    CellRef::new(range.start.row + place, at.col)
                } else {
                    let place = places.get((at.col - range.start.col) as usize)?;
                    CellRef::new(at.row, range.start.col + place)
                },
            )),
            _ => Some((sheet, at)),
        }
    }

    /// Where a whole row (or column) went, when nothing but whole rows and
    /// columns moved; `None` if it was deleted.
    pub fn line(&self, sheet: SheetId, row: bool, index: u32) -> Option<u32> {
        match self {
            Change::Shift {
                sheet: own, rows, ..
            } if *own == sheet && *rows == row => self.shift()?.one(index),
            _ => Some(index),
        }
    }

    /// What a reference to `area` of a sheet refers to now, as Excel
    /// adjusts references.
    pub(crate) fn area(&self, sheet: SheetId, area: Area) -> Followed {
        match self {
            Change::Shift { sheet: own, .. } if *own == sheet => {
                match self.shift().and_then(|shift| shift.area(area)) {
                    Some(new) if new == area => Followed::Same,
                    Some(new) => Followed::Moved(sheet, new),
                    None => Followed::Gone,
                }
            }
            Change::Move { from, to, .. } => {
                let (Some(block), Some((a, b))) = (self.block(), Move::corners(area)) else {
                    return Followed::Same;
                };
                if *from == sheet && block.in_source(a) && block.in_source(b) {
                    let moved = match area {
                        Area::Cell(a) => Area::Cell(block.moved(a)),
                        _ => Area::Range(block.moved(a), block.moved(b)),
                    };
                    return Followed::Moved(*to, moved);
                }
                if *to == sheet && block.in_destination(a) && block.in_destination(b) {
                    return Followed::Gone;
                }
                Followed::Same
            }
            _ => Followed::Same,
        }
    }

    /// What a range that is one thing, such as a table or a merged cell,
    /// covers now; `None` once all of it has gone.
    pub fn range(&self, sheet: SheetId, range: CellRange) -> Option<(SheetId, CellRange)> {
        match self {
            Change::Shift {
                sheet: own, rows, ..
            } if *own == sheet => {
                let shift = self.shift()?;
                let mut new = range;
                if *rows {
                    (new.start.row, new.end.row) = shift.pair(range.start.row, range.end.row)?;
                } else {
                    (new.start.col, new.end.col) = shift.pair(range.start.col, range.end.col)?;
                }
                Some((sheet, new))
            }
            Change::Move {
                from,
                range: cut,
                to,
                ..
            } => {
                let block = self.block()?;
                let inside =
                    |outer: &CellRange| outer.contains(range.start) && outer.contains(range.end);
                if *from == sheet && inside(cut) {
                    return Some((
                        *to,
                        CellRange::new(
                            range.start.offset(block.rows, block.cols)?,
                            range.end.offset(block.rows, block.cols)?,
                        ),
                    ));
                }
                let (landed, over) = self.landed()?;
                (landed != sheet || !inside(&over)).then_some((sheet, range))
            }
            _ => Some((sheet, range)),
        }
    }

    /// What a set of cells, such as those a conditional format is on, is
    /// after the change: the ranges that stayed, and the ranges a cut took
    /// with it to the sheet it was pasted on.
    pub(crate) fn cells(
        &self,
        sheet: SheetId,
        ranges: &[CellRange],
    ) -> (Vec<CellRange>, Vec<CellRange>) {
        match self {
            Change::Shift { sheet: own, .. } if *own == sheet => (
                ranges
                    .iter()
                    .filter_map(|range| Some(self.range(sheet, *range)?.1))
                    .collect(),
                Vec::new(),
            ),
            Change::Move {
                from, range: cut, ..
            } => {
                let mut stayed = ranges.to_vec();
                let mut went = Vec::new();
                if *from == sheet {
                    let block = self.block().expect("a cut");
                    went = ranges
                        .iter()
                        .filter_map(|range| {
                            let part = intersection(range, cut)?;
                            Some(CellRange::new(
                                part.start.offset(block.rows, block.cols)?,
                                part.end.offset(block.rows, block.cols)?,
                            ))
                        })
                        .collect();
                    stayed = without(&stayed, cut);
                }
                let (landed, over) = self.landed().expect("a cut");
                if landed == sheet {
                    stayed = without(&stayed, &over);
                }
                (stayed, went)
            }
            _ => (ranges.to_vec(), Vec::new()),
        }
    }

    /// The cell that is at `at` now, before the change: the reverse of
    /// [`Change::cell`] for a cell that did not go with a cut.
    pub(crate) fn before(&self, sheet: SheetId, at: CellRef) -> CellRef {
        let Change::Shift {
            sheet: own,
            rows,
            at: from,
            count,
        } = *self
        else {
            return at;
        };
        if own != sheet {
            return at;
        }
        let back = |index: u32, max: u32| {
            if index < from {
                index
            } else {
                (i64::from(index) - count).clamp(0, i64::from(max) - 1) as u32
            }
        };
        if rows {
            CellRef::new(back(at.row, MAX_ROWS), at.col)
        } else {
            CellRef::new(at.row, back(at.col, MAX_COLS))
        }
    }

    /// The sheets a cut went from and to, and how far down and right.
    pub(crate) fn cut(&self) -> Option<(SheetId, SheetId, i64, i64)> {
        match self {
            Change::Move { from, to, .. } => {
                let block = self.block()?;
                Some((*from, *to, block.rows, block.cols))
            }
            _ => None,
        }
    }
}

/// Tells an edit's move of cells from one that looks the same. Undoing and
/// redoing it, and taking it past other edits, leave it the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MoveId(u64);

impl MoveId {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        MoveId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// How the cells of a workbook have moved since it was as its file has it,
/// first to last.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trail {
    changes: Vec<Change>,
    /// Which move each of them is; none for those of an earlier session.
    ids: Vec<Option<MoveId>>,
}

impl From<Vec<Change>> for Trail {
    fn from(changes: Vec<Change>) -> Self {
        Trail {
            ids: vec![None; changes.len()],
            changes,
        }
    }
}

/// How many ways to take a move back past later ones are tried, where both
/// put lines in at one place and either may go first.
const MOST_WAYS: usize = 64;

impl Trail {
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// Notes a move an edit makes.
    pub fn push(&mut self, change: Change, id: MoveId) {
        self.changes.push(change);
        self.ids.push(Some(id));
    }

    /// Notes a move that is undone or redone: one that takes back one that
    /// is there takes that one out, whatever was moved since.
    pub fn push_again(&mut self, change: Change, id: MoveId) {
        let mut same = (0..self.ids.len()).rev();
        let taken = same.find_map(|at| {
            let is_same = self.ids[at] == Some(id);
            is_same.then(|| Some((at, self.without(at, &change)?)))?
        });
        let Some((at, later)) = taken else {
            self.push(change, id);
            return;
        };
        self.changes.truncate(at);
        self.changes.extend(later);
        self.ids.remove(at);
        // What stood between a move and the one that took it back is gone.
        let mut at = at;
        while at > 0 && at < self.changes.len() && self.is_undone(at) {
            self.changes.drain(at - 1..=at);
            self.ids.drain(at - 1..=at);
            at -= 1;
        }
    }

    /// Whether what is at a place takes back the move before it.
    fn is_undone(&self, at: usize) -> bool {
        self.ids[at].is_some()
            && self.ids[at - 1] == self.ids[at]
            && self.changes[at - 1].inverted() == self.changes[at]
    }

    /// The moves after the one at `at` as they are without it, if `undo`,
    /// made after them all, takes it back.
    fn without(&self, at: usize, undo: &Change) -> Option<Vec<Change>> {
        let wanted = self.changes[at].inverted();
        // Where to go on from, what `undo` is there, and those after it as
        // they are without the move, the last first.
        let mut ways = vec![(self.changes.len(), undo.clone(), Vec::new())];
        for _ in 0..MOST_WAYS {
            let (mut next, mut undo, mut later) = ways.pop()?;
            while next > at + 1 {
                // The same change, made before this one.
                let back = self.changes[next - 1].inverted();
                let before = |first: Side| {
                    let (back, undo) = meet_changes(&back, &undo, first).ok()?;
                    let single = |changes: Vec<Change>| {
                        <[Change; 1]>::try_from(changes).ok().map(|[change]| change)
                    };
                    Some((single(back)?, single(undo)?))
                };
                let (one, other) = (before(Side::A), before(Side::B));
                next -= 1;
                if let (Some(_), Some((back, undo))) = (&one, &other)
                    && one != other
                {
                    let mut later: Vec<Change> = later.clone();
                    later.push(back.inverted());
                    ways.push((next, undo.clone(), later));
                }
                let Some((back, earlier)) = one.or(other) else {
                    break;
                };
                later.push(back.inverted());
                undo = earlier;
            }
            if next == at + 1 && undo == wanted {
                later.reverse();
                return Some(later);
            }
        }
        None
    }
}

/// Something a file sets on a group of cells, such as a conditional format,
/// with its formulas. Those are written for the group's top left corner:
/// the relative references move with each cell.
#[derive(Clone, Debug)]
pub struct Placed {
    pub sheet: SheetId,
    pub ranges: Vec<CellRange>,
    pub formulas: Vec<Template>,
}

impl Placed {
    /// Where it is after an edit: nowhere once its cells have gone, in two
    /// places if a cut took some of them.
    pub fn follow(self, change: &Change) -> Vec<Placed> {
        let Some(old) = corner(&self.ranges) else {
            return Vec::new();
        };
        let (stayed, went) = change.cells(self.sheet, &self.ranges);
        let moved = |ranges: Vec<CellRange>, before: CellRef, sheet: SheetId| {
            let mut formulas = self.formulas.clone();
            for formula in &mut formulas {
                formula.offset(
                    i64::from(before.row) - i64::from(old.row),
                    i64::from(before.col) - i64::from(old.col),
                );
                formula.follow(change, self.sheet, sheet);
            }
            Placed {
                sheet,
                ranges,
                formulas,
            }
        };
        let mut out = Vec::new();
        if let Some(at) = corner(&stayed) {
            out.push(moved(stayed, change.before(self.sheet, at), self.sheet));
        }
        if let Some(at) = corner(&went)
            && let Some((_, to, rows, cols)) = change.cut()
            && let Some(before) = at.offset(-rows, -cols)
        {
            out.push(moved(went, before, to));
        }
        out
    }
}

/// The top left corner of the smallest range around all of `ranges`.
fn corner(ranges: &[CellRange]) -> Option<CellRef> {
    Some(CellRef::new(
        ranges.iter().map(|range| range.start.row).min()?,
        ranges.iter().map(|range| range.start.col).min()?,
    ))
}

/// The cells two ranges share.
pub(crate) fn intersection(a: &CellRange, b: &CellRange) -> Option<CellRange> {
    a.intersects(b).then(|| CellRange {
        start: CellRef::new(a.start.row.max(b.start.row), a.start.col.max(b.start.col)),
        end: CellRef::new(a.end.row.min(b.end.row), a.end.col.min(b.end.col)),
    })
}

/// The ranges less the cells of `hole`.
fn without(ranges: &[CellRange], hole: &CellRange) -> Vec<CellRange> {
    let mut left = Vec::new();
    for range in ranges {
        let Some(cut) = intersection(range, hole) else {
            left.push(*range);
            continue;
        };
        let (r, c) = (range, cut);
        if c.start.row > r.start.row {
            left.push(CellRange {
                start: r.start,
                end: CellRef::new(c.start.row - 1, r.end.col),
            });
        }
        if c.start.col > r.start.col {
            left.push(CellRange {
                start: CellRef::new(c.start.row, r.start.col),
                end: CellRef::new(c.end.row, c.start.col - 1),
            });
        }
        if c.end.col < r.end.col {
            left.push(CellRange {
                start: CellRef::new(c.start.row, c.end.col + 1),
                end: CellRef::new(c.end.row, r.end.col),
            });
        }
        if c.end.row < r.end.row {
            left.push(CellRange {
                start: CellRef::new(c.end.row + 1, r.start.col),
                end: r.end,
            });
        }
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(text: &str) -> CellRange {
        text.parse().unwrap()
    }

    fn at(text: &str) -> CellRef {
        text.parse().unwrap()
    }

    fn text(ranges: &[CellRange]) -> Vec<String> {
        ranges.iter().map(CellRange::to_string).collect()
    }

    const A: SheetId = SheetId(1);
    const B: SheetId = SheetId(2);

    #[test]
    fn rows_put_in_and_taken_out_move_cells() {
        let insert = Change::Shift {
            sheet: A,
            rows: true,
            at: 2,
            count: 3,
        };
        assert_eq!(insert.cell(A, at("B2")), Some((A, at("B2"))));
        assert_eq!(insert.cell(A, at("B3")), Some((A, at("B6"))));
        assert_eq!(insert.cell(B, at("B3")), Some((B, at("B3"))));
        assert_eq!(insert.range(A, range("A1:C4")), Some((A, range("A1:C7"))));
        assert_eq!(insert.before(A, at("B6")), at("B3"));
        let delete = Change::Shift {
            sheet: A,
            rows: false,
            at: 1,
            count: -2,
        };
        assert_eq!(delete.cell(A, at("C9")), None);
        assert_eq!(delete.cell(A, at("D9")), Some((A, at("B9"))));
        assert_eq!(delete.range(A, range("B1:C4")), None);
        assert_eq!(delete.before(A, at("B9")), at("D9"));
    }

    #[test]
    fn a_cut_takes_its_cells_and_leaves_a_hole() {
        let cut = Change::Move {
            from: A,
            range: range("B2:C3"),
            to: A,
            at: at("E5"),
        };
        assert_eq!(cut.cell(A, at("C3")), Some((A, at("F6"))));
        assert_eq!(cut.cell(A, at("E5")), None);
        let (stayed, went) = cut.cells(A, &[range("A1:D4"), range("E1:E9")]);
        assert_eq!(
            text(&stayed),
            ["A1:D1", "A2:A3", "D2:D3", "A4:D4", "E1:E4", "E7:E9"]
        );
        assert_eq!(text(&went), ["E5:F6"]);
        assert_eq!(cut.range(A, range("A1:D4")), Some((A, range("A1:D4"))));
        assert_eq!(cut.range(A, range("B2:B3")), Some((A, range("E5:E6"))));
    }

    #[test]
    fn formulas_stay_right_for_the_first_cell_left() {
        let formula = |text: &str| Template::read(text, |_| None);
        let write = |placed: &Placed| placed.formulas[0].write(|_| Some("Other".into()));
        let placed = Placed {
            sheet: A,
            ranges: vec![range("B5:B10")],
            formulas: vec![formula("$A5>B4")],
        };
        // The first two rows go: the rule is written for row 7, now 5.
        let delete = Change::Shift {
            sheet: A,
            rows: true,
            at: 4,
            count: -2,
        };
        let after = placed.clone().follow(&delete);
        assert_eq!(text(&after[0].ranges), ["B5:B8"]);
        assert_eq!(write(&after[0]), "$A5>#REF!");
        let insert = Change::Shift {
            sheet: A,
            rows: true,
            at: 0,
            count: 1,
        };
        let after = placed.clone().follow(&insert);
        assert_eq!(text(&after[0].ranges), ["B6:B11"]);
        assert_eq!(write(&after[0]), "$A6>B5");
        // A cut takes B7:B8 to D1 on another sheet.
        let cut = Change::Move {
            from: A,
            range: range("B7:B8"),
            to: B,
            at: at("D1"),
        };
        let after = placed.follow(&cut);
        assert_eq!(text(&after[0].ranges), ["B5:B6", "B9:B10"]);
        assert_eq!(write(&after[0]), "$A5>B4");
        assert_eq!(
            (after[1].sheet, text(&after[1].ranges)),
            (B, vec!["D1:D2".into()])
        );
        assert_eq!(write(&after[1]), "Other!$A7>Other!B6");
    }

    #[test]
    fn what_is_taken_back_leaves_the_trail_wherever_it_is() {
        let rows = |at: u32, count: i64| Change::Shift {
            sheet: A,
            rows: true,
            at,
            count,
        };
        let cut = Change::Move {
            from: A,
            range: range("A20:B21"),
            to: B,
            at: at("A1"),
        };
        let ids = [MoveId::new(), MoveId::new(), MoveId::new()];
        let trail_of = |changes: &[Change]| {
            let mut trail = Trail::default();
            for (change, id) in changes.iter().zip(ids) {
                trail.push(change.clone(), id);
            }
            trail
        };
        // Rows 5 and 6 went, then a row came in above and a range was cut.
        let mut trail = trail_of(&[rows(4, -2), rows(0, 1), cut.clone()]);
        // They come back, one row further down by now.
        trail.push_again(rows(5, 2), ids[0]);
        let cut_before = Change::Move {
            from: A,
            range: range("A22:B23"),
            to: B,
            at: at("A1"),
        };
        assert_eq!(trail.changes(), [rows(0, 1), cut_before]);
        // The last one, and one that takes nothing back.
        trail.push_again(trail.changes()[1].inverted(), ids[2]);
        assert_eq!(trail.changes(), [rows(0, 1)]);
        trail.push_again(rows(8, -1), ids[2]);
        assert_eq!(trail.changes(), [rows(0, 1), rows(8, -1)]);

        // Of two rows that went from one place, the one that comes back is
        // the one that was taken out by that edit.
        let mut trail = trail_of(&[rows(4, -1), rows(4, -1)]);
        trail.push_again(rows(4, 1), ids[0]);
        assert_eq!(trail.changes(), [rows(5, -1)]);
        let mut trail = trail_of(&[rows(4, -1), rows(4, -1)]);
        trail.push_again(rows(4, 1), ids[1]);
        assert_eq!(trail.changes(), [rows(4, -1)]);
        // Three rows that lay after the one that went.
        let mut trail = trail_of(&[rows(5, -1), rows(5, -3)]);
        trail.push_again(rows(5, 1), ids[0]);
        assert_eq!(trail.changes(), [rows(6, -3)]);
    }

    #[test]
    fn a_sort_moves_whole_lines_of_its_range() {
        let sort = Change::Sort {
            sheet: A,
            range: range("A2:B4"),
            rows: true,
            places: vec![2, 0, 1],
        };
        assert_eq!(sort.cell(A, at("B2")), Some((A, at("B4"))));
        assert_eq!(sort.cell(A, at("C2")), Some((A, at("C2"))));
        assert_eq!(sort.range(A, range("A2:A2")), Some((A, range("A2:A2"))));
    }
}
