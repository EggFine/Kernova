//! Evaluating formulas: a full recalculation with memoisation and cycle
//! detection.

use super::ast::{BinaryOp, Expr, Reference, UnaryOp};
use super::parse::parse;
use crate::cell::MAX_COLS;
use crate::format::round15;
use crate::input::parse_number;
use crate::{Cell, CellContent, CellError, CellRange, CellRef, DefinedName, Sheet, Value};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// Evaluation nested deeper than this is put off and resumed from the
/// deepest cell, so long chains of references never exhaust the stack.
const MAX_DEPTH: usize = 160;

/// What evaluating an expression gives: a value, or cells it refers to.
#[derive(Clone, Debug)]
pub(crate) enum Val {
    V(Value),
    Area(usize, CellRange),
}

impl From<Value> for Val {
    fn from(value: Value) -> Self {
        Val::V(value)
    }
}

pub(crate) fn err(error: CellError) -> Val {
    Val::V(Value::Error(error))
}

enum State {
    Busy,
    Done(Value),
}

/// One recalculation of a workbook.
pub(crate) struct Calc<'a> {
    pub(crate) sheets: &'a [Sheet],
    names: HashMap<String, usize>,
    /// The workbook's defined names, by the name in upper case, parsed;
    /// `None` for one that does not parse.
    defined: HashMap<String, Option<Rc<Expr>>>,
    /// The names being evaluated, to catch one that refers to itself.
    naming: Vec<String>,
    exprs: HashMap<(usize, CellRef), Option<Rc<Expr>>>,
    state: HashMap<(usize, CellRef), State>,
    /// Per sheet, the last row and column that hold a cell.
    pub(crate) used: Vec<Option<(u32, u32)>>,
    depth: usize,
    aborted: bool,
    deferred: Vec<(usize, CellRef)>,
}

/// The parsed formula of a cell, if Kernova can evaluate it.
pub(crate) fn evaluable(text: &str) -> Option<Expr> {
    parse(text).ok().filter(Expr::is_supported)
}

impl<'a> Calc<'a> {
    pub(crate) fn new(sheets: &'a [Sheet], defined: &BTreeMap<String, DefinedName>) -> Self {
        let defined = defined
            .iter()
            .map(|(key, name)| (key.clone(), parse(&name.refers_to).ok().map(Rc::new)))
            .collect();
        let names = sheets
            .iter()
            .enumerate()
            .map(|(i, sheet)| (sheet.name().to_lowercase(), i))
            .collect();
        let used = sheets
            .iter()
            .map(|sheet| {
                let mut bounds: Option<(u32, u32)> = None;
                for at in sheet.cells.keys() {
                    let (r, c) = bounds.unwrap_or((0, 0));
                    bounds = Some((r.max(at.row), c.max(at.col)));
                }
                bounds
            })
            .collect();
        Calc {
            sheets,
            names,
            defined,
            naming: Vec::new(),
            exprs: HashMap::new(),
            state: HashMap::new(),
            used,
            depth: 0,
            aborted: false,
            deferred: Vec::new(),
        }
    }

    /// Calculates every formula Kernova can evaluate and returns the new
    /// cached values.
    pub(crate) fn run(mut self) -> Vec<(usize, CellRef, Value)> {
        let sheets = self.sheets;
        let mut formulas = Vec::new();
        for (s, sheet) in sheets.iter().enumerate() {
            for (at, cell) in &sheet.cells {
                if let CellContent::Formula { text, .. } = &cell.content {
                    if let Some(expr) = evaluable(text) {
                        self.exprs.insert((s, *at), Some(Rc::new(expr)));
                        formulas.push((s, *at));
                    } else {
                        self.exprs.insert((s, *at), None);
                    }
                }
            }
        }
        for &(s, at) in &formulas {
            self.root(s, at);
        }
        formulas
            .into_iter()
            .map(|(s, at)| {
                let value = match self.state.remove(&(s, at)) {
                    Some(State::Done(value)) => value,
                    _ => Value::Error(CellError::Circular),
                };
                (s, at, value)
            })
            .collect()
    }

    fn root(&mut self, s: usize, at: CellRef) {
        loop {
            self.aborted = false;
            self.cell_value(s, at);
            if !self.aborted {
                return;
            }
            // Evaluate from the deepest cell put off upwards.
            while let Some(&(ds, dat)) = self.deferred.last() {
                self.aborted = false;
                self.cell_value(ds, dat);
                if !self.aborted {
                    self.deferred.pop();
                }
            }
        }
    }

    pub(crate) fn sheet_index(&self, reference: &Reference, current: usize) -> Option<usize> {
        match &reference.sheet {
            None => Some(current),
            Some(name) => self.names.get(&name.to_lowercase()).copied(),
        }
    }

    /// The value of a cell, calculating its formula if need be.
    pub(crate) fn cell_value(&mut self, s: usize, at: CellRef) -> Value {
        let sheets = self.sheets;
        let Some(cell) = sheets.get(s).and_then(|sheet| sheet.cells.get(&at)) else {
            return Value::Empty;
        };
        let cached = match &cell.content {
            CellContent::Value(value) => return value.clone(),
            CellContent::Formula { cached, .. } => cached,
        };
        match self.state.get(&(s, at)) {
            Some(State::Done(value)) => return value.clone(),
            Some(State::Busy) => return Value::Error(CellError::Circular),
            None => {}
        }
        let expr = match self.exprs.get(&(s, at)) {
            Some(Some(expr)) => expr.clone(),
            // A formula Kernova cannot evaluate keeps the file's value.
            _ => return cached.clone(),
        };
        if self.aborted {
            return Value::Empty;
        }
        if self.depth >= MAX_DEPTH {
            self.aborted = true;
            self.deferred.push((s, at));
            return Value::Empty;
        }
        self.state.insert((s, at), State::Busy);
        self.depth += 1;
        let result = self.eval(&expr, s);
        let value = self.scalar(result, s);
        self.depth -= 1;
        if self.aborted {
            self.state.remove(&(s, at));
            return Value::Empty;
        }
        let value = finish(value);
        self.state.insert((s, at), State::Done(value.clone()));
        value
    }

    pub(crate) fn eval(&mut self, expr: &Expr, s: usize) -> Val {
        if self.aborted {
            return Val::V(Value::Empty);
        }
        match expr {
            Expr::Number(n) => Value::Number(*n).into(),
            Expr::Text(text) => Value::Text(text.clone()).into(),
            Expr::Bool(b) => Value::Bool(*b).into(),
            Expr::Error(error) => err(*error),
            Expr::Missing => Value::Empty.into(),
            Expr::Name(name) => {
                let key = name.to_uppercase();
                match self.defined.get(&key).cloned().flatten() {
                    Some(expr) if !self.naming.contains(&key) => {
                        self.naming.push(key);
                        let value = self.eval(&expr, s);
                        self.naming.pop();
                        value
                    }
                    _ => err(CellError::Name),
                }
            }
            Expr::Ref(reference) => match self.sheet_index(reference, s) {
                Some(index) => {
                    let (r0, c0, r1, c1) = reference.area.bounds();
                    Val::Area(
                        index,
                        CellRange::new(CellRef::new(r0, c0), CellRef::new(r1, c1)),
                    )
                }
                None => err(CellError::Ref),
            },
            Expr::Paren(inner) => self.eval(inner, s),
            Expr::Unary(op, inner) => {
                let value = self.eval_scalar(inner, s);
                match to_number(&value) {
                    Ok(n) => num(if *op == UnaryOp::Neg { -n } else { n }),
                    Err(error) => err(error),
                }
            }
            Expr::Percent(inner) => {
                let value = self.eval_scalar(inner, s);
                match to_number(&value) {
                    Ok(n) => num(n / 100.0),
                    Err(error) => err(error),
                }
            }
            Expr::Binary(op, a, b) => {
                let left = self.eval_scalar(a, s);
                let right = self.eval_scalar(b, s);
                binary(*op, &left, &right).into()
            }
            Expr::Call(name, args) => self.call(name, args, s),
        }
    }

    /// Evaluates to a single value: a reference to one cell gives that
    /// cell's value; a reference to more than one gives `#VALUE!`.
    pub(crate) fn eval_scalar(&mut self, expr: &Expr, s: usize) -> Value {
        let val = self.eval(expr, s);
        self.scalar(val, s)
    }

    pub(crate) fn scalar(&mut self, val: Val, _s: usize) -> Value {
        match val {
            Val::V(value) => value,
            Val::Area(sheet, range) if range.start == range.end => {
                self.cell_value(sheet, range.start)
            }
            Val::Area(..) => Value::Error(CellError::Value),
        }
    }

    /// The range clipped to the cells its sheet uses, or `None` if none of
    /// them is in it.
    pub(crate) fn clip(&self, sheet: usize, range: CellRange) -> Option<CellRange> {
        let (rows, cols) = self.used.get(sheet).copied().flatten()?;
        if range.start.row > rows || range.start.col > cols {
            return None;
        }
        Some(CellRange {
            start: range.start,
            end: CellRef::new(range.end.row.min(rows), range.end.col.min(cols)),
        })
    }

    /// The cells of a range that hold something, row by row, with their
    /// values.
    pub(crate) fn area_values(&mut self, sheet: usize, range: CellRange) -> Vec<(CellRef, Value)> {
        let sheets = self.sheets;
        let Some(data) = sheets.get(sheet) else {
            return Vec::new();
        };
        let places: Vec<CellRef> = data
            .cells
            .range(CellRef::new(range.start.row, 0)..=CellRef::new(range.end.row, MAX_COLS - 1))
            .map(|(at, _)| *at)
            .filter(|at| (range.start.col..=range.end.col).contains(&at.col))
            .collect();
        places
            .into_iter()
            .map(|at| (at, self.cell_value(sheet, at)))
            .collect()
    }

    /// The values of a range as a grid, clipped to the cells its sheet
    /// uses; `(rows, cols)` give the range's full size.
    pub(crate) fn grid(&mut self, sheet: usize, range: CellRange) -> Grid {
        let rows = range.rows() as usize;
        let cols = range.cols() as usize;
        let mut grid = Grid {
            rows,
            cols,
            cells: HashMap::new(),
        };
        if let Some(clipped) = self.clip(sheet, range) {
            for (at, value) in self.area_values(sheet, clipped) {
                grid.cells.insert(
                    (
                        (at.row - range.start.row) as usize,
                        (at.col - range.start.col) as usize,
                    ),
                    value,
                );
            }
        }
        grid
    }
}

/// A range's values by place, empty where nothing is kept.
pub(crate) struct Grid {
    pub rows: usize,
    pub cols: usize,
    pub cells: HashMap<(usize, usize), Value>,
}

impl Grid {
    pub fn get(&self, row: usize, col: usize) -> Value {
        self.cells.get(&(row, col)).cloned().unwrap_or(Value::Empty)
    }

    /// The last row that holds something, plus one.
    pub fn used_rows(&self) -> usize {
        self.cells.keys().map(|(r, _)| r + 1).max().unwrap_or(0)
    }

    pub fn used_cols(&self) -> usize {
        self.cells.keys().map(|(_, c)| c + 1).max().unwrap_or(0)
    }

    pub fn from_value(value: Value) -> Grid {
        let mut cells = HashMap::new();
        cells.insert((0, 0), value);
        Grid {
            rows: 1,
            cols: 1,
            cells,
        }
    }
}

/// A formula's final value: an empty result shows as 0, and numbers that
/// are not finite are `#NUM!`.
fn finish(value: Value) -> Value {
    match value {
        Value::Empty => Value::Number(0.0),
        Value::Number(n) if !n.is_finite() => Value::Error(CellError::Num),
        // No negative zero.
        Value::Number(0.0) => Value::Number(0.0),
        other => other,
    }
}

pub(crate) fn num(n: f64) -> Val {
    if n.is_finite() {
        Val::V(Value::Number(n))
    } else {
        err(CellError::Num)
    }
}

/// A value as a number, as arithmetic takes it.
pub(crate) fn to_number(value: &Value) -> Result<f64, CellError> {
    match value {
        Value::Number(n) => Ok(*n),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Empty => Ok(0.0),
        Value::Text(text) => parse_number(text).map(|(n, _)| n).ok_or(CellError::Value),
        Value::Error(error) => Err(*error),
    }
}

/// A number as text in a formula, with up to 15 significant digits.
pub(crate) fn number_to_text(n: f64) -> String {
    let n = round15(n);
    if n == 0.0 {
        return "0".into();
    }
    let abs = n.abs();
    if !(1e-15..1e15).contains(&abs) {
        return crate::format::scientific(n, 14);
    }
    let text = format!("{n}");
    if text.contains('e') {
        crate::format::scientific(n, 14)
    } else {
        text
    }
}

pub(crate) fn to_text(value: &Value) -> Result<String, CellError> {
    match value {
        Value::Number(n) => Ok(number_to_text(*n)),
        Value::Text(text) => Ok(text.clone()),
        Value::Bool(true) => Ok("TRUE".into()),
        Value::Bool(false) => Ok("FALSE".into()),
        Value::Empty => Ok(String::new()),
        Value::Error(error) => Err(*error),
    }
}

pub(crate) fn to_bool(value: &Value) -> Result<bool, CellError> {
    match value {
        Value::Bool(b) => Ok(*b),
        Value::Number(n) => Ok(*n != 0.0),
        Value::Empty => Ok(false),
        Value::Text(text) if text.eq_ignore_ascii_case("true") => Ok(true),
        Value::Text(text) if text.eq_ignore_ascii_case("false") => Ok(false),
        Value::Text(_) => Err(CellError::Value),
        Value::Error(error) => Err(*error),
    }
}

/// Excel's order of values: numbers, then text (ignoring case), then
/// logical values. An empty cell compares as 0, empty text or FALSE,
/// whichever the other side is.
pub(crate) fn compare(a: &Value, b: &Value) -> Ordering {
    let rank = |v: &Value| match v {
        Value::Number(_) | Value::Empty => 0,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Error(_) => 3,
    };
    let (a, b) = match (a, b) {
        (Value::Empty, Value::Text(_)) => (&Value::Text(String::new()), b),
        (Value::Text(_), Value::Empty) => (a, &Value::Text(String::new())),
        (Value::Empty, Value::Bool(_)) => (&Value::Bool(false), b),
        (Value::Bool(_), Value::Empty) => (a, &Value::Bool(false)),
        _ => (a, b),
    };
    match (a, b) {
        (Value::Text(x), Value::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        _ if rank(a) == 0 && rank(b) == 0 => {
            let x = to_number(a).unwrap_or(0.0);
            let y = to_number(b).unwrap_or(0.0);
            x.partial_cmp(&y).unwrap_or(Ordering::Equal)
        }
        _ => rank(a).cmp(&rank(b)),
    }
}

pub(crate) fn binary(op: BinaryOp, left: &Value, right: &Value) -> Value {
    if let Value::Error(error) = left {
        return Value::Error(*error);
    }
    if let Value::Error(error) = right {
        return Value::Error(*error);
    }
    let arithmetic = |f: fn(f64, f64) -> Result<f64, CellError>| -> Value {
        let x = match to_number(left) {
            Ok(x) => x,
            Err(error) => return Value::Error(error),
        };
        let y = match to_number(right) {
            Ok(y) => y,
            Err(error) => return Value::Error(error),
        };
        match f(x, y) {
            Ok(n) if n.is_finite() => Value::Number(n),
            Ok(_) => Value::Error(CellError::Num),
            Err(error) => Value::Error(error),
        }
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

pub(crate) fn power(x: f64, y: f64) -> Result<f64, CellError> {
    if x == 0.0 && y == 0.0 {
        return Err(CellError::Num);
    }
    if x == 0.0 && y < 0.0 {
        return Err(CellError::Div0);
    }
    if x < 0.0 && y.fract() != 0.0 {
        return Err(CellError::Num);
    }
    let result = x.powf(y);
    if result.is_finite() {
        Ok(result)
    } else {
        Err(CellError::Num)
    }
}

/// Recalculates a workbook's sheets in place.
pub(crate) fn recalculate(sheets: &mut [Sheet], defined: &BTreeMap<String, DefinedName>) {
    let results = Calc::new(sheets, defined).run();
    for (s, at, value) in results {
        if let Some(Cell {
            content: CellContent::Formula { cached, .. },
            ..
        }) = sheets[s].cells.get_mut(&at)
        {
            *cached = value;
        }
    }
}
