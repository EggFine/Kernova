//! Keeping a workbook's formulas calculated.
//!
//! The [`Engine`] holds the workbook's formulas ready to calculate, in
//! [`groups`] of those filled down a column, and an index of the ranges
//! they read. After an edit it finds the formulas that depend on what
//! changed ([`dirty`]) and calculates those and no others, in an order that
//! the calculation finds itself: a formula that reads one still to be
//! calculated waits for it (see [`eval`](crate::formula::eval)).
//!
//! Formulas that give arrays put their values in the cells around them
//! ([`spill`]). How large an array is only shows once it is calculated, so
//! what depends on cells newly covered, or free again, is calculated in
//! another round.

mod changes;
mod dirty;
mod groups;
pub(crate) mod hash;
mod ranges;
pub(crate) mod spill;

pub(crate) use changes::Changes;

use crate::formula::eval::{Book, Calc, Outcome, Work};
use crate::{Cell, CellContent, CellRange, CellRef, CellStyle, DefinedName, Sheet, SheetId, Value};
use dirty::{Dirty, tag};
use groups::{Changed, Groups, Run};
use hash::{QuickMap, QuickSet, key};
use ranges::Ranges;
use spill::Spills;
use std::collections::BTreeMap;
use std::sync::Arc;

/// After so many rounds, arrays that still change places because of each
/// other go round in a circle.
const MOST_ROUNDS: usize = 24;

/// What a workbook's formulas are calculated with. It is made from the
/// workbook when it is first needed; a copy of the workbook makes its own.
#[derive(Debug, Default)]
pub(crate) struct Engine {
    /// The rest is only there once the workbook has been looked through.
    loaded: Option<Loaded>,
    /// What formulas have spilled over the cells around them. A copy of the
    /// workbook shares it.
    spills: Arc<Spills>,
    /// Some formulas go round in a circle through what they spill.
    circular: bool,
}

impl Clone for Engine {
    fn clone(&self) -> Self {
        Engine {
            loaded: None,
            spills: self.spills.clone(),
            circular: self.circular,
        }
    }
}

/// The parts of a workbook that formulas are calculated from.
pub(crate) struct Parts<'a> {
    pub sheets: &'a mut [Sheet],
    pub names: &'a BTreeMap<String, DefinedName>,
    pub styles: &'a [CellStyle],
}

#[derive(Debug)]
struct Loaded {
    book: Book,
    groups: Groups,
    /// By sheet, the ranges formulas read.
    index: Vec<Ranges>,
    /// By sheet, the last row and column in use, or that once were.
    used: Vec<Option<(u32, u32)>>,
    /// Formulas found to read what only their values tell.
    restless: QuickSet<u64>,
}

impl Engine {
    /// What formulas have spilled over the cells around them.
    pub fn spills(&self) -> &Spills {
        &self.spills
    }

    /// For a workbook with one sheet of this one: what is spilled there
    /// over the ranges `kept` picks.
    pub fn only(&self, sheet: SheetId, kept: impl Fn(CellRange) -> bool) -> Engine {
        let mut spills = Spills::default();
        spills.order = vec![sheet];
        if let Some(i) = self.spills.order.iter().position(|id| *id == sheet) {
            for (_, spill) in self.spills.on(i).filter(|(_, spill)| kept(spill.range)) {
                spills.put(0, spill.clone());
            }
        }
        Engine {
            spills: Arc::new(spills),
            ..Engine::default()
        }
    }

    pub fn shared_spills(&self) -> &Arc<Spills> {
        &self.spills
    }

    /// Calculates every formula, looking through the workbook afresh.
    pub fn recalculate(&mut self, parts: &mut Parts) {
        self.all(parts);
        self.straighten(parts);
    }

    fn all(&mut self, parts: &mut Parts) {
        self.load(parts);
        let Some(loaded) = &self.loaded else {
            return;
        };
        let mut dirty = Dirty::default();
        for (id, group) in loaded.groups.iter() {
            dirty.add(id, group, group.first, group.last);
        }
        self.settle(parts, dirty);
    }

    /// Calculates everything once more from the start if formulas go round
    /// in a circle through what they spill: which of them then give way
    /// must not depend on what was spilled before.
    fn straighten(&mut self, parts: &mut Parts) {
        if self.circular {
            Arc::make_mut(&mut self.spills).clear();
            self.all(parts);
        }
    }

    /// Calculates what depends on some changes, which the workbook has
    /// already.
    pub fn update(&mut self, parts: &mut Parts, changes: &Changes) {
        if changes.is_empty() {
            return;
        }
        if changes.sheets || self.circular {
            self.recalculate(parts);
            return;
        }
        let places: QuickMap<u64, usize> = parts
            .sheets
            .iter()
            .enumerate()
            .map(|(i, sheet)| (sheet.id().0, i))
            .collect();
        let mut cells: Vec<(usize, u32, u32)> = changes
            .cells
            .iter()
            .filter_map(|(sheet, at)| Some((*places.get(&sheet.0)?, at.col, at.row)))
            .collect();
        cells.sort_unstable();
        cells.dedup();
        let known = self.loaded.is_some();
        if !known {
            self.load(parts);
        }
        let Some(loaded) = &mut self.loaded else {
            return;
        };
        let mut dirty = Dirty::default();
        let mut disturbed: Vec<(usize, CellRef)> = Vec::new();
        // What formulas had spilled that have gone or are others now is
        // free again.
        let mut free = Vec::new();
        if !self.spills.is_bare() {
            let spills = Arc::make_mut(&mut self.spills);
            for (sheet, col, row) in &cells {
                if let Some(range) = spills.take(*sheet, CellRef::new(*row, *col)) {
                    free.push((*sheet, range));
                }
            }
        }
        if changes.names {
            loaded.book.define(parts.names);
            let named: Vec<(usize, u32, u32, u32)> = loaded
                .groups
                .iter()
                .filter(|(_, group)| group.code.reads.named)
                .map(|(_, group)| (group.sheet, group.col, group.first, group.last))
                .collect();
            for (sheet, col, first, last) in named {
                cells.extend((first..=last).map(|row| (sheet, col, row)));
            }
            cells.sort_unstable();
            cells.dedup();
        }
        let columns = || cells.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1));
        if known {
            for cells in columns() {
                let (sheet, col, _) = cells[0];
                loaded.read_again(&parts.sheets[sheet], sheet, col, cells);
            }
        }
        for cells in columns() {
            let (sheet, col, _) = cells[0];
            // The formulas themselves, those that read the cells, and
            // those that spill there or would.
            for rows in cells.chunk_by(|a, b| a.2 + 1 == b.2) {
                let (first, last) = (rows[0].2, rows[rows.len() - 1].2);
                let range = ranges::column(col, first, last);
                for &id in loaded.groups.in_rows(sheet, col, first, last) {
                    if let Some(group) = loaded.groups.get(id) {
                        dirty.add(id, group, group.first.max(first), group.last.min(last));
                    }
                }
                dirty.touch(&loaded.groups, &loaded.index, sheet, range);
                self.spills.disturbed(sheet, range, &mut disturbed);
            }
        }
        for sheet in &changes.merged {
            if let Some(&sheet) = places.get(&sheet.0) {
                disturbed.extend(self.spills.all_on(sheet));
            }
        }
        for (sheet, at) in disturbed {
            loaded.mark(&mut dirty, sheet, at);
        }
        loaded.mark_restless(&mut dirty);
        if changes.rows_shown {
            for (id, group) in loaded.groups.iter() {
                if group.code.reads.shown {
                    dirty.add(id, group, group.first, group.last);
                }
            }
        }
        let Some(loaded) = &self.loaded else {
            return;
        };
        for (sheet, range) in free {
            self.freed(loaded, &mut dirty, sheet, range);
        }
        self.settle(parts, dirty);
        self.straighten(parts);
    }

    /// Marks what cells that have been covered or freed concern.
    fn freed(&self, loaded: &Loaded, dirty: &mut Dirty, sheet: usize, range: CellRange) {
        dirty.touch(&loaded.groups, &loaded.index, sheet, range);
        let mut disturbed = Vec::new();
        self.spills.blocked_by(sheet, range, &mut disturbed);
        for (sheet, at) in disturbed {
            loaded.mark(dirty, sheet, at);
        }
    }

    /// Looks through the whole workbook.
    fn load(&mut self, parts: &mut Parts) {
        let order: Vec<SheetId> = parts.sheets.iter().map(Sheet::id).collect();
        if self.spills.order != order {
            Arc::make_mut(&mut self.spills).rearrange(order);
        }
        let book = Book::new(parts.sheets, parts.names);
        let mut groups = Groups::default();
        let mut used = Vec::new();
        for (i, sheet) in parts.sheets.iter().enumerate() {
            let mut bounds: Option<(u32, u32)> = None;
            let formulas = sheet.cells.iter().filter_map(|(at, cell)| {
                let (row, col) = bounds.unwrap_or_default();
                bounds = Some((row.max(at.row), col.max(at.col)));
                Some((*at, cell.formula_text()?))
            });
            groups.load(i, formulas, &book);
            for (_, spill) in self.spills.on(i) {
                let (row, col) = bounds.unwrap_or_default();
                let end = spill.range.end;
                bounds = Some((row.max(end.row), col.max(end.col)));
            }
            used.push(bounds);
        }
        let mut loaded = Loaded {
            book,
            groups,
            index: Vec::new(),
            used,
            restless: QuickSet::default(),
        };
        loaded.index_all(parts.sheets.len());
        self.loaded = Some(loaded);
    }

    /// Calculates what is marked and what depends on it, round by round
    /// until no array changes its size.
    fn settle(&mut self, parts: &mut Parts, mut dirty: Dirty) {
        let Some(mut loaded) = self.loaded.take() else {
            return;
        };
        loaded.book.now = crate::formula::clock::now();
        // Formulas that go round in a circle through what they spill, and
        // those that move each other's arrays round and round. The first
        // time a circle is found the array may only have been there from
        // before.
        let mut suspected: QuickSet<u64> = QuickSet::default();
        let mut circular: QuickSet<u64> = QuickSet::default();
        for round in 0.. {
            if dirty.is_empty() {
                break;
            }
            dirty.spread(&loaded.groups, &loaded.index, &self.spills);
            let Outcome {
                values,
                used,
                spills,
                reshaped,
                circles,
                restless,
            } = Calc::new(parts.sheets, &loaded.book, parts.styles)
                .with_spills(std::mem::take(&mut self.spills), &circular)
                .within(std::mem::take(&mut loaded.used))
                .run(loaded.work(&dirty.runs));
            loaded.used = used;
            self.spills = spills;
            loaded.restless.extend(restless);
            for (sheet, at, value) in values {
                set(parts.sheets, sheet, at, value);
            }
            dirty = Dirty::default();
            for (sheet, at) in circles {
                if !suspected.insert(key(sheet, at)) {
                    circular.insert(key(sheet, at));
                }
            }
            if !reshaped.is_empty() {
                loaded.mark_restless(&mut dirty);
            }
            for (sheet, at, range) in reshaped {
                if round >= MOST_ROUNDS {
                    circular.insert(key(sheet, at));
                    loaded.mark(&mut dirty, sheet, at);
                }
                self.freed(&loaded, &mut dirty, sheet, range);
            }
        }
        self.circular = !circular.is_empty();
        // Worn ones are made again when they are next needed.
        if !loaded.groups.is_worn() {
            self.loaded = Some(loaded);
        }
    }
}

/// Puts what a formula gives in its cell.
fn set(sheets: &mut [Sheet], sheet: usize, at: CellRef, value: Value) {
    if let Some(Cell {
        content: CellContent::Formula { cached, .. },
        ..
    }) = sheets[sheet].cells.get_mut(&at)
    {
        *cached = value;
    }
}

impl Loaded {
    /// Reads the changed cells of a column again: each a sheet, a column
    /// and a row.
    fn read_again(&mut self, data: &Sheet, sheet: usize, col: u32, cells: &[(usize, u32, u32)]) {
        let mut changed: Vec<Changed> = Vec::with_capacity(cells.len());
        for (.., row) in cells {
            let cell = data.cell(CellRef::new(*row, col));
            if cell.is_some() {
                let (last_row, last_col) = self.used[sheet].unwrap_or_default();
                self.used[sheet] = Some((last_row.max(*row), last_col.max(col)));
            }
            changed.push((*row, cell.and_then(Cell::formula_text)));
        }
        for run in self.groups.change(sheet, col, &changed, &self.book) {
            self.index_run(run);
        }
    }

    fn index_all(&mut self, sheets: usize) {
        self.index.clear();
        self.index.resize_with(sheets, Ranges::default);
        for (id, group) in self.groups.iter() {
            for (which, sheet, range) in group.footprints() {
                if let Some(ranges) = self.index.get_mut(sheet) {
                    ranges.add(range, tag(id, which));
                }
            }
        }
    }

    fn index_run(&mut self, run: Run) {
        let Some(group) = self.groups.get(run.group) else {
            return;
        };
        let part = groups::Group {
            first: run.first,
            last: run.last,
            ..group.clone()
        };
        for (which, sheet, range) in part.footprints() {
            if let Some(ranges) = self.index.get_mut(sheet) {
                ranges.add(range, tag(run.group, which));
            }
        }
    }

    /// Marks the formula in a cell, if there is one.
    fn mark(&self, dirty: &mut Dirty, sheet: usize, at: CellRef) -> bool {
        let Some(id) = self.groups.at(sheet, at) else {
            return false;
        };
        if let Some(group) = self.groups.get(id) {
            dirty.add(id, group, at.row, at.row);
        }
        true
    }

    /// Marks the formulas that read what only their values tell, or give
    /// something else each time.
    fn mark_restless(&mut self, dirty: &mut Dirty) {
        for (id, group) in self.groups.iter() {
            if group.code.reads.restless {
                dirty.add(id, group, group.first, group.last);
            }
        }
        let cells: Vec<u64> = self.restless.iter().copied().collect();
        for cell in cells {
            let (sheet, at) = hash::unkey(cell);
            if !self.mark(dirty, sheet, at) {
                self.restless.remove(&cell);
            }
        }
    }

    /// The formulas of some runs, to be calculated.
    fn work(&self, runs: &[Run]) -> Vec<Work> {
        let count: usize = runs
            .iter()
            .map(|run| (run.last - run.first) as usize + 1)
            .sum();
        let mut work = Vec::with_capacity(count);
        for run in runs {
            let Some(group) = self.groups.get(run.group) else {
                continue;
            };
            work.extend((run.first..=run.last).map(|row| Work {
                sheet: group.sheet,
                at: CellRef::new(row, group.col),
                node: group.code.node.clone(),
            }));
        }
        work
    }
}
