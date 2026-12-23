//! A part of a workbook: the sheet or the cells the user brought along to a
//! question to the assistant, and the cells it has filled since.
//!
//! What it writes may go into empty cells beside those too, where a total
//! or a new column belongs. Its formulas read the part only: what a formula
//! shows is read back as easily as what a cell holds.

use super::super::scope::{Alone, Scope, Untold};
use super::address;
use kernova_sheet::formula::{Addr, Area, Expr, Reference, going_out, is_known, parse};
use kernova_sheet::{
    Cell, CellContent, CellRange, CellRef, Object, Sheet, SheetId, SheetProps, StyleId, Value,
    Workbook,
};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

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
const FETCHES: &str = "Not done: a formula there would fetch something from the internet, another program or another file, or lead there. The assistant neither writes such formulas nor changes what they send.";

/// Said of a formula Kernova cannot tell what it does.
const UNKNOWN: &str =
    "Not done: a formula there uses a function Kernova does not know. Use only functions it knows.";

/// Said to the model when nothing of the part is left.
const GONE: &str = "The sheet the user brought along is not in the workbook any more. Tell them.";

/// Functions that fetch something from outside the workbook, or send
/// something there, when a program works them out or the user follows them,
/// and that Kernova does not have. Those it has are marked where they are:
/// see [`is_fetching`].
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
    "DDE",
    "DETECTLANGUAGE",
    "EXEC",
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
    "TRANSLATE",
];

/// Whether a function fetches or sends something, or tells of the computer,
/// by its name in upper case.
fn is_fetching(function: &str) -> bool {
    FETCHING.contains(&function) || going_out().any(|name| name == function)
}

/// What files put before the names of newer functions.
const PREFIXES: &[&str] = &["_XLFN.", "_XLWS.", "_XLUDF."];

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
                    && was.objects() == now.objects()
                    && was.cell_count() == now.cell_count()
                    && was
                        .cells()
                        .zip(now.cells())
                        .all(|(was, now)| was.0 == now.0 && same_input(Some(was.1), Some(now.1)))
            }
            WorkbookPart::Cells(cells) => {
                cells.rest_kept(was, now, &self.spilled_outside(before, own))
            }
            _ => true,
        })
    }

    /// What formulas outside the part fill beside their own cells. Those
    /// cells hold nothing themselves, but what they show is not of the part.
    fn spilled_outside(&self, workbook: &Workbook, on: SheetId) -> Vec<CellRange> {
        workbook
            .spills(on)
            .filter(|range| !self.contains(on, range.start))
            .collect()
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
            let look = after.cell_style(own, at);
            content(now.cell(at)) == content(alone_now.cell(at))
                // An empty cell beside the part may keep the look it has.
                && (look == alone.cell_style(own, at)
                    || !self.contains(own, at) && look == before.cell_style(own, at))
        };
        let new = |at: CellRef| !is_filled(was.cell(at)) && !same_input(was.cell(at), now.cell(at));
        alone_now.cells().all(|(at, _)| same(at))
            && now
                .cells()
                .all(|(at, _)| !(self.contains(own, at) || new(at)) || same(at))
    }

    /// Whether the formulas an edit leaves may be there.
    fn formulas_allowed(&self, before: &Workbook, after: &Workbook) -> Result<(), &'static str> {
        // Those that fetch something send what they sent before, wherever
        // they are now: neither a new one, nor other cells for an old one.
        if !sent(before).is_superset(&sent(after)) {
            return Err(FETCHES);
        }
        let known = OnceCell::new();
        let known = || known.get_or_init(|| self.known(before));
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
                let Ok(formula) = parse(text) else {
                    match known().unread.contains(text) {
                        true => continue,
                        false => return Err(UNKNOWN),
                    }
                };
                let reads = Reads::of(after, id, &formula);
                let whole = *self == WorkbookPart::Whole;
                let some = matches!(self, WorkbookPart::Cells(_));
                let inside = whole
                    || !(reads.anywhere || reads.finds && some)
                        && reads
                            .areas
                            .iter()
                            .all(|(on, area)| self.covers(before, after, *on, *area));
                if inside && !reads.unknown {
                    continue;
                }
                // As one that is there takes it in, and so for a formula
                // that has moved or is filled on.
                let refusal = if inside { UNKNOWN } else { READS_OUTSIDE };
                if !known()
                    .forms
                    .contains(&self.form(before, after, id, &formula))
                    || !inside
                        && (reads.anywhere || reads.finds)
                        && !known().uses.contains(&reads.used(after))
                {
                    return Err(refusal);
                }
            }
        }
        Ok(())
    }

    /// What the formulas of the part are like.
    fn known(&self, workbook: &Workbook) -> Known {
        let mut known = Known::default();
        let mut seen = HashSet::new();
        for sheet in workbook.sheets() {
            let id = sheet.id();
            for (at, cell) in sheet.cells() {
                let Some(text) = cell.formula_text() else {
                    continue;
                };
                if !self.contains(id, at) || !seen.insert((id, text)) {
                    continue;
                }
                let Ok(formula) = parse(text) else {
                    known.unread.insert(text.to_owned());
                    continue;
                };
                known
                    .forms
                    .insert(self.form(workbook, workbook, id, &formula));
                let reads = Reads::of(workbook, id, &formula);
                if reads.anywhere || reads.finds {
                    known.uses.insert(reads.used(workbook));
                }
            }
        }
        known
    }

    /// A formula with its references to the part left open and the others
    /// written in full: how it takes in what is not of the part.
    fn form(&self, before: &Workbook, after: &Workbook, on: SheetId, formula: &Expr) -> String {
        let mut form = formula.clone();
        form.map_refs(&mut |reference| {
            let Some(sheets) = sheets_of(after, on, reference) else {
                return Some(reference.clone());
            };
            let area = area_of(reference);
            let mut each = sheets.iter();
            if *self == WorkbookPart::Whole
                || each.all(|sheet| self.covers(before, after, sheet.id(), area))
            {
                return Some(OPEN);
            }
            let name = |sheet: Option<&Sheet>| sheet.map(|sheet| sheet.name().to_owned());
            let end = |at: CellRef| Addr {
                row: at.row,
                col: at.col,
                row_abs: true,
                col_abs: true,
            };
            Some(Reference {
                sheet: name(sheets.first()),
                last: name(sheets.last().filter(|_| sheets.len() > 1)),
                area: Area::Range(end(area.start), end(area.end)),
            })
        });
        form.to_string()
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
        let filled = match area.len() <= now.cell_count() as u64 {
            true => area.iter().all(open),
            false => now
                .cells()
                .filter(|(at, _)| area.contains(*at))
                .all(|(at, _)| open(at)),
        };
        let mut spilled = [before, after]
            .into_iter()
            .flat_map(|workbook| self.spilled_outside(workbook, on));
        filled
            && spilled.all(|range| match (self, range.shared(area)) {
                (WorkbookPart::Cells(cells), Some(shared)) => cells.contains_range(shared),
                _ => true,
            })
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

    fn untold(&self, before: &Workbook, after: &Workbook) -> Untold {
        let Some(own) = self.sheet() else {
            return Untold::NOTHING;
        };
        let others: HashSet<String> = before
            .sheets()
            .iter()
            .map(Sheet::id)
            .filter(|id| *id != own)
            .map(|id| id.to_string())
            .collect();
        // What cells of the sheet are written with.
        let sheet = after.sheet(own).map(|sheet| address(sheet, ""));
        let filled: HashSet<CellRef> = before
            .sheet(own)
            .into_iter()
            .flat_map(Sheet::cells)
            .filter(|(at, cell)| is_filled(Some(cell)) && !self.contains(own, *at))
            .map(|(at, _)| at)
            .collect();
        let spilled = self.spilled_outside(before, own);
        let is_open = move |at: CellRef| {
            !filled.contains(&at) && !spilled.iter().any(|range| range.contains(at))
        };
        Untold::entries(move |entry| {
            let word = |key: &str| entry.get(key).and_then(serde_json::Value::as_str);
            let own = |cell: &str| {
                let at = cell.strip_prefix(sheet.as_deref()?)?;
                Some(at.parse().is_ok_and(&is_open))
            };
            word("id").is_some_and(|id| others.contains(id))
                || word("cell").is_some_and(|cell| cell.contains('!') && own(cell) != Some(true))
        })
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
        // What a new one gives beside its own cell comes with it.
        for range in after.spills(cells.sheet) {
            if new.contains(&range.start) && range.len() <= 100_000 {
                cells.added.extend(range.iter());
            }
        }
        cells.added.extend(new);
    }
}

impl Cells {
    fn contains(&self, at: CellRef) -> bool {
        self.ranges.iter().any(|range| range.contains(at)) || self.added.contains(&at)
    }

    /// Whether they are all of a range, as far as that is quick to tell.
    fn contains_range(&self, range: CellRange) -> bool {
        let size = |from: u32, to: u32| u64::from(to - from) + 1;
        let cells = size(range.start.row, range.end.row) * size(range.start.col, range.end.col);
        let within = |own: &CellRange| own.contains(range.start) && own.contains(range.end);
        self.ranges.iter().any(within)
            || cells <= 10_000 && range.iter().all(|at| self.contains(at))
    }

    /// Whether the sheet is as it was apart from these cells, the ones that
    /// were empty, and the sizes of the rows and columns these are in.
    /// `spilled` are not empty though they hold nothing: formulas elsewhere
    /// fill them.
    fn rest_kept(&self, was: &Sheet, now: &Sheet, spilled: &[CellRange]) -> bool {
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
                let mut spilled = spilled.iter().filter_map(|range| range.shared(*merge));
                filled.all(|(at, cell)| self.contains(at) || !is_filled(Some(cell)))
                    && spilled.all(|range| self.contains_range(range))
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
            && now.cells().all(|(at, cell)| {
                self.contains(at)
                    || !is_filled(Some(cell))
                    || is_filled(was.cell(at))
                    || !spilled.iter().any(|range| range.contains(at))
            })
            && self.objects_kept(was, now)
    }

    /// Whether the charts, shapes and pictures are as they were. Those that
    /// lie on these cells alone go with them, and are copied with them.
    fn objects_kept(&self, was: &Sheet, now: &Sheet) -> bool {
        let own = |object: &Object| {
            let under = was.cells_under(&object.anchor);
            under.is_some_and(|under| self.contains_range(under))
        };
        let but_place = |object: &Object, of: &Object| Object {
            anchor: of.anchor,
            ..object.clone()
        };
        let there = was
            .objects()
            .into_iter()
            .all(|old| match now.object(old.id) {
                Some(new) => old == new || own(old) && *old == but_place(new, old),
                None => false,
            });
        let mut added = now.objects().into_iter();
        there
            && added.all(|new| {
                let copied = |old: &&Object| own(old) && old.kind == new.kind;
                was.object(new.id).is_some() || was.objects().iter().any(copied)
            })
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

/// What the formulas of a part are like, before an edit.
#[derive(Default)]
struct Known {
    /// As [`WorkbookPart::form`] gives them.
    forms: HashSet<String>,
    /// What those read whose references do not tell, with what they read.
    uses: HashSet<Used>,
    /// Those Kernova cannot read.
    unread: HashSet<String>,
}

/// What a formula reads.
#[derive(Default)]
struct Reads {
    /// The formula and the names in it, each with its references left open.
    form: String,
    areas: Vec<(SheetId, CellRange)>,
    /// Which cells is not to be seen in the formula.
    anywhere: bool,
    /// Nor which others of the sheets it names.
    finds: bool,
    /// It has a function that [fetches](is_fetching) something.
    fetches: bool,
    /// Another file.
    file: bool,
    /// It has a function, or a sheet, Kernova does not know.
    unknown: bool,
}

/// A formula and what the cells it names hold, wherever they are.
#[derive(PartialEq, Eq, Hash)]
struct Used {
    form: String,
    cells: u64,
}

/// Any cell of the part.
const OPEN: Reference = Reference {
    sheet: None,
    last: None,
    area: Area::Cell(Addr {
        row: 0,
        col: 0,
        row_abs: false,
        col_abs: false,
    }),
};

impl Reads {
    fn of(workbook: &Workbook, on: SheetId, formula: &Expr) -> Self {
        let mut reads = Reads::default();
        reads.add(workbook, on, formula, 0);
        reads
    }

    fn add(&mut self, workbook: &Workbook, on: SheetId, formula: &Expr, depth: usize) {
        let mut open = formula.clone();
        open.map_refs(&mut |reference| {
            Some(match sheets_of(workbook, on, reference) {
                Some(_) => OPEN,
                None => reference.clone(),
            })
        });
        self.form.push_str(&open.to_string());
        self.form.push('\n');
        self.finds |= formula.finds_cells();
        formula.visit_refs(&mut |reference| match sheets_of(workbook, on, reference) {
            Some(sheets) => {
                let area = area_of(reference);
                self.areas
                    .extend(sheets.iter().map(|sheet| (sheet.id(), area)));
            }
            None => {
                self.anywhere = true;
                self.unknown = true;
                // Such as [预算.xlsx]Sheet1. No sheet has these in its name.
                let mut names = reference.sheet.iter().chain(&reference.last);
                self.file |= names.any(|name| name.contains(['[', '\\', '/', '|']));
            }
        });
        // A name may be a function that LET, LAMBDA or MAP is given, and what
        // is called may be a name of the workbook.
        let mut names = Vec::new();
        formula.visit_names(&mut |name| names.push((false, name.to_owned())));
        formula.visit_calls(&mut |name| names.push((true, name.to_owned())));
        for (called, name) in names {
            let function = bare(&name);
            self.fetches |= is_fetching(&function);
            self.anywhere |= READING_ANYWHERE.contains(&function.as_str());
            let Some(defined) = workbook.defined_name(&name) else {
                self.unknown |= called && !is_known(&function);
                continue;
            };
            // Names may go in a circle.
            match parse(&defined.refers_to) {
                Ok(formula) if depth < 8 => self.add(workbook, on, &formula, depth + 1),
                _ => {
                    self.form.push_str(&defined.refers_to);
                    self.anywhere = true;
                    self.unknown = true;
                }
            }
        }
    }

    fn used(self, workbook: &Workbook) -> Used {
        let mut cells = DefaultHasher::new();
        for (sheet, area) in &self.areas {
            let Some(sheet) = workbook.sheet(*sheet) else {
                continue;
            };
            let mut add = |cell: &Cell| match cell.computed() {
                Value::Empty => {}
                value => format!("{value:?}").hash(&mut cells),
            };
            match area.len() <= sheet.cell_count() as u64 {
                true => area.iter().filter_map(|at| sheet.cell(at)).for_each(add),
                false => sheet
                    .cells()
                    .filter(|(at, _)| area.contains(*at))
                    .for_each(|(_, cell)| add(cell)),
            }
            u8::MAX.hash(&mut cells);
        }
        Used {
            form: self.form,
            cells: cells.finish(),
        }
    }
}

/// The formulas and names of a workbook that fetch something, with what
/// they send along, and those that read another file.
fn sent(workbook: &Workbook) -> HashSet<Used> {
    let mut sent = HashSet::new();
    let fetching: Vec<&str> = FETCHING.iter().copied().chain(going_out()).collect();
    // Whether it is one.
    let mut add = |on: SheetId, text: &str| {
        let Ok(formula) = parse(text) else {
            let form = text.to_owned();
            return sent.insert(Used { form, cells: 0 });
        };
        let reads = Reads::of(workbook, on, &formula);
        if reads.fetches {
            sent.insert(reads.used(workbook));
            return true;
        }
        if reads.file {
            let form = reads.form;
            sent.insert(Used { form, cells: 0 });
            return true;
        }
        false
    };
    let names: Vec<String> = workbook
        .names()
        .filter(|defined| add(workbook.active(), &defined.refers_to))
        .map(|defined| defined.name.to_uppercase())
        .collect();
    for sheet in workbook.sheets() {
        for (_, cell) in sheet.cells() {
            let Some(text) = cell.formula_text() else {
                continue;
            };
            // Most need not be taken apart to tell.
            let upper = text.to_uppercase();
            if upper.contains(['[', '\\', '|'])
                || upper.contains('\'') && upper.contains('/')
                || fetching.iter().any(|name| upper.contains(name))
                || names.iter().any(|name| upper.contains(name))
            {
                add(sheet.id(), text);
            }
        }
    }
    sent
}

/// A function's name without what files put before it, however often.
fn bare(name: &str) -> String {
    let mut name = name.to_uppercase();
    while let Some(rest) = PREFIXES.iter().find_map(|prefix| name.strip_prefix(prefix)) {
        name = rest.to_owned();
    }
    name
}

/// The sheets a reference is to, one or a run of them, if the workbook has
/// them.
fn sheets_of<'a>(
    workbook: &'a Workbook,
    on: SheetId,
    reference: &Reference,
) -> Option<&'a [Sheet]> {
    let sheets = workbook.sheets();
    let place = |id: SheetId| sheets.iter().position(|sheet| sheet.id() == id);
    let named = |name: &String| place(workbook.sheet_by_name(name)?.id());
    let first = match &reference.sheet {
        None => place(on)?,
        Some(name) => named(name)?,
    };
    let last = match &reference.last {
        None => first,
        Some(name) => named(name)?,
    };
    Some(&sheets[first.min(last)..=first.max(last)])
}

fn area_of(reference: &Reference) -> CellRange {
    let (top, left, bottom, right) = reference.area.bounds();
    CellRange::new(CellRef::new(top, left), CellRef::new(bottom, right))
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
