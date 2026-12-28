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

mod dirty;
pub(crate) mod fixed;
mod groups;
pub(crate) mod hash;
mod kept;
mod options;
mod ranges;
pub(crate) mod spill;

pub(crate) use kept::{Kept, KeptSpill};
pub use options::Calculation;

use crate::changes::Changes;
use crate::formula::eval::{Book, Calc, Outcome, Work};
use crate::{
    Cell, CellContent, CellRange, CellRef, CellStyle, Change, DefinedName, Extent, Sheet, SheetId,
    Value,
};
use dirty::{Dirty, tag};
use fixed::Fixed;
use groups::{Changed, Groups, Run};
use hash::{QuickMap, QuickSet, key};
use ranges::Ranges;
use spill::Spills;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// After so many rounds, arrays that still change places because of each
/// other go round in a circle.
const MOST_ROUNDS: usize = 24;

/// What a workbook's formulas are calculated with. It is made from the
/// workbook when it is first needed; a copy of the workbook makes its own.
#[derive(Debug, Default)]
pub(crate) struct Engine {
    /// The rest is only there once the workbook has been looked through.
    loaded: Option<Box<Loaded>>,
    /// What formulas have spilled over the cells around them. A copy of the
    /// workbook shares it.
    spills: Arc<Spills>,
    /// The formulas that fill a set number of cells and have those to
    /// themselves.
    fixed: Arc<Fixed>,
    /// How many more there are that have not.
    pub broken: usize,
    /// Some formulas go round in a circle through what they spill.
    circular: bool,
    /// The formulas that go round in circles, as (sheet, row, column).
    circles: BTreeSet<(usize, u32, u32)>,
    /// Something waits to be calculated.
    pub stale: bool,
    /// 手动: what the formulas gave cannot be found again by calculating
    /// them, as something may wait.
    pub by_hand: bool,
}

impl Clone for Engine {
    fn clone(&self) -> Self {
        Engine {
            loaded: None,
            spills: self.spills.clone(),
            fixed: self.fixed.clone(),
            broken: self.broken,
            circular: self.circular,
            circles: self.circles.clone(),
            stale: self.stale,
            by_hand: self.by_hand,
        }
    }
}

/// The parts of a workbook that formulas are calculated from.
pub(crate) struct Parts<'a> {
    pub sheets: &'a mut [Sheet],
    pub names: &'a BTreeMap<String, DefinedName>,
    pub styles: &'a [CellStyle],
    pub options: Calculation,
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
    /// The formulas that fill a set number of cells, with those that have
    /// lost some of them.
    fixed: Fixed,
}

/// What a round of calculation leaves for the next.
struct Round {
    /// The ranges that arrays cover now and did not, or no longer do.
    reshaped: Vec<(usize, CellRef, CellRange)>,
    /// Formulas in circles that may go through what they spill.
    circles: Vec<(usize, CellRef)>,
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

    /// The number of cells a formula fills whatever it gives, if it has them
    /// to itself.
    pub fn fills(&self, sheet: usize, at: CellRef) -> Option<Extent> {
        self.fixed.get(&(sheet, at)).copied()
    }

    /// The ranges of the array formulas in a sheet that fill several cells.
    pub fn filled(&self, sheet: usize) -> impl Iterator<Item = CellRange> + '_ {
        let from = (sheet, CellRef::new(0, 0));
        let here = self
            .fixed
            .range(from..)
            .take_while(move |(place, _)| place.0 == sheet);
        let ranges = here.filter_map(|((_, at), extent)| extent.from(*at));
        ranges.filter(|range| range.len() > 1)
    }

    pub fn shared_spills(&self) -> &Arc<Spills> {
        &self.spills
    }

    /// The first formula that goes round in a circle: its sheet's place
    /// among the sheets, and its cell.
    pub fn circle(&self) -> Option<(usize, CellRef)> {
        let &(sheet, row, col) = self.circles.first()?;
        Some((sheet, CellRef::new(row, col)))
    }

    /// The formulas that may give something else each time they are
    /// calculated: those that tell the time or draw lots, those that go
    /// round in circles, and what depends on either.
    pub fn wavering(&mut self, parts: &mut Parts) -> Vec<(usize, CellRef)> {
        if self.loaded.is_none() {
            self.load(parts);
        }
        let Some(loaded) = &mut self.loaded else {
            return Vec::new();
        };
        let mut dirty = Dirty::default();
        loaded.mark_restless(&mut dirty);
        for &(sheet, row, col) in &self.circles {
            loaded.mark(&mut dirty, sheet, CellRef::new(row, col));
        }
        dirty.spread(&loaded.groups, &loaded.index, &self.spills);
        let work = loaded.work(&dirty.runs).into_iter();
        work.map(|work| (work.sheet, work.at)).collect()
    }

    /// Calculates what gives something else each time, and what depends on
    /// it.
    pub fn refresh(&mut self, parts: &mut Parts) {
        if self.loaded.is_none() {
            self.load(parts);
        }
        if let Some(loaded) = &mut self.loaded {
            let mut dirty = Dirty::default();
            loaded.mark_restless(&mut dirty);
            self.settle(parts, dirty);
            self.straighten(parts);
        }
    }

    /// Calculates the formulas of one sheet from what the others last gave.
    pub fn recalculate_sheet(&mut self, parts: &mut Parts, sheet: usize) {
        self.load(parts);
        if let Some(loaded) = &self.loaded {
            let mut dirty = Dirty::default();
            for (id, group) in loaded
                .groups
                .iter()
                .filter(|(_, group)| group.sheet == sheet)
            {
                dirty.add(id, group, group.first, group.last);
            }
            self.calculate_only(parts, dirty);
        }
    }

    /// Calculates every formula, looking through the workbook afresh.
    pub fn recalculate(&mut self, parts: &mut Parts) {
        self.stale = false;
        self.all(parts);
        self.straighten(parts);
    }

    fn all(&mut self, parts: &mut Parts) {
        self.load(parts);
        let Some(loaded) = &self.loaded else {
            return;
        };
        self.circles.clear();
        drop_orphans(&mut self.spills, &loaded.groups);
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
        let manual = parts.options.manual;
        // Lines put in or taken out give nearly every formula below them
        // another place.
        let shifted = |change: &Change| matches!(change, Change::Shift { .. });
        let shifted = changes.moves.iter().any(shifted);
        if shifted && !self.spills.is_bare() {
            let spills = Arc::make_mut(&mut self.spills);
            for change in &changes.moves {
                spills.follow(change);
            }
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
        // Where most formulas have been sorted, going through all of them
        // in order is faster than looking for each.
        let sorted = |change: &Change| match change {
            Change::Sort { sheet, range, .. } if !manual => {
                let cells = |sheet: usize| &parts.sheets[sheet].cells;
                let all: usize = (0..parts.sheets.len())
                    .map(|i| cells(i).formula_count())
                    .sum();
                let here = places.get(&sheet.0).map(|&sheet| cells(sheet));
                here.is_some_and(|cells| 2 * cells.formula_cells_in(*range).count() > all)
            }
            _ => false,
        };
        let shifted = shifted || changes.moves.iter().any(sorted);
        if shifted || changes.tables || !changes.sheets.is_empty() || (self.circular && !manual) {
            if manual {
                self.load(parts);
                self.stale = true;
                self.calculate_new(parts, &cells);
            } else {
                self.recalculate(parts);
            }
            return;
        }
        let known = self.loaded.is_some();
        let fixed = self.fixed.clone();
        // What formulas had spilled that have gone or are others now is
        // free again.
        let mut free = Vec::new();
        if !known {
            self.load(parts);
            if let Some(loaded) = &self.loaded {
                free = drop_orphans(&mut self.spills, &loaded.groups);
            }
        }
        let Some(loaded) = &mut self.loaded else {
            return;
        };
        // Where ranges were sorted, cut or pasted over, every cell may be
        // another.
        let mut stirred: Vec<(usize, CellRange)> = Vec::new();
        for change in &changes.moves {
            let ranges = match change {
                Change::Sort { sheet, range, .. } => [Some((sheet, *range)), None],
                Change::Move {
                    from,
                    range,
                    to,
                    at,
                } => {
                    let end = at.offset(i64::from(range.rows()) - 1, i64::from(range.cols()) - 1);
                    let there = end.map(|end| CellRange { start: *at, end });
                    [Some((from, *range)), there.map(|there| (to, there))]
                }
                Change::Shift { .. } => [None, None],
            };
            for (sheet, range) in ranges.into_iter().flatten() {
                let Some(&sheet) = places.get(&sheet.0) else {
                    continue;
                };
                stirred.push((sheet, range));
                let there = &parts.sheets[sheet].cells;
                if let Some(bounds) = there.bounds() {
                    loaded.uses(sheet, bounds.end);
                }
                let formulas = there.formula_cells_in(range);
                cells.extend(formulas.map(|(at, _)| (sheet, at.col, at.row)));
                cells.extend(loaded.groups.cells_in(sheet, range));
            }
        }
        if !stirred.is_empty() {
            cells.sort_unstable();
            cells.dedup();
        }
        let mut dirty = Dirty::default();
        let mut disturbed: Vec<(usize, CellRef)> = Vec::new();
        if !self.circles.is_empty() {
            for &(sheet, col, row) in &cells {
                self.circles.remove(&(sheet, row, col));
            }
        }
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
        // Those that fill a set number of cells, and do or do not as before.
        if !loaded.fixed.is_empty() || !fixed.is_empty() {
            self.fixed = Arc::new(fixed::with_room(&loaded.fixed, parts.sheets));
            self.broken = loaded.fixed.len() - self.fixed.len();
            for (sheet, range) in fixed::differing(&fixed, &self.fixed) {
                disturbed.push((sheet, range.start));
                self.spills.disturbed(sheet, range, &mut disturbed);
                free.push((sheet, range));
            }
        }
        for (sheet, range) in stirred {
            dirty.touch(&loaded.groups, &loaded.index, sheet, range);
            self.spills.disturbed(sheet, range, &mut disturbed);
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
        if !changes.rows_shown.is_empty() {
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
        if manual {
            self.stale |= !dirty.is_empty();
            self.calculate_new(parts, &cells);
            return;
        }
        self.settle(parts, dirty);
        self.straighten(parts);
    }

    /// Calculates those formulas of some cells that were just put there and
    /// have given nothing yet.
    fn calculate_new(&mut self, parts: &mut Parts, cells: &[(usize, u32, u32)]) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let mut new = Dirty::default();
        for &(sheet, col, row) in cells {
            let at = CellRef::new(row, col);
            let cell = parts.sheets[sheet].cell(at);
            if cell.is_some_and(|cell| cell.computed().is_empty()) {
                loaded.mark(&mut new, sheet, at);
            }
        }
        self.calculate_only(parts, new);
    }

    /// Calculates what is marked and nothing that depends on it.
    fn calculate_only(&mut self, parts: &mut Parts, dirty: Dirty) {
        let Some(mut loaded) = self.loaded.take() else {
            return;
        };
        loaded.book.now = crate::formula::clock::now();
        self.round(parts, &mut loaded, &dirty, &QuickSet::default());
        self.keep(loaded);
    }

    /// Calculates some formulas once, and puts what they give in the cells.
    fn round(
        &mut self,
        parts: &mut Parts,
        loaded: &mut Loaded,
        dirty: &Dirty,
        circular: &QuickSet<u64>,
    ) -> Round {
        let filled = self.fixed.clone();
        let Outcome {
            values,
            used,
            spills,
            reshaped,
            circles,
            round,
            restless,
        } = Calc::new(parts.sheets, &loaded.book, parts.styles)
            .with_spills(std::mem::take(&mut self.spills), circular)
            .within(std::mem::take(&mut loaded.used))
            .iterating(&parts.options)
            .filling(&filled)
            .run(loaded.work(&dirty.runs));
        loaded.used = used;
        self.spills = spills;
        loaded.restless.extend(restless);
        for (sheet, at, value) in values {
            if !self.circles.is_empty() {
                self.circles.remove(&(sheet, at.row, at.col));
            }
            set(parts.sheets, sheet, at, value);
        }
        self.circles
            .extend(round.into_iter().map(|(sheet, at)| (sheet, at.row, at.col)));
        Round { reshaped, circles }
    }

    /// Keeps what was loaded, unless it is worn: then it is made again when
    /// it is next needed.
    fn keep(&mut self, loaded: Box<Loaded>) {
        if !loaded.groups.is_worn() {
            self.loaded = Some(loaded);
        }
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
        let mut fixed = Fixed::new();
        for (i, sheet) in parts.sheets.iter().enumerate() {
            let formulas = sheet.cells.formula_cells().filter_map(|(at, cell)| {
                if let Some(extent) = cell.fills() {
                    fixed.insert((i, at), extent);
                }
                Some((at, cell.formula_text()?))
            });
            groups.load(i, formulas, &book);
            let mut bounds = sheet.cells.last();
            for (_, spill) in self.spills.on(i) {
                let (row, col) = bounds.unwrap_or_default();
                let end = spill.range.end;
                bounds = Some((row.max(end.row), col.max(end.col)));
            }
            used.push(bounds);
        }
        self.fixed = Arc::new(fixed::with_room(&fixed, parts.sheets));
        self.broken = fixed.len() - self.fixed.len();
        let mut loaded = Loaded {
            book,
            groups,
            index: Vec::new(),
            used,
            restless: QuickSet::default(),
            fixed,
        };
        loaded.index_all(parts.sheets.len());
        self.loaded = Some(Box::new(loaded));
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
            let Round { reshaped, circles } = self.round(parts, &mut loaded, &dirty, &circular);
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
        self.keep(loaded);
    }
}

/// Takes away what formulas have spilled that are no longer there, and gives
/// the ranges it was in.
fn drop_orphans(spills: &mut Arc<Spills>, groups: &Groups) -> Vec<(usize, CellRange)> {
    let orphans: Vec<(usize, CellRef)> = spills
        .all()
        .filter(|(sheet, at)| groups.at(*sheet, *at).is_none())
        .collect();
    if orphans.is_empty() {
        return Vec::new();
    }
    let spills = Arc::make_mut(spills);
    let gone = orphans.into_iter();
    gone.filter_map(|(sheet, at)| Some((sheet, spills.take(sheet, at)?)))
        .collect()
}

/// Puts what a formula gives in its cell. Only what is another value is
/// written, so that copies of the workbook go on sharing the rest.
fn set(sheets: &mut [Sheet], sheet: usize, at: CellRef, value: Value) {
    let cells = &mut sheets[sheet].cells;
    if cells.get(&at).is_some_and(|cell| *cell.computed() != value) {
        cells.update(&at, |cell| {
            if let CellContent::Formula { cached, .. } = &mut cell.content {
                *cached = value;
            }
        });
    }
}

impl Loaded {
    /// Notes that a cell of a sheet is in use.
    fn uses(&mut self, sheet: usize, at: CellRef) {
        let (row, col) = self.used[sheet].unwrap_or_default();
        self.used[sheet] = Some((row.max(at.row), col.max(at.col)));
    }

    /// Reads the changed cells of a column again: each a sheet, a column
    /// and a row.
    fn read_again(&mut self, data: &Sheet, sheet: usize, col: u32, cells: &[(usize, u32, u32)]) {
        let mut changed: Vec<Changed> = Vec::with_capacity(cells.len());
        for (.., row) in cells {
            let cell = data.cell(CellRef::new(*row, col));
            let at = CellRef::new(*row, col);
            if cell.is_some() {
                self.uses(sheet, at);
            }
            match cell.and_then(Cell::fills) {
                Some(extent) => {
                    self.fixed.insert((sheet, at), extent);
                }
                None => {
                    self.fixed.remove(&(sheet, at));
                }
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
