//! Where formulas that give arrays put their values: over the empty cells
//! below and to the right of their own.
//!
//! The values are not in the sheet, whose cells stay empty and can be typed
//! in; they are kept here, by the formula they are from.

use super::ranges::Ranges;
use crate::formula::eval::finish;
use crate::formula::value::Array;
use crate::{CellRange, CellRef, Change, SheetId, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A formula's cell, in an order that keeps the cells of a column together:
/// its sheet, column and row.
type Anchor = (usize, u32, u32);

fn anchor(sheet: usize, at: CellRef) -> Anchor {
    (sheet, at.col, at.row)
}

/// The values of one formula over its cells, its own the first.
#[derive(Clone, Debug)]
pub(crate) struct Spill {
    pub range: CellRange,
    pub values: Arc<Array>,
}

impl PartialEq for Spill {
    /// Whether they put the same in the same cells, however each array
    /// keeps it.
    fn eq(&self, other: &Spill) -> bool {
        self.range == other.range
            && (Arc::ptr_eq(&self.values, &other.values)
                || self.values == other.values
                || (self.range.iter()).all(|at| self.value(at) == other.value(at)))
    }
}

impl Spill {
    /// What it puts in a cell of its range.
    pub fn value(&self, at: CellRef) -> Value {
        let row = (at.row - self.range.start.row) as usize;
        let col = (at.col - self.range.start.col) as usize;
        finish(self.values.get(row, col).clone())
    }
}

/// Everything formulas have spilled in a workbook.
#[derive(Clone, Debug, Default)]
pub(crate) struct Spills {
    /// The workbook's sheets when it was last calculated, by which the
    /// anchors name them.
    pub order: Vec<SheetId>,
    from: BTreeMap<Anchor, Spill>,
    /// Those that found no room, and the room they want.
    blocked: BTreeMap<Anchor, CellRange>,
    /// By sheet, the ranges covered, tagged with the anchor's cell.
    covered: Vec<Ranges>,
    /// By sheet, how many formulas spill.
    counts: Vec<usize>,
}

fn tag(at: CellRef) -> u64 {
    u64::from(at.row) << 32 | u64::from(at.col)
}

fn untag(tag: u64) -> CellRef {
    CellRef::new((tag >> 32) as u32, tag as u32)
}

impl Spills {
    /// Whether nothing is spilled on a sheet.
    pub fn is_empty(&self, sheet: usize) -> bool {
        self.covered.get(sheet).is_none_or(Ranges::is_empty)
    }

    /// What a formula has spilled.
    pub fn get(&self, sheet: usize, at: CellRef) -> Option<&Spill> {
        self.from.get(&anchor(sheet, at))
    }

    /// The ranges spilled over by the formulas of a column between two rows.
    pub fn from(
        &self,
        sheet: usize,
        col: u32,
        first: u32,
        last: u32,
    ) -> impl Iterator<Item = CellRange> + '_ {
        self.from
            .range((sheet, col, first)..=(sheet, col, last))
            .map(|(_, spill)| spill.range)
    }

    /// Everything spilled on a sheet, with the cell of the formula.
    pub fn on(&self, sheet: usize) -> impl Iterator<Item = (CellRef, &Spill)> {
        self.from
            .range((sheet, 0, 0)..(sheet + 1, 0, 0))
            .map(|(_, spill)| (spill.range.start, spill))
    }

    /// The formulas whose spilled cells meet a range.
    pub fn meeting(&self, sheet: usize, range: CellRange) -> Vec<CellRef> {
        let mut found = Vec::new();
        if let Some(ranges) = self.covered.get(sheet) {
            ranges.meeting(range, |tag, covered| {
                let at = untag(tag);
                if self.get(sheet, at).is_some_and(|now| now.range == covered) {
                    found.push(at);
                }
            });
        }
        if found.len() > 1 {
            found.sort_unstable();
            found.dedup();
        }
        found
    }

    /// The formula that has spilled over a cell, which may be its own.
    pub fn over(&self, sheet: usize, at: CellRef) -> Option<&Spill> {
        if self.is_empty(sheet) {
            return None;
        }
        let from = self.meeting(sheet, CellRange::cell(at));
        self.get(sheet, *from.first()?)
    }

    /// Spills a formula's values, over a range that is free.
    pub fn put(&mut self, sheet: usize, spill: Spill) {
        let at = spill.range.start;
        self.blocked.remove(&anchor(sheet, at));
        let range = spill.range;
        let before = self.from.insert(anchor(sheet, at), spill);
        if before.as_ref().is_some_and(|before| before.range == range) {
            return;
        }
        if self.covered.len() <= sheet {
            self.covered.resize_with(sheet + 1, Ranges::default);
            self.counts.resize(sheet + 1, 0);
        }
        self.counts[sheet] += usize::from(before.is_none());
        let covered = &mut self.covered[sheet];
        if covered.len() > 64 + 4 * self.counts[sheet] {
            *covered = Ranges::default();
            let all: Vec<CellRange> = self.on(sheet).map(|(_, spill)| spill.range).collect();
            for range in all {
                self.covered[sheet].add(range, tag(range.start));
            }
        } else {
            covered.add(range, tag(at));
        }
    }

    /// Takes a formula's spilled values away, and gives the range they were
    /// in.
    pub fn take(&mut self, sheet: usize, at: CellRef) -> Option<CellRange> {
        self.blocked.remove(&anchor(sheet, at));
        let gone = self.from.remove(&anchor(sheet, at))?;
        self.counts[sheet] -= 1;
        if self.counts[sheet] == 0 {
            self.covered[sheet] = Ranges::default();
        }
        Some(gone.range)
    }

    /// Notes that a formula has no room for its values.
    pub fn block(&mut self, sheet: usize, wanted: CellRange) {
        self.blocked.insert(anchor(sheet, wanted.start), wanted);
    }

    /// Whether a formula has found no room.
    pub fn is_blocked(&self, sheet: usize, at: CellRef) -> bool {
        self.blocked.contains_key(&anchor(sheet, at))
    }

    /// Whether nothing is spilled or wants to be.
    pub fn is_bare(&self) -> bool {
        self.from.is_empty() && self.blocked.is_empty()
    }

    /// The formulas that have no room and want some of a range.
    pub fn blocked_by(&self, sheet: usize, range: CellRange, found: &mut Vec<(usize, CellRef)>) {
        found.extend(
            self.blocked
                .range((sheet, 0, 0)..(sheet + 1, 0, 0))
                .filter(|(_, wanted)| wanted.intersects(&range))
                .map(|(_, wanted)| (sheet, wanted.start)),
        );
    }

    /// The formulas that may have room, or no longer, after a change to
    /// some cells: those blocked that want them and those spilled there.
    pub fn disturbed(&self, sheet: usize, range: CellRange, found: &mut Vec<(usize, CellRef)>) {
        self.blocked_by(sheet, range, found);
        found.extend(self.meeting(sheet, range).into_iter().map(|at| (sheet, at)));
    }

    /// Every formula that spills or would: its sheet and cell.
    pub fn all(&self) -> impl Iterator<Item = (usize, CellRef)> + '_ {
        self.from
            .keys()
            .chain(self.blocked.keys())
            .map(|(sheet, col, row)| (*sheet, CellRef::new(*row, *col)))
    }

    /// Every formula on a sheet that spills or would.
    pub fn all_on(&self, sheet: usize) -> Vec<(usize, CellRef)> {
        let blocked = self.blocked.range((sheet, 0, 0)..(sheet + 1, 0, 0));
        self.on(sheet)
            .map(|(at, _)| (sheet, at))
            .chain(blocked.map(|(_, wanted)| (sheet, wanted.start)))
            .collect()
    }

    /// Takes what is spilled along with cells that moved. What would lie
    /// over another goes; the formulas are calculated again anyway.
    pub fn follow(&mut self, change: &Change) {
        let order = std::mem::take(&mut self.order);
        let spilled = std::mem::take(&mut self.from);
        self.clear();
        for ((sheet, ..), mut spill) in spilled {
            let Some((there, at)) = change.cell(order[sheet], spill.range.start) else {
                continue;
            };
            let Some(sheet) = order.iter().position(|id| *id == there) else {
                continue;
            };
            let (rows, cols) = (spill.range.rows(), spill.range.cols());
            let Some(end) = at.offset(i64::from(rows) - 1, i64::from(cols) - 1) else {
                continue;
            };
            spill.range = CellRange { start: at, end };
            if self.meeting(sheet, spill.range).is_empty() {
                self.put(sheet, spill);
            }
        }
        self.order = order;
    }

    /// Takes everything away.
    pub fn clear(&mut self) {
        self.from.clear();
        self.blocked.clear();
        self.covered.clear();
        self.counts.clear();
    }

    /// Follows the sheets to their new places, before every formula is
    /// calculated again.
    pub fn rearrange(&mut self, order: Vec<SheetId>) {
        let old = std::mem::replace(&mut self.order, order);
        if old == self.order {
            return;
        }
        let spilled = std::mem::take(&mut self.from);
        self.clear();
        for ((sheet, ..), spill) in spilled {
            let now = old
                .get(sheet)
                .and_then(|id| self.order.iter().position(|now| now == id));
            if let Some(now) = now {
                self.put(now, spill);
            }
        }
    }
}
