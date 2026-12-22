//! A part of a workbook: the sheet or the cells the user brought along to a
//! question to the assistant, and the cells it has filled since.
//!
//! What it writes may go into empty cells beside those too, where a total
//! or a new column belongs. Its formulas read the part only: what a formula
//! shows is read back as easily as what a cell holds.

use super::super::scope::{Alone, Scope};
use kernova_sheet::formula::{Expr, parse};
use kernova_sheet::{
    Cell, CellContent, CellRange, CellRef, Sheet, SheetId, SheetProps, StyleId, Value, Workbook,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// How much of a workbook the assistant may work on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkbookPart {
    Whole,
    Sheet(SheetId),
    Cells(Cells),
}

/// Some cells of a sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cells {
    sheet: SheetId,
    /// What the user selected.
    ranges: Vec<CellRange>,
    /// Cells filled since, beside those.
    added: BTreeSet<CellRef>,
}

/// Said to the model when an edit would have reached past the part.
const OUTSIDE: &str = "Not done: that would change, or take in, something the user did not bring along. Only the cells they brought and empty cells of the same sheet can be written, and what is brought cannot be copied from elsewhere. If the task needs more, ask the user to choose 这张工作表 or 整个工作簿 below the message box.";

/// The same of a formula.
const READS_OUTSIDE: &str = "Not done: a formula there would read cells the user did not bring along. Use only the cells they brought and the ones you have filled; if the task needs more, ask the user to choose 这张工作表 or 整个工作簿 below the message box.";

/// Said of a formula that fetches something.
const FETCHES: &str = "Not done: a formula there would fetch something from the internet, another program or another file. The assistant does not write such formulas.";

/// Said to the model when nothing of the part is left.
const GONE: &str = "The sheet the user brought along is not in the workbook any more. Tell them.";

/// Functions that fetch something from outside the workbook when a program
/// works them out, whether or not Kernova does.
const FETCHING: &[&str] = &[
    "CALL",
    "COPILOT",
    "CUBEKPIMEMBER",
    "CUBEMEMBER",
    "CUBEMEMBERPROPERTY",
    "CUBERANKEDMEMBER",
    "CUBESET",
    "CUBESETCOUNT",
    "CUBEVALUE",
    "EXEC",
    "IMAGE",
    "IMPORTDATA",
    "IMPORTFEED",
    "IMPORTHTML",
    "IMPORTRANGE",
    "IMPORTXML",
    "PY",
    "REGISTER.ID",
    "RTD",
    "SQL.REQUEST",
    "STOCKHISTORY",
    "WEBSERVICE",
];

/// Functions whose arguments do not say which cells they read.
const READING_ANYWHERE: &[&str] = &["EVALUATE", "INDIRECT", "OFFSET"];

impl WorkbookPart {
    /// Cells selected on a sheet.
    pub fn cells(sheet: SheetId, ranges: Vec<CellRange>) -> Self {
        WorkbookPart::Cells(Cells {
            sheet,
            ranges,
            added: BTreeSet::new(),
        })
    }

    fn contains(&self, sheet: SheetId, at: CellRef) -> bool {
        match self {
            WorkbookPart::Whole => true,
            WorkbookPart::Sheet(id) => *id == sheet,
            WorkbookPart::Cells(cells) => cells.sheet == sheet && cells.contains(at),
        }
    }

    fn sheet(&self) -> Option<SheetId> {
        match self {
            WorkbookPart::Whole => None,
            WorkbookPart::Sheet(id) => Some(*id),
            WorkbookPart::Cells(cells) => Some(cells.sheet),
        }
    }

    /// Whether everything outside the part is as it was, but for empty cells
    /// beside the cells brought along that are filled now.
    fn rest_kept(&self, before: &Workbook, after: &Workbook) -> bool {
        let Some(own) = self.sheet() else {
            return true;
        };
        let ids = |workbook: &Workbook| -> Vec<SheetId> {
            workbook.sheets().iter().map(Sheet::id).collect()
        };
        if ids(before) != ids(after)
            || before.active() != after.active()
            || before.meta() != after.meta()
            || self.names_outside(before) != self.names_outside(after)
        {
            return false;
        }
        let sheets = before.sheets().iter().zip(after.sheets());
        sheets.into_iter().all(|(was, now)| match self {
            _ if was.id() != own => {
                was.props() == now.props()
                    && was.cell_count() == now.cell_count()
                    && was
                        .cells()
                        .zip(now.cells())
                        .all(|(was, now)| was.0 == now.0 && same_input(Some(was.1), Some(now.1)))
            }
            WorkbookPart::Cells(cells) => cells.rest_kept(was, now),
            _ => true,
        })
    }

    /// The names that are not of the part.
    fn names_outside<'a>(&self, workbook: &'a Workbook) -> BTreeMap<&'a str, &'a str> {
        let own = match self {
            WorkbookPart::Sheet(id) => workbook.sheet(*id).map(Sheet::name),
            _ => None,
        };
        workbook
            .names()
            .filter(|defined| !own.is_some_and(|own| defined.is_only_on(own)))
            .map(|defined| (defined.name.as_str(), defined.refers_to.as_str()))
            .collect()
    }

    /// Whether the part holds the same after an edit as it does by itself
    /// after that edit.
    fn same_alone(&self, before: &Workbook, after: &Workbook, alone: &Workbook) -> bool {
        let Some(own) = self.sheet() else {
            return true;
        };
        let (Some(was), Some(now), Some(alone_now)) =
            (before.sheet(own), after.sheet(own), alone.sheet(own))
        else {
            return false;
        };
        let same = |at: CellRef| {
            content(now.cell(at)) == content(alone_now.cell(at))
                // An empty cell beside the part keeps the look it has.
                && (!self.contains(own, at)
                    || after.cell_style(own, at) == alone.cell_style(own, at))
        };
        let new = |at: CellRef| !is_filled(was.cell(at)) && !same_input(was.cell(at), now.cell(at));
        alone_now.cells().all(|(at, _)| same(at))
            && now
                .cells()
                .all(|(at, _)| !(self.contains(own, at) || new(at)) || same(at))
    }

    /// Whether the formulas an edit wrote may be there.
    fn formulas_allowed(&self, before: &Workbook, after: &Workbook) -> Result<(), &'static str> {
        let any = after.active();
        let names_fetch = after
            .names()
            .filter(|defined| before.defined_name(&defined.name) != Some(defined))
            .any(|defined| Reads::of(after, any, &defined.refers_to).fetches);
        if names_fetch {
            return Err(FETCHES);
        }
        // What formulas of the part read already.
        let mut known: Option<Reads> = None;
        for sheet in after.sheets() {
            let id = sheet.id();
            let old = before.sheet(id);
            for (at, cell) in sheet.cells() {
                let Some(text) = cell.formula_text() else {
                    continue;
                };
                let was = old
                    .and_then(|old| old.cell(at))
                    .and_then(Cell::formula_text);
                if was == Some(text) {
                    continue;
                }
                let reads = Reads::of(after, id, text);
                let known = known.get_or_insert_with(|| self.reads(before));
                if reads.fetches && !known.fetches {
                    return Err(FETCHES);
                }
                if *self == WorkbookPart::Whole {
                    continue;
                }
                let covered = reads.areas.iter().all(|(on, area)| {
                    self.covers(before, after, *on, *area) || known.covers(*on, *area)
                });
                if !covered || (reads.anywhere && !known.anywhere) {
                    return Err(READS_OUTSIDE);
                }
            }
        }
        Ok(())
    }

    /// Everything the formulas of the part read.
    fn reads(&self, workbook: &Workbook) -> Reads {
        let mut all = Reads::default();
        let mut seen = HashSet::new();
        for sheet in workbook.sheets() {
            for (at, cell) in sheet.cells() {
                if self.contains(sheet.id(), at)
                    && let Some(text) = cell.formula_text()
                    && seen.insert((sheet.id(), text))
                {
                    all.add(workbook, sheet.id(), text);
                }
            }
        }
        all
    }

    /// Whether no cell of an area holds something that is not of the part.
    fn covers(&self, before: &Workbook, after: &Workbook, on: SheetId, area: CellRange) -> bool {
        if self.sheet() != Some(on) {
            return false;
        }
        let (Some(was), Some(now)) = (before.sheet(on), after.sheet(on)) else {
            return false;
        };
        // Filled now, by this edit or an earlier one, or not at all.
        let open = |at: CellRef| {
            self.contains(on, at) || !is_filled(now.cell(at)) || !is_filled(was.cell(at))
        };
        match area.len() <= now.cell_count() as u64 {
            true => area.iter().all(open),
            false => now
                .cells()
                .filter(|(at, _)| area.contains(*at))
                .all(|(at, _)| open(at)),
        }
    }
}

impl Scope<Workbook> for WorkbookPart {
    fn alone(&self, workbook: &Workbook) -> Alone<Workbook> {
        let part = match self {
            WorkbookPart::Whole => return Alone::Whole,
            WorkbookPart::Sheet(id) => workbook.only_sheet(*id),
            WorkbookPart::Cells(cells) => workbook.excerpt(cells.sheet, |at| cells.contains(at)),
        };
        part.map_or(Alone::Gone(GONE), |part| Alone::Part(Box::new(part)))
    }

    fn check(
        &self,
        before: &Workbook,
        after: &Workbook,
        alone: Option<&Workbook>,
    ) -> Result<(), &'static str> {
        if !self.rest_kept(before, after)
            || alone.is_some_and(|alone| !self.same_alone(before, after, alone))
        {
            return Err(OUTSIDE);
        }
        self.formulas_allowed(before, after)
    }

    fn grow(&mut self, before: &Workbook, after: &Workbook) {
        let WorkbookPart::Cells(cells) = self else {
            return;
        };
        let (Some(was), Some(now)) = (before.sheet(cells.sheet), after.sheet(cells.sheet)) else {
            return;
        };
        let new: Vec<CellRef> = now
            .cells()
            .filter(|(at, cell)| is_filled(Some(cell)) && !is_filled(was.cell(*at)))
            .map(|(at, _)| at)
            .filter(|at| !cells.contains(*at))
            .collect();
        cells.added.extend(new);
    }
}

impl Cells {
    fn contains(&self, at: CellRef) -> bool {
        self.ranges.iter().any(|range| range.contains(at)) || self.added.contains(&at)
    }

    /// Whether the sheet is as it was apart from these cells, the ones that
    /// were empty, and the sizes of the rows and columns these are in.
    fn rest_kept(&self, was: &Sheet, now: &Sheet) -> bool {
        let sizes_kept = |was: &BTreeMap<u32, f64>, now: &BTreeMap<u32, f64>, line: Line| {
            let lines: BTreeSet<&u32> = was.keys().chain(now.keys()).collect();
            lines
                .into_iter()
                .all(|index| was.get(index) == now.get(index) || self.is_on(line, *index))
        };
        let (old, new) = (was.props(), now.props());
        let merges_kept = old
            .merges
            .iter()
            .filter(|merge| !new.merges.contains(merge))
            .chain(
                new.merges
                    .iter()
                    .filter(|merge| !old.merges.contains(merge)),
            )
            .all(|merge| {
                let mut filled = was.cells().filter(|(at, _)| merge.contains(*at));
                filled.all(|(at, cell)| self.contains(at) || !is_filled(Some(cell)))
            });
        let others = |props: &SheetProps| SheetProps {
            columns: BTreeMap::new(),
            rows: BTreeMap::new(),
            merges: Vec::new(),
            ..props.clone()
        };
        let kept = |at: CellRef| {
            self.contains(at) || !is_filled(was.cell(at)) || same_input(was.cell(at), now.cell(at))
        };
        sizes_kept(&old.columns, &new.columns, Line::Column)
            && sizes_kept(&old.rows, &new.rows, Line::Row)
            && merges_kept
            && others(old) == others(new)
            && was.cells().all(|(at, _)| kept(at))
    }

    /// Whether some of these cells are in a row or a column.
    fn is_on(&self, line: Line, index: u32) -> bool {
        let in_range = |range: &CellRange| match line {
            Line::Row => (range.start.row..=range.end.row).contains(&index),
            Line::Column => (range.start.col..=range.end.col).contains(&index),
        };
        let in_cell = |at: &CellRef| match line {
            Line::Row => at.row == index,
            Line::Column => at.col == index,
        };
        self.ranges.iter().any(in_range) || self.added.iter().any(in_cell)
    }
}

#[derive(Clone, Copy)]
enum Line {
    Row,
    Column,
}

/// What formulas read.
#[derive(Default)]
struct Reads {
    areas: HashSet<(SheetId, CellRange)>,
    /// Which cells is not to be seen in the formula.
    anywhere: bool,
    /// Something outside the workbook.
    fetches: bool,
}

impl Reads {
    fn of(workbook: &Workbook, on: SheetId, formula: &str) -> Self {
        let mut reads = Reads::default();
        reads.add(workbook, on, formula);
        reads
    }

    fn add(&mut self, workbook: &Workbook, on: SheetId, formula: &str) {
        match parse(formula) {
            Ok(formula) => self.add_expr(workbook, on, &formula, 0),
            Err(_) => self.anywhere = true,
        }
    }

    fn add_expr(&mut self, workbook: &Workbook, on: SheetId, formula: &Expr, depth: usize) {
        formula.visit_refs(&mut |reference| {
            let on = match reference.sheet.as_deref() {
                None => Some(on),
                Some(name) => {
                    // Of another file: [预算.xlsx]Sheet1.
                    self.fetches |= name.contains('[');
                    workbook.sheet_by_name(name).map(Sheet::id)
                }
            };
            let (top, left, bottom, right) = reference.area.bounds();
            let area = CellRange::new(CellRef::new(top, left), CellRef::new(bottom, right));
            match on {
                Some(on) => drop(self.areas.insert((on, area))),
                None => self.anywhere = true,
            }
        });
        formula.visit_calls(&mut |name| {
            self.fetches |= FETCHING.contains(&name);
            self.anywhere |= READING_ANYWHERE.contains(&name);
        });
        let mut names = Vec::new();
        formula.visit_names(&mut |name| names.push(name.to_owned()));
        for name in names {
            let Some(defined) = workbook.defined_name(&name) else {
                continue;
            };
            // Names may go in a circle.
            match parse(&defined.refers_to) {
                Ok(formula) if depth < 8 => self.add_expr(workbook, on, &formula, depth + 1),
                _ => self.anywhere = true,
            }
        }
    }

    fn covers(&self, on: SheetId, area: CellRange) -> bool {
        self.areas.contains(&(on, area))
            || self.areas.iter().any(|(sheet, known)| {
                *sheet == on && known.contains(area.start) && known.contains(area.end)
            })
    }
}

/// What was put in a cell, whatever its formula last gave; `None` in one
/// that holds nothing or only a format.
#[derive(PartialEq)]
enum Input<'a> {
    Value(&'a Value),
    Formula(&'a str),
}

fn content(cell: Option<&Cell>) -> Option<Input<'_>> {
    match &cell?.content {
        CellContent::Value(Value::Empty) => None,
        CellContent::Value(value) => Some(Input::Value(value)),
        CellContent::Formula { text, .. } => Some(Input::Formula(text)),
    }
}

fn is_filled(cell: Option<&Cell>) -> bool {
    content(cell).is_some()
}

/// Whether two cells hold the same and look the same.
fn same_input(a: Option<&Cell>, b: Option<&Cell>) -> bool {
    let style = |cell: Option<&Cell>| cell.map_or(StyleId::DEFAULT, |cell| cell.style);
    content(a) == content(b) && style(a) == style(b)
}
