//! Evaluating formulas.
//!
//! A formula is calculated by [`Calc::eval`], which goes down its
//! [`Node`]s. When it reads a cell whose own formula has yet to be
//! calculated, the read is noted in `missing`, the rest of the calculation
//! comes to nothing, and [`Calc::settle`] calculates what is missing and
//! then the formula again. So no chain of references, however long, uses
//! the stack, and what is read is always final.

use super::again::Again;
use super::ast::{BinaryOp, UnaryOp};
use super::functions::{Args, Call, Func, Indexes, PLACES, pattern_at};
use super::node::{AreaRef, Names, Node, SheetRef, compile};
use super::parse::parse;
use super::totals::Totals;
use super::value::{
    Array, Lambda, MAX_ARRAY, Param, Res, Scope, Stack, Val, compare, number, to_number, to_text,
    zip_arrays,
};
use crate::calc::Calculation;
use crate::calc::fixed::Fixed;
use crate::calc::hash::{QuickMap, QuickSet, key};
use crate::calc::spill::{Spill, Spills};
use crate::format::round15;
use crate::{
    Cell, CellContent, CellError, CellRange, CellRef, CellStyle, DefinedName, Extent, Sheet, Value,
};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// LAMBDAs that call themselves deeper than this are `#NUM!`.
const MAX_CALLS: usize = 1024;
/// As are formulas in formulas deeper than this, however few of them call
/// themselves.
const MAX_DEPTH: usize = 100_000;
/// And one that takes more steps than this, which are some ten seconds'
/// worth: a LAMBDA that calls itself twice would otherwise never end.
const MAX_STEPS: u64 = 100_000_000;
/// A formula that goes through more defined names than this keeps what each
/// came to.
const MANY_NAMES: usize = 10_000;

/// The parsed formula of a cell, if Kernova can evaluate it.
pub(crate) fn evaluable(text: &str) -> Option<super::Expr> {
    parse(text).ok().filter(super::Expr::is_supported)
}

/// What the formulas of a workbook are looked up in.
#[derive(Debug)]
pub(crate) struct Book {
    tables: crate::structured::Index,
    /// The places of the sheets, by name in lower case.
    pub sheets: HashMap<String, usize>,
    /// The workbook's defined names, by the name in upper case; `None` for
    /// one Kernova cannot evaluate.
    pub defined: HashMap<Arc<str>, Option<Arc<Node>>>,
    /// The date and time as a serial number, the same for every formula of
    /// one recalculation.
    pub now: f64,
}

impl Book {
    pub fn new(sheets: &[Sheet], defined: &BTreeMap<String, DefinedName>) -> Book {
        let mut book = Book {
            tables: crate::structured::Index::new(sheets),
            sheets: sheets
                .iter()
                .enumerate()
                .map(|(i, sheet)| (sheet.name().to_lowercase(), i))
                .collect(),
            defined: HashMap::new(),
            now: super::clock::now(),
        };
        book.define(defined);
        book
    }

    /// Takes the names the workbook defines.
    pub fn define(&mut self, defined: &BTreeMap<String, DefinedName>) {
        let names = Names {
            sheets: &self.sheets,
            defined: &|name| defined.contains_key(name),
        };
        self.defined = defined
            .iter()
            .map(|(key, name)| {
                let node = parse(&name.refers_to)
                    .ok()
                    .and_then(|expr| compile(&expr, CellRef::new(0, 0), &names))
                    .map(Arc::new);
                (Arc::from(key.as_str()), node)
            })
            .collect();
    }

    pub fn compile(&self, text: &str, own: CellRef, sheet: usize) -> Option<Node> {
        // Brackets can also declare optional LAMBDA arguments. Let
        // ordinary formulas keep the parser's native scope and spelling.
        let expr = match parse(text) {
            Ok(expr) => expr,
            Err(_) if text.contains('[') => parse(&self.tables.expand(text, sheet, own)?).ok()?,
            Err(_) => return None,
        };
        let names = Names {
            sheets: &self.sheets,
            defined: &|name| self.defined.contains_key(name),
        };
        compile(&expr, own, &names)
    }
}

/// What a formula in a circle starts from: what it gave last, unless that
/// was the error for a circle.
fn last(cached: &Value) -> &Value {
    match cached {
        Value::Error(CellError::Circular) => &Value::Empty,
        value => value,
    }
}

/// How far a formula's calculation has got.
#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Todo,
    /// Being calculated. `index` counts formulas in the order they were
    /// started; `low` is the first of them this one's value goes back to.
    Open {
        index: u32,
    },
    /// Calculated, but from the value of one still open: if the two turn
    /// out to go round in a circle, the value does not stand.
    Held {
        low: u32,
    },
    Done,
}

/// A formula to be calculated, and where it is.
pub(crate) struct Work {
    pub sheet: usize,
    pub at: CellRef,
    pub node: Arc<Node>,
}

/// What came of a recalculation.
pub(crate) struct Outcome {
    /// What the formulas give, each in its own cell.
    pub values: Vec<(usize, CellRef, Value)>,
    /// What they spill over other cells.
    pub spills: Arc<Spills>,
    /// Ranges formulas have spilled over that they had not, or no longer
    /// do, with the formula's cell. What was read there may have been read
    /// too early.
    pub reshaped: Vec<(usize, CellRef, CellRange)>,
    /// Formulas in a circle that have spilled, so that it may go through
    /// what they spill.
    pub circles: Vec<(usize, CellRef)>,
    /// All the formulas in circles.
    pub round: Vec<(usize, CellRef)>,
    /// Formulas that read what only their values tell.
    pub restless: Vec<u64>,
    /// By sheet, the last row and column in use.
    pub used: Vec<Option<(u32, u32)>>,
}

/// A formula being calculated.
struct Job {
    sheet: usize,
    at: CellRef,
    node: Arc<Node>,
    state: State,
    value: Value,
}

/// One recalculation of a workbook.
pub(crate) struct Calc<'a> {
    pub(crate) sheets: &'a [Sheet],
    pub(crate) book: &'a Book,
    /// The workbook's styles, by the ids cells have, for what CELL says of
    /// a cell's look.
    pub(crate) styles: &'a [CellStyle],
    /// The sheet and cell of the formula being calculated.
    pub(crate) sheet: usize,
    pub(crate) own: CellRef,
    /// The names LET and LAMBDA give where the calculation is.
    pub(crate) scope: Scope,
    /// Set by a function that reads cells its arguments do not name.
    pub(crate) reads_elsewhere: bool,
    /// The criteria formulas of database functions being evaluated.
    pub(crate) criteria: Vec<(usize, CellRef)>,
    jobs: Vec<Job>,
    /// The jobs, by cell.
    work: QuickMap<u64, u32>,
    /// By sheet, a range that has all of its jobs.
    touched: Vec<Option<CellRange>>,
    /// Formulas to calculate before the one at hand; the calculation comes
    /// to nothing once there are any.
    missing: Vec<u32>,
    /// The earliest open formula the calculation has read, by its index.
    pub(super) low: u32,
    /// Formulas started and not yet done, in the order they were started.
    open: Vec<u32>,
    started: u32,
    /// What formulas have spilled over other cells.
    spills: Arc<Spills>,
    /// Formulas known to go round in circles.
    circular: Option<&'a QuickSet<u64>>,
    reshaped: Vec<(usize, CellRef, CellRange)>,
    circles: Vec<(usize, CellRef)>,
    round: Vec<(usize, CellRef)>,
    restless: Vec<u64>,
    /// How often formulas in circles are worked out at most, and the change
    /// that is worth going on for; `None` if they are errors.
    iterate: Option<(u32, f64)>,
    fixed: Option<&'a Fixed>,
    /// Per sheet, the last row and column that hold a cell.
    used: Vec<Option<(u32, u32)>>,
    /// Defined names being evaluated, to catch one that refers to itself.
    naming: Vec<Arc<str>>,
    /// The formula being calculated has gone through one that Kernova cannot
    /// read, such as the column of a table.
    unread: bool,
    /// How many names the formula being calculated has gone through, and
    /// what they came to, once they are more than any sensible formula has.
    named: usize,
    named_before: HashMap<Arc<str>, Val>,
    calls: usize,
    /// How many [`eval`](Calc::eval)s are under way, each within the last.
    depth: usize,
    /// How many the formula being calculated has taken.
    steps: u64,
    random: u64,
    /// Big ranges read as arrays, which formulas down a column often share.
    arrays: HashMap<(usize, CellRange), Arc<Array>>,
    arrays_held: usize,
    /// Ranges, by their first cell and last column, down to a row above
    /// which every formula in them is done.
    ready: QuickMap<(u32, CellRef, u32), u32>,
    /// What ranges came to; see [`totals`](super::totals).
    pub(super) totals: Totals,
    /// Where values are in the arrays that are searched over and over.
    pub(crate) indexes: Indexes,
    /// Answers and lists that formulas ask for again and again.
    pub(crate) again: Again,
}

/// Ranges with fewer cells than this are not worth keeping as arrays.
const WORTH_KEEPING: usize = 64;
/// How many values of ranges are kept as arrays at most.
const MAX_KEPT: usize = 4_000_000;

impl<'a> Calc<'a> {
    pub(crate) fn new(sheets: &'a [Sheet], book: &'a Book, styles: &'a [CellStyle]) -> Self {
        Calc {
            sheets,
            book,
            styles,
            sheet: 0,
            own: CellRef::new(0, 0),
            scope: Scope::default(),
            reads_elsewhere: false,
            criteria: Vec::new(),
            jobs: Vec::new(),
            work: QuickMap::default(),
            touched: vec![None; sheets.len()],
            missing: Vec::new(),
            low: u32::MAX,
            open: Vec::new(),
            started: 0,
            spills: Arc::default(),
            circular: None,
            reshaped: Vec::new(),
            circles: Vec::new(),
            round: Vec::new(),
            restless: Vec::new(),
            iterate: None,
            fixed: None,
            used: Vec::new(),
            naming: Vec::new(),
            unread: false,
            named: 0,
            named_before: HashMap::new(),
            calls: 0,
            depth: 0,
            steps: 0,
            random: super::clock::seed(),
            arrays: HashMap::new(),
            arrays_held: 0,
            ready: QuickMap::default(),
            totals: Totals::default(),
            indexes: Indexes::default(),
            again: Again::default(),
        }
    }

    /// With what formulas have spilled before, and those known to go round
    /// in circles because of it.
    pub(crate) fn with_spills(mut self, spills: Arc<Spills>, circular: &'a QuickSet<u64>) -> Self {
        self.spills = spills;
        self.circular = Some(circular).filter(|circular| !circular.is_empty());
        self
    }

    /// With formulas in circles worked out again and again, as 迭代计算 has
    /// it.
    pub(crate) fn iterating(mut self, options: &Calculation) -> Self {
        self.iterate = options
            .iterate
            .then_some((options.iterations, options.least_change));
        self
    }

    /// With the formulas that fill a set number of cells, which they have
    /// to themselves.
    pub(crate) fn filling(mut self, fixed: &'a Fixed) -> Self {
        self.fixed = Some(fixed).filter(|fixed| !fixed.is_empty());
        self
    }

    /// The number of cells a formula is to fill.
    fn fixed(&self, sheet: usize, at: CellRef) -> Option<Extent> {
        self.fixed?.get(&(sheet, at)).copied()
    }

    /// With the last row and column each sheet uses.
    pub(crate) fn within(mut self, used: Vec<Option<(u32, u32)>>) -> Self {
        self.used = used;
        self
    }

    /// Calculates some formulas. The others have the values their cells
    /// hold.
    pub(crate) fn run(mut self, work: Vec<Work>) -> Outcome {
        self.jobs.reserve(work.len());
        self.work.reserve(work.len());
        for Work { sheet, at, node } in work {
            self.work.insert(key(sheet, at), self.jobs.len() as u32);
            let touched = &mut self.touched[sheet];
            *touched = Some(match *touched {
                None => CellRange::cell(at),
                Some(range) => CellRange {
                    start: CellRef::new(range.start.row.min(at.row), range.start.col.min(at.col)),
                    end: CellRef::new(range.end.row.max(at.row), range.end.col.max(at.col)),
                },
            });
            self.jobs.push(Job {
                sheet,
                at,
                node,
                state: State::Todo,
                value: Value::Empty,
            });
        }
        for job in 0..self.jobs.len() as u32 {
            self.settle(job);
        }
        Outcome {
            values: self
                .jobs
                .into_iter()
                .map(|job| (job.sheet, job.at, job.value))
                .collect(),
            spills: self.spills,
            reshaped: self.reshaped,
            circles: self.circles,
            round: self.round,
            restless: self.restless,
            used: self.used,
        }
    }

    /// Calculates a formula, and before it every formula it reads.
    ///
    /// Formulas that go round in a circle are found as Tarjan's algorithm
    /// finds the strongly connected parts of a graph: every one of them is
    /// `#CIRC!`, whichever the calculation starts from.
    fn settle(&mut self, job: u32) {
        let mut todo = vec![job];
        while let Some(&job) = todo.last() {
            let i = job as usize;
            let index = match self.jobs[i].state {
                State::Done | State::Held { .. } => {
                    todo.pop();
                    continue;
                }
                State::Open { index } => index,
                State::Todo => {
                    let index = self.started;
                    self.started += 1;
                    self.jobs[i].state = State::Open { index };
                    self.open.push(job);
                    index
                }
            };
            self.low = u32::MAX;
            let (value, spread) = self.calculate(i);
            if self.stopped() {
                todo.append(&mut self.missing);
                continue;
            }
            todo.pop();
            let read_itself = self.low <= index;
            let low = self.low.min(index);
            self.jobs[i].value = value;
            if low < index {
                self.jobs[i].state = State::Held { low };
                continue;
            }
            // Everything started since goes back to this one and no
            // further: a circle, or this one alone.
            let alone = self.open.last() == Some(&job) && !read_itself;
            if alone {
                self.open.pop();
                self.jobs[i].state = State::Done;
                self.place(i, spread);
                continue;
            }
            let mut members = Vec::new();
            while let Some(member) = self.open.pop() {
                members.push(member);
                if member == job {
                    break;
                }
            }
            for &member in &members {
                let part = &self.jobs[member as usize];
                self.round.push((part.sheet, part.at));
            }
            if let Some((most, least)) = self.iterate {
                self.go_round(members, most, least);
                continue;
            }
            for member in members {
                let part = &mut self.jobs[member as usize];
                part.state = State::Done;
                part.value = Value::Error(CellError::Circular);
                let (sheet, at) = (part.sheet, part.at);
                if self.spills.get(sheet, at).is_some() {
                    self.circles.push((sheet, at));
                }
                self.place(member as usize, None);
            }
        }
    }

    /// Works formulas that go round in a circle out from what they last
    /// gave, sheet by sheet and row by row as Excel does, until they change
    /// no more or have been worked out `most` times.
    fn go_round(&mut self, mut members: Vec<u32>, most: u32, least: f64) {
        for &member in &members {
            self.start_from_last(member);
        }
        members.sort_unstable_by_key(|&job| {
            let job = &self.jobs[job as usize];
            (job.sheet, job.at)
        });
        let mut spreads: QuickMap<u64, Option<Arc<Array>>> = QuickMap::default();
        for _ in 0..most {
            let mut change = 0.0_f64;
            let mut worked_out: QuickSet<u64> = QuickSet::default();
            let mut i = 0;
            while i < members.len() {
                let mut todo = vec![members[i]];
                i += 1;
                while let Some(&job) = todo.last() {
                    if worked_out.contains(&u64::from(job)) {
                        todo.pop();
                        continue;
                    }
                    // What was read before is out of date.
                    self.forget();
                    let (value, spread) = self.calculate(job as usize);
                    if self.stopped() {
                        // It goes another way than before, to formulas that
                        // may be in the circle too.
                        for missing in std::mem::take(&mut self.missing) {
                            self.start_from_last(missing);
                            members.push(missing);
                            todo.push(missing);
                        }
                        continue;
                    }
                    todo.pop();
                    worked_out.insert(u64::from(job));
                    let before = std::mem::replace(&mut self.jobs[job as usize].value, value);
                    change = change.max(match (&before, &self.jobs[job as usize].value) {
                        (Value::Number(a), Value::Number(b)) => (a - b).abs(),
                        (a, b) if a == b => 0.0,
                        _ => f64::INFINITY,
                    });
                    spreads.insert(u64::from(job), spread);
                }
            }
            if change < least || change == 0.0 {
                break;
            }
        }
        for job in members {
            let part = &self.jobs[job as usize];
            self.restless.push(key(part.sheet, part.at));
            let spread = spreads.remove(&u64::from(job)).flatten();
            self.place(job as usize, spread);
        }
        self.forget();
    }

    /// Lets go of what is kept of ranges read before.
    fn forget(&mut self) {
        self.arrays.clear();
        self.arrays_held = 0;
        self.totals.clear();
        self.indexes = Indexes::default();
        self.again.clear();
    }

    /// Lets others read what a formula gave in the last recalculation.
    fn start_from_last(&mut self, job: u32) {
        let part = &mut self.jobs[job as usize];
        part.state = State::Done;
        part.value = self.sheets[part.sheet]
            .cell(part.at)
            .map_or(Value::Empty, |cell| last(cell.computed()).clone());
    }

    /// Everything a formula in a cell gives, from the values the cells
    /// have.
    fn whole(mut self, node: &Node, sheet: usize, own: CellRef) -> Vec<Vec<Value>> {
        self.sheet = sheet;
        self.own = own;
        let result = self.eval(node);
        match self.settled(result) {
            Val::Array(array) => (0..array.rows())
                .map(|r| {
                    (0..array.cols())
                        .map(|c| finish(array.get(r, c).clone()))
                        .collect()
                })
                .collect(),
            other => vec![vec![finish(self.single(other))]],
        }
    }

    /// What a formula gives: the value of its own cell, and all of them if
    /// there are more.
    fn calculate(&mut self, job: usize) -> (Value, Option<Arc<Array>>) {
        let node = self.jobs[job].node.clone();
        self.sheet = self.jobs[job].sheet;
        self.own = self.jobs[job].at;
        let own = key(self.sheet, self.own);
        self.scope = Scope::default();
        self.calls = 0;
        self.steps = 0;
        self.naming.clear();
        self.unread = false;
        self.named = 0;
        self.named_before.clear();
        self.reads_elsewhere = false;
        let result = self.eval(&node);
        let result = self.settled(result);
        if self.reads_elsewhere {
            self.restless.push(own);
        }
        // It keeps what the file says, as one does that Kernova cannot read
        // itself.
        if self.unread {
            let cell = self.sheets[self.sheet].cell(self.own);
            let before = cell.map_or(Value::Empty, |cell| cell.computed().clone());
            return (before, None);
        }
        // Even then it has been calculated, for others go round in a circle
        // through it.
        if self
            .circular
            .is_some_and(|circular| circular.contains(&own))
        {
            return (Value::Error(CellError::Circular), None);
        }
        let Some(extent) = self.fixed(self.sheet, self.own) else {
            return match result {
                Val::Array(array) => (finish(array.get(0, 0).clone()), Some(array)),
                other => (finish(self.single(other)), None),
            };
        };
        let array = match result {
            Val::Array(array) => array,
            other => Arc::new(Array::single(self.single(other))),
        };
        let filled = Array::build(extent.rows() as usize, extent.cols() as usize, |r, c| {
            let r = if array.rows() == 1 { 0 } else { r };
            let c = if array.cols() == 1 { 0 } else { c };
            if r < array.rows() && c < array.cols() {
                array.get(r, c).clone()
            } else {
                Value::Error(CellError::Na)
            }
        });
        let filled = match filled {
            Ok(filled) => filled,
            Err(error) => return (Value::Error(error), None),
        };
        let own = finish(filled.get(0, 0).clone());
        let many = extent.rows() > 1 || extent.cols() > 1;
        (own, many.then(|| Arc::new(filled)))
    }

    /// Puts the values of a formula that gives more than one in the cells
    /// around it, if they are free, and takes away those it put there
    /// before.
    fn place(&mut self, job: usize, spread: Option<Arc<Array>>) {
        let (sheet, at) = (self.jobs[job].sheet, self.jobs[job].at);
        let before = self.spills.get(sheet, at).map(|spill| spill.range);
        let Some(values) = spread else {
            if before.is_some() || self.spills.is_blocked(sheet, at) {
                Arc::make_mut(&mut self.spills).take(sheet, at);
            }
            self.reshaped.extend(before.map(|range| (sheet, at, range)));
            return;
        };
        let wanted = at
            .offset(values.rows() as i64 - 1, values.cols() as i64 - 1)
            .map(|end| CellRange { start: at, end });
        let free = wanted.filter(|range| self.is_free(sheet, *range));
        let spills = Arc::make_mut(&mut self.spills);
        if let Some(range) = free {
            for from in spills.meeting(sheet, range) {
                if from != at
                    && let Some(gone) = spills.take(sheet, from)
                {
                    spills.block(sheet, gone);
                    self.reshaped.push((sheet, from, gone));
                }
            }
            spills.put(sheet, Spill { range, values });
            if before == Some(range) {
                return;
            }
            self.reshaped.extend(before.map(|range| (sheet, at, range)));
            self.reshaped.push((sheet, at, range));
            if let Some(used) = self.used.get_mut(sheet) {
                let (row, col) = used.unwrap_or_default();
                *used = Some((row.max(range.end.row), col.max(range.end.col)));
            }
            return;
        }
        self.jobs[job].value = Value::Error(CellError::Spill);
        spills.take(sheet, at);
        if let Some(wanted) = wanted {
            spills.block(sheet, wanted);
        }
        self.reshaped.extend(before.map(|range| (sheet, at, range)));
    }

    /// Whether a formula in the first cell of a range may spill over the
    /// rest of it: nothing is there but what formulas further down or to
    /// the right have spilled, which gives way. So which of two arrays has
    /// the cells both want does not depend on which was there before.
    fn is_free(&self, sheet: usize, range: CellRange) -> bool {
        if self.fixed(sheet, range.start).is_some() {
            return true;
        }
        let data = &self.sheets[sheet];
        if data
            .props
            .merges
            .iter()
            .any(|merge| merge.intersects(&range))
        {
            return false;
        }
        if let Some(all) = self.fixed {
            let there = all.range((sheet, CellRef::new(0, 0))..(sheet + 1, CellRef::new(0, 0)));
            let mut filled = there.filter_map(|((_, at), extent)| extent.from(*at));
            if filled.any(|filled| filled.intersects(&range)) {
                return false;
            }
        }
        let meeting = self.spills.meeting(sheet, range);
        if meeting.iter().any(|from| *from < range.start) {
            return false;
        }
        data.cells.range(range).all(|(at, cell)| {
            at == range.start || matches!(&cell.content, CellContent::Value(Value::Empty))
        })
    }

    /// Whether the calculation has come to nothing, because a formula it
    /// reads must be calculated first. Whatever it gives is not used.
    pub(crate) fn stopped(&self) -> bool {
        !self.missing.is_empty()
    }

    /// The value of a cell.
    pub(crate) fn cell(&mut self, sheet: usize, at: CellRef) -> Value {
        let mut value = Value::Empty;
        self.read(sheet, CellRange::cell(at), &mut |_, v| value = v.clone());
        value
    }

    /// Calls `f` on the cells of a range that hold something, row by row.
    pub(crate) fn read(
        &mut self,
        sheet: usize,
        range: CellRange,
        f: &mut dyn FnMut(CellRef, &Value),
    ) {
        let spilled = if self.spills.is_empty(sheet) {
            Vec::new()
        } else {
            self.spills.meeting(sheet, range)
        };
        if spilled.is_empty() {
            self.read_cells(sheet, range, f);
            return;
        }
        let mut found: Vec<(CellRef, Value)> = Vec::new();
        self.read_cells(sheet, range, &mut |at, value| {
            found.push((at, value.clone()))
        });
        for from in spilled {
            let stands = match self.work.get(&key(sheet, from)) {
                None => true,
                Some(&job) => match self.jobs[job as usize].state {
                    State::Done => true,
                    State::Todo => {
                        self.missing.push(job);
                        continue;
                    }
                    State::Open { index: low } | State::Held { low } => {
                        self.low = self.low.min(low);
                        false
                    }
                },
            };
            let Some(spill) = self.spills.get(sheet, from) else {
                continue;
            };
            let Some(part) = spill.range.shared(range) else {
                continue;
            };
            found.extend(part.iter().filter(|at| *at != from).map(|at| {
                let value = if stands {
                    spill.value(at)
                } else {
                    Value::Error(CellError::Circular)
                };
                (at, value)
            }));
        }
        if self.missing.is_empty() {
            found.sort_unstable_by_key(|(at, _)| *at);
            for (at, value) in &found {
                f(*at, value);
            }
        }
    }

    /// The same, but for what formulas have spilled there.
    fn read_cells(&mut self, sheet: usize, range: CellRange, f: &mut dyn FnMut(CellRef, &Value)) {
        let Some(data) = self.sheets.get(sheet) else {
            return;
        };
        let circular = Value::Error(CellError::Circular);
        // Whether any formula of the range is being calculated.
        let touched = self.touched[sheet].is_some_and(|touched| touched.intersects(&range));
        let mut visit = |at: CellRef, cell: &Cell| {
            let value = match &cell.content {
                CellContent::Value(Value::Empty) => return,
                CellContent::Value(value) => value,
                CellContent::Formula { cached, .. } if !touched => cached,
                CellContent::Formula { cached, .. } => match self.work.get(&key(sheet, at)) {
                    None => cached,
                    Some(&job) => {
                        let done = &self.jobs[job as usize];
                        match done.state {
                            State::Done => &done.value,
                            State::Todo => {
                                self.missing.push(job);
                                return;
                            }
                            State::Open { index: low } | State::Held { low } => {
                                self.low = self.low.min(low);
                                if self.iterate.is_some() {
                                    last(cached)
                                } else {
                                    &circular
                                }
                            }
                        }
                    }
                },
            };
            if self.missing.is_empty() {
                f(at, value);
            }
        };
        if range.start == range.end {
            if let Some(cell) = data.cells.get(&range.start) {
                visit(range.start, cell);
            }
            return;
        }
        let Some((last_row, last_col)) = self.used[sheet] else {
            return;
        };
        if range.start.row > last_row || range.start.col > last_col {
            return;
        }
        let end = CellRef::new(range.end.row.min(last_row), range.end.col.min(last_col));
        let range = CellRange {
            start: range.start,
            end,
        };
        for (at, cell) in data.cells.range(range) {
            visit(at, cell);
        }
    }

    /// Waits for every formula a reference has, whether or not a function
    /// comes to read them all: one that meets an error first may not, and
    /// what goes round in a circle must not depend on that.
    fn attend(&mut self, val: &Val) {
        let one;
        let areas: &[(usize, CellRange)] = match val {
            Val::Area(sheet, range) => {
                one = [(*sheet, *range)];
                &one
            }
            Val::Areas(areas) => areas,
            _ => return,
        };
        for (sheet, range) in areas {
            let touched = self.touched.get(*sheet).copied().flatten();
            if touched.is_some_and(|touched| touched.intersects(range))
                || !self.spills.is_empty(*sheet)
            {
                self.settle_range(*sheet, *range);
            }
        }
    }

    /// Waits for every formula in a range, but not again for those of one
    /// that many formulas read.
    fn settle_range(&mut self, sheet: usize, range: CellRange) {
        let key = (sheet as u32, range.start, range.end.col);
        let mut rest = range;
        if let Some(&row) = self.ready.get(&key) {
            if row >= range.end.row {
                return;
            }
            rest.start.row = row + 1;
        }
        let low = std::mem::replace(&mut self.low, u32::MAX);
        self.read(sheet, rest, &mut |_, _| {});
        if self.low == u32::MAX && !self.stopped() {
            self.ready.insert(key, range.end.row);
        }
        self.low = self.low.min(low);
    }

    /// The last row and column a sheet uses, if it uses any.
    pub(crate) fn used(&self, sheet: usize) -> Option<(u32, u32)> {
        self.used.get(sheet).copied().flatten()
    }

    /// The range clipped to the cells its sheet uses, or `None` if none of
    /// them is in it.
    pub(crate) fn clip(&self, sheet: usize, range: CellRange) -> Option<CellRange> {
        let (rows, cols) = self.used(sheet)?;
        if range.start.row > rows || range.start.col > cols {
            return None;
        }
        Some(CellRange {
            start: range.start,
            end: CellRef::new(range.end.row.min(rows), range.end.col.min(cols)),
        })
    }

    /// The values of a range as an array: the cells in use held one by
    /// one, the rest empty.
    pub(crate) fn load(&mut self, sheet: usize, range: CellRange) -> Res<Arc<Array>> {
        let size = (range.rows() as usize, range.cols() as usize);
        let Some(clipped) = self.clip(sheet, range) else {
            return Ok(Arc::new(Array::with_rest(
                size,
                (0, 0),
                Vec::new(),
                Value::Empty,
            )));
        };
        let held = (clipped.rows() as usize, clipped.cols() as usize);
        let count = held.0 as u64 * held.1 as u64;
        if count > MAX_ARRAY {
            return Err(CellError::Num);
        }
        let keep = count as usize >= WORTH_KEEPING;
        if keep && let Some(array) = self.arrays.get(&(sheet, range)) {
            return Ok(array.clone());
        }
        let low = std::mem::replace(&mut self.low, u32::MAX);
        let mut data = vec![Value::Empty; count as usize];
        let start = range.start;
        self.read(sheet, clipped, &mut |at, value| {
            let r = (at.row - start.row) as usize;
            let c = (at.col - start.col) as usize;
            data[r * held.1 + c] = value.clone();
        });
        let array = Arc::new(Array::with_rest(size, held, data, Value::Empty));
        // Only what is final is kept.
        if keep
            && self.missing.is_empty()
            && self.low == u32::MAX
            && self.arrays_held + count as usize <= MAX_KEPT
        {
            self.arrays_held += count as usize;
            self.arrays.insert((sheet, range), array.clone());
        }
        self.low = self.low.min(low);
        Ok(array)
    }

    /// A value as an array. An error is that error, and a missing argument
    /// one empty value.
    pub(crate) fn array(&mut self, val: &Val) -> Res<Arc<Array>> {
        match val {
            Val::V(Value::Error(error)) => Err(*error),
            Val::V(value) => Ok(Arc::new(Array::single(value.clone()))),
            Val::Missing => Ok(Arc::new(Array::single(Value::Empty))),
            Val::Area(sheet, range) => self.load(*sheet, *range),
            Val::Array(array) => Ok(array.clone()),
            Val::Areas(_) => Err(CellError::Value),
            Val::Stack(stack) => self.looked_up(stack).map(Arc::new),
            Val::Lambda(_) => Err(CellError::Calc),
        }
    }

    /// The top left value of each reference in a grid of them.
    fn looked_up(&mut self, stack: &Stack) -> Res<Array> {
        if !stack.has_references() {
            return Err(CellError::Calc);
        }
        let values = stack.vals.iter().map(|val| self.single(val.clone()));
        Array::new(stack.rows, stack.cols, values.collect())
    }

    /// A single value where one is meant: of an array or a range, the top
    /// left one.
    pub(crate) fn single(&mut self, val: Val) -> Value {
        match val {
            Val::V(value) => value,
            Val::Missing => Value::Empty,
            Val::Area(sheet, range) => self.cell(sheet, range.start),
            Val::Array(array) => match Arc::try_unwrap(array) {
                Ok(array) => array.into_first(),
                Err(array) => array.get(0, 0).clone(),
            },
            Val::Areas(_) => Value::Error(CellError::Value),
            Val::Stack(stack) => match stack.vals.first() {
                Some(first) => self.single(first.clone()),
                None => Value::Error(CellError::Calc),
            },
            Val::Lambda(_) => Value::Error(CellError::Calc),
        }
    }

    /// A reference to one cell as its value, one to more as an array, and
    /// anything else as it is.
    pub(crate) fn settled(&mut self, val: Val) -> Val {
        match val {
            Val::Area(sheet, range) if range.start == range.end => {
                Val::V(self.cell(sheet, range.start))
            }
            Val::Area(sheet, range) => self.load(sheet, range).map_or_else(Val::err, Val::Array),
            Val::Areas(_) => Val::err(CellError::Value),
            Val::Stack(stack) => self.looked_up(&stack).into(),
            Val::Lambda(_) => Val::err(CellError::Calc),
            Val::Array(array) if array.len() == 1 => Val::V(array.get(0, 0).clone()),
            other => other,
        }
    }

    pub(crate) fn eval(&mut self, node: &Node) -> Val {
        if self.stopped() {
            return Val::V(Value::Empty);
        }
        // What takes no more of the stack.
        match node {
            Node::Value(value) => return Val::V(value.clone()),
            Node::Ref(area) => return self.area(area),
            _ => {}
        }
        self.steps += 1;
        if self.depth >= MAX_DEPTH || self.steps > MAX_STEPS {
            return Val::err(CellError::Num);
        }
        self.depth += 1;
        let val = super::with_stack(|| self.worked_out(node));
        self.depth -= 1;
        val
    }

    fn area(&self, area: &AreaRef) -> Val {
        match area.sheet {
            SheetRef::Own => Val::Area(self.sheet, area.range(self.own)),
            SheetRef::One(sheet) => Val::Area(sheet, area.range(self.own)),
            SheetRef::Span(..) => Val::Areas(area.areas(self.sheet, self.own).collect()),
            SheetRef::None => Val::err(CellError::Ref),
        }
    }

    fn worked_out(&mut self, node: &Node) -> Val {
        match node {
            Node::Value(value) => Val::V(value.clone()),
            Node::Array(array) => Val::Array(array.clone()),
            Node::Missing => Val::Missing,
            Node::Ref(area) => self.area(area),
            Node::Local(name) => match self.scope.get(name) {
                Some(val) => val.clone(),
                None => Val::err(CellError::Name),
            },
            Node::Defined(name) => self.defined(name),
            Node::Function(func) => Val::Lambda(Arc::new(Lambda::Built(func))),
            Node::Unary(op, e) => {
                let val = self.eval(e);
                match op {
                    // Changes no value, but makes values of a reference, which is
                    // how arrays are given to functions that refuse ranges.
                    UnaryOp::Plus => self.settled(val),
                    UnaryOp::At => self.lined_up(val),
                    UnaryOp::Neg => self.each(val, |value| match to_number(value) {
                        Ok(n) => number(-n),
                        Err(error) => Value::Error(error),
                    }),
                }
            }
            Node::Percent(e) => {
                let val = self.eval(e);
                self.each(val, |value| match to_number(value) {
                    Ok(n) => number(n / 100.0),
                    Err(error) => Value::Error(error),
                })
            }
            Node::Spilled(e) => {
                let val = self.eval(e);
                self.all_of(&val)
            }
            Node::Chain(first, rest) => self.chain(first, rest),
            Node::Last(first, rest) => {
                let Some(((op, last), rest)) = rest.split_last() else {
                    return self.eval(first);
                };
                let left = self.chain(first, rest);
                let left = self.settled(left);
                let right = self.eval(last);
                let right = self.settled(right);
                // What is left of two numbers alike in their first 15
                // digits is only the error of binary fractions.
                if let (Val::V(Value::Number(x)), Val::V(Value::Number(y))) = (&left, &right) {
                    let y = if *op == BinaryOp::Add { -*y } else { *y };
                    if x.signum() == y.signum() && *x != y && round15(*x) == round15(y) {
                        return Val::V(Value::Number(0.0));
                    }
                }
                self.binary(*op, left, right)
            }
            Node::Call(func, args) => self.call(func, args),
            Node::Apply(function, args) => {
                let function = self.eval(function);
                let args = args.iter().map(|arg| self.eval(arg)).collect();
                self.apply(&function, args)
            }
            Node::Let(given, body) => {
                let before = self.scope.clone();
                for (name, value) in given {
                    let value = self.eval(value);
                    self.scope = self.scope.with(name.clone(), value);
                }
                let result = self.eval(body);
                self.scope = before;
                result
            }
            Node::Lambda(params, body) => Val::Lambda(Arc::new(Lambda::Made {
                params: params.clone(),
                body: body.clone(),
                scope: self.scope.clone(),
            })),
        }
    }

    fn chain(&mut self, first: &Node, rest: &[(BinaryOp, Node)]) -> Val {
        let mut left = self.eval(first);
        for (op, next) in rest {
            let right = self.eval(next);
            left = self.binary(*op, left, right);
        }
        left
    }

    /// `A1#`: everything the formula in a cell gives.
    fn all_of(&mut self, val: &Val) -> Val {
        let Val::Area(sheet, range) = *val else {
            return Val::err(CellError::Ref);
        };
        let at = range.start;
        let formula = self
            .sheets
            .get(sheet)
            .and_then(|sheet| sheet.cell(at))
            .is_some_and(|cell| cell.formula_text().is_some());
        if range.end != at || !formula {
            return Val::err(CellError::Ref);
        }
        // Its size is known once it is calculated.
        let _ = self.cell(sheet, at);
        let whole = self
            .spills
            .get(sheet, at)
            .map_or(range, |spill| spill.range);
        Val::Area(sheet, whole)
    }

    fn defined(&mut self, name: &Arc<str>) -> Val {
        let node = match self.book.defined.get(name) {
            Some(Some(node)) if !self.naming.contains(name) => node.clone(),
            Some(None) => {
                self.unread = true;
                return Val::err(CellError::Name);
            }
            _ => return Val::err(CellError::Name),
        };
        // Names that each use two others would take twice as long with every
        // one more.
        self.named += 1;
        let many = self.named > MANY_NAMES;
        if many && let Some(before) = self.named_before.get(name) {
            return before.clone();
        }
        self.naming.push(name.clone());
        let before = std::mem::take(&mut self.scope);
        let result = self.eval(&node);
        self.scope = before;
        self.naming.pop();
        if many {
            self.named_before.insert(name.clone(), result.clone());
        }
        result
    }

    /// Each value put through `f`.
    pub(crate) fn each(&mut self, val: Val, f: impl Fn(&Value) -> Value) -> Val {
        match self.settled(val) {
            Val::V(value) => Val::V(f(&value)),
            Val::Missing => Val::V(f(&Value::Empty)),
            Val::Array(array) => Val::from(array.map(f)),
            other => other,
        }
    }

    /// `@`: the one cell of a range in the formula's own row or column, or
    /// an array's top left value.
    fn lined_up(&mut self, val: Val) -> Val {
        match val {
            Val::Area(sheet, range) if range.start != range.end => {
                let (row, col) = (self.own.row, self.own.col);
                let in_rows = (range.start.row..=range.end.row).contains(&row);
                let in_cols = (range.start.col..=range.end.col).contains(&col);
                let at = if range.cols() == 1 && in_rows {
                    CellRef::new(row, range.start.col)
                } else if range.rows() == 1 && in_cols {
                    CellRef::new(range.start.row, col)
                } else {
                    return Val::err(CellError::Value);
                };
                Val::Area(sheet, CellRange::cell(at))
            }
            Val::Array(array) => Val::V(array.get(0, 0).clone()),
            other => other,
        }
    }

    fn binary(&mut self, op: BinaryOp, left: Val, right: Val) -> Val {
        if op.joins_references() {
            return join_references(op, left, right);
        }
        let left = self.settled(left);
        let right = self.settled(right);
        match (&left, &right) {
            (Val::V(a), Val::V(b)) => Val::V(binary(op, a, b)),
            (Val::Array(_), _) | (_, Val::Array(_)) => {
                let (a, b) = match (self.array(&whole(left)), self.array(&whole(right))) {
                    (Ok(a), Ok(b)) => (a, b),
                    // An error on one side is the error of every place.
                    (Ok(a), Err(error)) | (Err(error), Ok(a)) => {
                        return Val::from(a.map(|value| match value {
                            Value::Error(own) => Value::Error(*own),
                            _ => Value::Error(error),
                        }));
                    }
                    (Err(error), Err(_)) => return Val::err(error),
                };
                Val::from(zip_arrays(&[&a, &b], |v| binary(op, v[0], v[1])))
            }
            _ => {
                let value = |val| match val {
                    Val::V(value) => value,
                    _ => Value::Empty,
                };
                Val::V(binary(op, &value(left), &value(right)))
            }
        }
    }

    pub(crate) fn call(&mut self, func: &'static Func, args: &[Node]) -> Val {
        if !func.takes(args.len()) {
            // Excel refuses such a formula; Kernova shows #VALUE!.
            return Val::err(CellError::Value);
        }
        if let Call::Lazy(f) = func.call {
            return f(self, args);
        }
        let vals: Vec<Val> = args.iter().map(|arg| self.eval(arg)).collect();
        if self.stopped() {
            return Val::V(Value::Empty);
        }
        self.call_with(func, vals)
    }

    /// Calls a function with arguments already worked out.
    pub(crate) fn call_with(&mut self, func: &'static Func, mut vals: Vec<Val>) -> Val {
        match func.call {
            Call::Lazy(f) => {
                // The arguments go in as names, for the function to look
                // at when it wants to.
                let before = self.scope.clone();
                let nodes: Vec<Node> = vals
                    .into_iter()
                    .enumerate()
                    .map(|(i, val)| {
                        let name: Arc<str> = format!(" {i}").into();
                        self.scope = self.scope.with(name.clone(), val);
                        Node::Local(name)
                    })
                    .collect();
                let result = f(self, &nodes);
                self.scope = before;
                result
            }
            Call::Each(_) | Call::EachIn(_) => {
                for val in &mut vals {
                    if func.no_ranges() && val.is_reference() && val.is_many() {
                        return Val::err(CellError::Value);
                    }
                    let given = std::mem::replace(val, Val::Missing);
                    *val = self.settled(given);
                }
                if self.stopped() {
                    return Val::V(Value::Empty);
                }
                self.lift(&vals, &|_| true, &mut |calc, vals| {
                    let mut missing = 0u64;
                    let values: Vec<Value> = vals
                        .iter()
                        .enumerate()
                        .map(|(i, val)| match val {
                            Val::V(value) => value.clone(),
                            _ => {
                                missing |= 1 << i.min(63);
                                Value::Empty
                            }
                        })
                        .collect();
                    let args = Args::new(&values, missing);
                    let result = match func.call {
                        Call::Each(f) => f(&args),
                        Call::EachIn(f) => f(calc, &args),
                        _ => Err(CellError::Value),
                    };
                    Val::V(result.map_or_else(Value::Error, finite))
                })
            }
            Call::Mixed(pattern, f) => {
                let single = |i: usize| pattern_at(pattern, i) == b'v';
                for (i, val) in vals.iter_mut().enumerate() {
                    if single(i) {
                        if func.no_ranges() && val.is_reference() && val.is_many() {
                            return Val::err(CellError::Value);
                        }
                        let given = std::mem::replace(val, Val::Missing);
                        *val = self.settled(given);
                    } else if func.traits & PLACES == 0 {
                        self.attend(val);
                    }
                }
                if self.stopped() {
                    return Val::V(Value::Empty);
                }
                let each = func.takes_each_reference();
                if each || func.gives_references() {
                    return self.lift_references(&vals, &single, each, &mut |calc, vals| {
                        calc.once(func, vals, f)
                    });
                }
                self.lift(&vals, &single, &mut |calc, vals| calc.once(func, vals, f))
            }
        }
    }

    /// Calls a function, unless it was asked the same before.
    fn once(&mut self, func: &'static Func, vals: &[Val], f: fn(&mut Self, &[Val]) -> Val) -> Val {
        match self.question(func, vals) {
            Some(question) => self.answer(question, |calc| f(calc, vals)),
            None => f(self, vals),
        }
    }

    /// Calls `f` once, or where an argument that should be one value
    /// (`single`) is an array, once for each of its places.
    fn lift(
        &mut self,
        vals: &[Val],
        single: &dyn Fn(usize) -> bool,
        f: &mut dyn FnMut(&mut Self, &[Val]) -> Val,
    ) -> Val {
        let arrays: Vec<(usize, Arc<Array>)> = vals
            .iter()
            .enumerate()
            .filter_map(|(i, val)| match val {
                Val::Array(array) if single(i) => Some((i, array.clone())),
                _ => None,
            })
            .collect();
        if arrays.is_empty() {
            return f(self, vals);
        }
        let mut now = vals.to_vec();
        let borrowed: Vec<&Array> = arrays.iter().map(|(_, array)| &**array).collect();
        Val::from(zip_arrays(&borrowed, |values| {
            for ((i, _), value) in arrays.iter().zip(values) {
                now[*i] = Val::V((*value).clone());
            }
            let result = f(self, &now);
            self.single(result)
        }))
    }

    /// The same for the functions that give or take references: where `f`
    /// gives them, such as OFFSET for an array of rows, they are kept as a
    /// grid, and with `each_reference` such a grid is gone through as an
    /// array of single values is.
    fn lift_references(
        &mut self,
        vals: &[Val],
        single: &dyn Fn(usize) -> bool,
        each_reference: bool,
        f: &mut dyn FnMut(&mut Self, &[Val]) -> Val,
    ) -> Val {
        // A grid goes through the zip as the numbers of its places.
        let mut arrays: Vec<(usize, Arc<Array>)> = Vec::new();
        for (i, val) in vals.iter().enumerate() {
            match val {
                Val::Array(array) if single(i) => arrays.push((i, array.clone())),
                Val::Stack(stack) if each_reference && stack.has_references() => {
                    let place = |r, c| Value::Number((r * stack.cols + c) as f64);
                    match Array::build(stack.rows, stack.cols, place) {
                        Ok(places) => arrays.push((i, Arc::new(places))),
                        Err(error) => return Val::err(error),
                    }
                }
                _ => {}
            }
        }
        if arrays.is_empty() {
            return f(self, vals);
        }
        let mut now = vals.to_vec();
        let borrowed: Vec<&Array> = arrays.iter().map(|(_, array)| &**array).collect();
        let mut results: Vec<Val> = Vec::new();
        let places = zip_arrays(&borrowed, |values| {
            for ((i, _), value) in arrays.iter().zip(values) {
                now[*i] = match (&vals[*i], value) {
                    (Val::Stack(stack), Value::Number(place)) => {
                        stack.vals.get(*place as usize).cloned()
                    }
                    _ => None,
                }
                .unwrap_or_else(|| Val::V((*value).clone()));
            }
            results.push(f(self, &now));
            Value::Number((results.len() - 1) as f64)
        });
        let places = match places {
            Ok(places) => places,
            Err(error) => return Val::err(error),
        };
        let result = |place: &Value| match place {
            Value::Number(place) => results
                .get(*place as usize)
                .cloned()
                .unwrap_or(Val::Missing),
            other => Val::V(other.clone()),
        };
        if places.rest_count() == 0 && results.iter().any(Val::is_reference) {
            return Val::Stack(Arc::new(Stack {
                rows: places.rows(),
                cols: places.cols(),
                vals: places.held_values().iter().map(result).collect(),
            }));
        }
        places.map(|place| self.single(result(place))).into()
    }

    /// Calls what should be a function with arguments.
    pub(crate) fn apply(&mut self, function: &Val, args: Vec<Val>) -> Val {
        if self.stopped() {
            return Val::V(Value::Empty);
        }
        let lambda = match function {
            Val::Lambda(lambda) => lambda.clone(),
            Val::V(Value::Error(error)) => return Val::err(*error),
            _ => return Val::err(CellError::Value),
        };
        self.apply_lambda(&lambda, args)
    }

    pub(crate) fn apply_lambda(&mut self, lambda: &Lambda, args: Vec<Val>) -> Val {
        match lambda {
            Lambda::Built(func) => {
                if !func.takes(args.len()) {
                    return Val::err(CellError::Value);
                }
                self.call_with(func, args)
            }
            Lambda::Made {
                params,
                body,
                scope,
            } => {
                let needed = params.iter().filter(|param| !param.optional).count();
                if args.len() > params.len() || args.len() < needed {
                    return Val::err(CellError::Value);
                }
                if self.calls >= MAX_CALLS {
                    return Val::err(CellError::Num);
                }
                let mut args = args.into_iter();
                let mut inner = scope.clone();
                for Param { name, .. } in params.iter() {
                    inner = inner.with(name.clone(), args.next().unwrap_or(Val::Missing));
                }
                // A LAMBDA with a name may call itself by it.
                let naming = std::mem::take(&mut self.naming);
                let before = std::mem::replace(&mut self.scope, inner);
                self.calls += 1;
                let result = self.eval(body);
                self.calls -= 1;
                self.scope = before;
                self.naming = naming;
                result
            }
        }
    }

    /// A number from 0 up to but not 1, by the splitmix64 generator.
    pub(crate) fn random(&mut self) -> f64 {
        self.random = self.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.random;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Goes through every value of the arguments: what cells and arrays
    /// hold, passing over empty cells, and what is given directly.
    pub(crate) fn go_through(
        &mut self,
        vals: &[Val],
        f: &mut dyn FnMut(Item) -> Res<()>,
    ) -> Res<()> {
        let mut result = Ok(());
        for val in vals {
            match val {
                Val::V(value) => f(Item::Given(value))?,
                Val::Missing => f(Item::Given(&Value::Empty))?,
                Val::Lambda(_) => return Err(CellError::Calc),
                Val::Stack(stack) => {
                    for value in self.looked_up(stack)?.held_values() {
                        f(Item::Held(value))?;
                    }
                }
                Val::Array(array) => {
                    for value in array.held_values() {
                        f(Item::Held(value))?;
                    }
                    if !array.rest().is_empty() {
                        for _ in 0..array.rest_count() {
                            f(Item::Held(array.rest()))?;
                        }
                    }
                }
                Val::Area(..) | Val::Areas(_) => {
                    let one;
                    let areas: &[(usize, CellRange)] = match val {
                        Val::Area(sheet, range) => {
                            one = [(*sheet, *range)];
                            &one
                        }
                        Val::Areas(areas) => areas,
                        _ => &[],
                    };
                    for (sheet, range) in areas {
                        self.read(*sheet, *range, &mut |_, value| {
                            if result.is_ok() {
                                result = f(Item::Held(value));
                            }
                        });
                        result?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The numbers of the arguments, as SUM takes them: only numbers among
    /// cells and arrays, and what is given directly taken as a number.
    pub(crate) fn numbers(&mut self, vals: &[Val]) -> Res<Vec<f64>> {
        let mut numbers = Vec::new();
        self.go_through(vals, &mut |item| {
            match item {
                Item::Held(Value::Number(n)) => numbers.push(*n),
                Item::Held(Value::Error(error)) => return Err(*error),
                Item::Held(_) => {}
                Item::Given(value) => numbers.push(to_number(value)?),
            }
            Ok(())
        })?;
        Ok(numbers)
    }

    /// The numbers of the arguments as AVERAGEA and the like take them:
    /// text among cells counts as 0, and TRUE as 1.
    pub(crate) fn numbers_a(&mut self, vals: &[Val]) -> Res<Vec<f64>> {
        let mut numbers = Vec::new();
        self.go_through(vals, &mut |item| {
            match item {
                Item::Held(Value::Text(_)) => numbers.push(0.0),
                Item::Held(value) if value.is_empty() => {}
                Item::Held(value) | Item::Given(value) => numbers.push(to_number(value)?),
            }
            Ok(())
        })?;
        Ok(numbers)
    }

    /// The pairs of numbers two arrays hold at the same places, leaving out
    /// places where either is not a number; `#N/A` if they are not of one
    /// size.
    pub(crate) fn pairs(&mut self, a: &Val, b: &Val) -> Res<(Vec<f64>, Vec<f64>)> {
        let a = self.array(a)?;
        let b = self.array(b)?;
        if a.len() != b.len() {
            return Err(CellError::Na);
        }
        let mut pairs = (Vec::new(), Vec::new());
        let count = a.held_values().len().max(b.held_values().len());
        let all = a.held().1 == a.cols() && b.held().1 == b.cols() && a.cols() == b.cols();
        for i in 0..if all { count } else { a.len() } {
            match (a.nth(i), b.nth(i)) {
                (Value::Error(error), _) | (_, Value::Error(error)) => return Err(*error),
                (Value::Number(x), Value::Number(y)) => {
                    pairs.0.push(*x);
                    pairs.1.push(*y);
                }
                _ => {}
            }
        }
        Ok(pairs)
    }
}

/// A value found while going through arguments.
pub(crate) enum Item<'v> {
    /// In a cell or an array.
    Held(&'v Value),
    /// Given directly as an argument.
    Given(&'v Value),
}

/// An error as an array of that one error, so that it goes with the places
/// of another array.
fn whole(val: Val) -> Val {
    match val {
        Val::Missing => Val::V(Value::Empty),
        other => other,
    }
}

fn finite(value: Value) -> Value {
    match value {
        Value::Number(n) => number(n),
        other => other,
    }
}

/// `:`, `,` and a space between references.
fn join_references(op: BinaryOp, left: Val, right: Val) -> Val {
    let areas = |val: &Val| -> Res<Vec<(usize, CellRange)>> {
        match val {
            Val::Area(sheet, range) => Ok(vec![(*sheet, *range)]),
            Val::Areas(areas) => Ok(areas.to_vec()),
            Val::V(Value::Error(error)) => Err(*error),
            _ => Err(CellError::Value),
        }
    };
    let (a, b) = match (areas(&left), areas(&right)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(error), _) | (_, Err(error)) => return Val::err(error),
    };
    let joined: Vec<(usize, CellRange)> = match op {
        BinaryOp::Range => {
            let sheet = a[0].0;
            if a.iter().chain(&b).any(|(s, _)| *s != sheet) {
                return Val::err(CellError::Value);
            }
            let mut all = a[0].1;
            for (_, range) in a.iter().chain(&b) {
                all.start.row = all.start.row.min(range.start.row);
                all.start.col = all.start.col.min(range.start.col);
                all.end.row = all.end.row.max(range.end.row);
                all.end.col = all.end.col.max(range.end.col);
            }
            vec![(sheet, all)]
        }
        BinaryOp::Union => a.into_iter().chain(b).collect(),
        _ => {
            let mut shared = Vec::new();
            for (sheet, x) in &a {
                for (other, y) in &b {
                    if sheet == other && x.intersects(y) {
                        shared.push((
                            *sheet,
                            CellRange {
                                start: CellRef::new(
                                    x.start.row.max(y.start.row),
                                    x.start.col.max(y.start.col),
                                ),
                                end: CellRef::new(
                                    x.end.row.min(y.end.row),
                                    x.end.col.min(y.end.col),
                                ),
                            },
                        ));
                    }
                }
            }
            shared
        }
    };
    match joined[..] {
        [] => Val::err(CellError::Null),
        [(sheet, range)] => Val::Area(sheet, range),
        _ => Val::Areas(joined.into()),
    }
}

/// A formula's final value: an empty result shows as 0, and numbers that
/// are not finite are `#NUM!`.
pub(crate) fn finish(value: Value) -> Value {
    match value {
        Value::Empty => Value::Number(0.0),
        other => finite(other),
    }
}

pub(crate) fn binary(op: BinaryOp, left: &Value, right: &Value) -> Value {
    if let Value::Error(error) = left {
        return Value::Error(*error);
    }
    if let Value::Error(error) = right {
        return Value::Error(*error);
    }
    let arithmetic = |f: fn(f64, f64) -> Res<f64>| -> Value {
        let x = match to_number(left) {
            Ok(x) => x,
            Err(error) => return Value::Error(error),
        };
        let y = match to_number(right) {
            Ok(y) => y,
            Err(error) => return Value::Error(error),
        };
        f(x, y).map_or_else(Value::Error, number)
    };
    match op {
        BinaryOp::Add => arithmetic(|x, y| Ok(x + y)),
        BinaryOp::Sub => arithmetic(|x, y| Ok(x - y)),
        BinaryOp::Mul => arithmetic(|x, y| Ok(x * y)),
        BinaryOp::Div => arithmetic(|x, y| {
            if y == 0.0 {
                Err(CellError::Div0)
            } else {
                Ok(x / y)
            }
        }),
        BinaryOp::Pow => arithmetic(power),
        BinaryOp::Concat => match (to_text(left), to_text(right)) {
            (Ok(a), Ok(b)) => Value::Text(a + &b),
            (Err(error), _) | (_, Err(error)) => Value::Error(error),
        },
        BinaryOp::Range | BinaryOp::Union | BinaryOp::Intersect => Value::Error(CellError::Value),
        _ => {
            let ordering = compare(left, right);
            Value::Bool(match op {
                BinaryOp::Eq => ordering == Ordering::Equal,
                BinaryOp::Ne => ordering != Ordering::Equal,
                BinaryOp::Lt => ordering == Ordering::Less,
                BinaryOp::Le => ordering != Ordering::Greater,
                BinaryOp::Gt => ordering == Ordering::Greater,
                _ => ordering != Ordering::Less,
            })
        }
    }
}

pub(crate) fn power(x: f64, y: f64) -> Res<f64> {
    if x == 0.0 && y == 0.0 {
        return Err(CellError::Num);
    }
    if x == 0.0 && y < 0.0 {
        return Err(CellError::Div0);
    }
    let result = if x < 0.0 && y.fract() != 0.0 {
        if !is_odd_root(y) {
            return Err(CellError::Num);
        }
        -(-x).powf(y)
    } else {
        x.powf(y)
    };
    if result.is_finite() {
        Ok(result)
    } else {
        Err(CellError::Num)
    }
}

/// Whether an exponent is 1/3, −1/5 and so on, to as many digits as an
/// `f64` has: Excel gives −2 for `(-8)^(1/3)`, though not 4 for
/// `(-8)^(2/3)`.
fn is_odd_root(y: f64) -> bool {
    let root = 1.0 / y;
    let whole = root.round();
    whole % 2.0 != 0.0 && (root - whole).abs() <= whole.abs() * 4e-15
}

/// What a formula gives in a cell of a sheet, by the values the cells have.
pub(crate) fn evaluate(
    sheets: &[Sheet],
    defined: &BTreeMap<String, DefinedName>,
    styles: &[CellStyle],
    spills: &Arc<Spills>,
    (sheet, own): (usize, CellRef),
    formula: &str,
) -> Option<Vec<Vec<Value>>> {
    let book = Book::new(sheets, defined);
    let node = book.compile(formula, own, sheet)?;
    let circular = QuickSet::default();
    let calc = Calc::new(sheets, &book, styles)
        .with_spills(spills.clone(), &circular)
        .within(sheets.iter().map(|sheet| sheet.cells.last()).collect());
    Some(calc.whole(&node, sheet, own))
}
