//! What a formula works with while it is calculated: single values,
//! references, arrays and functions made with LAMBDA.

use super::functions::Func;
use super::node::Node;
use crate::format::round15;
use crate::{CellError, CellRange, Value};
use std::cmp::Ordering;
use std::sync::{Arc, LazyLock};

pub(crate) type Res<T> = Result<T, CellError>;

/// Arrays bigger than this are not made: `SEQUENCE(1048576,16384)` would
/// not fit in memory.
pub(crate) const MAX_ARRAY: u64 = 20_000_000;

/// What evaluating an expression gives.
#[derive(Clone, Debug)]
pub(crate) enum Val {
    V(Value),
    /// An argument left out between commas, or a LAMBDA parameter not
    /// given.
    Missing,
    /// Cells of the sheet at a place in the workbook.
    Area(usize, CellRange),
    /// Several references taken together: `(A1,B2:C3)`, or the same cells
    /// of several sheets.
    Areas(Arc<[(usize, CellRange)]>),
    Array(Arc<Array>),
    Lambda(Arc<Lambda>),
    /// Functions put side by side or one below another with HSTACK and
    /// VSTACK, for GROUPBY and PIVOTBY to work out several things at once.
    /// Anywhere else it is `#CALC!`.
    Stack(Arc<Stack>),
}

impl Val {
    pub fn err(error: CellError) -> Val {
        Val::V(Value::Error(error))
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, Val::Missing)
    }

    /// The error it is, if it is one.
    pub fn error(&self) -> Option<CellError> {
        match self {
            Val::V(Value::Error(error)) => Some(*error),
            _ => None,
        }
    }

    /// Whether it covers more than one value.
    pub fn is_many(&self) -> bool {
        match self {
            Val::Area(_, range) => range.start != range.end,
            Val::Areas(areas) => areas.len() != 1 || areas[0].1.start != areas[0].1.end,
            Val::Array(array) => array.rows != 1 || array.cols != 1,
            _ => false,
        }
    }

    pub fn is_reference(&self) -> bool {
        matches!(self, Val::Area(..) | Val::Areas(_))
    }
}

impl From<Value> for Val {
    fn from(value: Value) -> Self {
        Val::V(value)
    }
}

impl From<Array> for Val {
    fn from(array: Array) -> Self {
        Val::Array(Arc::new(array))
    }
}

impl From<Res<Value>> for Val {
    fn from(result: Res<Value>) -> Self {
        Val::V(result.unwrap_or_else(Value::Error))
    }
}

impl From<Res<Val>> for Val {
    fn from(result: Res<Val>) -> Self {
        result.unwrap_or_else(Val::err)
    }
}

impl From<Res<Array>> for Val {
    fn from(result: Res<Array>) -> Self {
        result.map_or_else(Val::err, Val::from)
    }
}

impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Value::Number(n)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Value::Text(text)
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Value::Text(text.to_owned())
    }
}

impl From<CellError> for Value {
    fn from(error: CellError) -> Self {
        Value::Error(error)
    }
}

/// A grid of values. Only the top left `held_rows` by `held_cols` are kept;
/// every other place holds `rest`. That is how a whole column can be taken
/// as an array: the cells in use are held, and the million below them are
/// all empty (or, after `A:A="x"`, all FALSE).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Array {
    rows: usize,
    cols: usize,
    held_rows: usize,
    held_cols: usize,
    data: Vec<Value>,
    rest: Value,
}

impl Array {
    /// An array of `data`, row by row. `#CALC!` if it is empty, as Excel
    /// has no empty arrays.
    pub fn new(rows: usize, cols: usize, data: Vec<Value>) -> Res<Array> {
        if rows == 0 || cols == 0 {
            return Err(CellError::Calc);
        }
        debug_assert_eq!(data.len(), rows * cols);
        Ok(Array {
            rows,
            cols,
            held_rows: rows,
            held_cols: cols,
            data,
            rest: Value::Empty,
        })
    }

    /// An array whose places outside the top left `held` are all `rest`.
    pub fn with_rest(
        (rows, cols): (usize, usize),
        (held_rows, held_cols): (usize, usize),
        data: Vec<Value>,
        rest: Value,
    ) -> Array {
        debug_assert!(held_rows <= rows && held_cols <= cols && rows > 0 && cols > 0);
        debug_assert_eq!(data.len(), held_rows * held_cols);
        Array {
            rows,
            cols,
            held_rows,
            held_cols,
            data,
            rest,
        }
    }

    /// An array filled place by place, refusing one too big to hold.
    pub fn build(rows: usize, cols: usize, mut f: impl FnMut(usize, usize) -> Value) -> Res<Array> {
        if rows as u64 * cols as u64 > MAX_ARRAY {
            return Err(CellError::Num);
        }
        let mut data = Vec::with_capacity(rows * cols);
        for r in 0..rows {
            for c in 0..cols {
                data.push(f(r, c));
            }
        }
        Array::new(rows, cols, data)
    }

    pub fn from_rows(rows: Vec<Vec<Value>>) -> Res<Array> {
        let cols = rows.first().map_or(0, Vec::len);
        Array::new(rows.len(), cols, rows.into_iter().flatten().collect())
    }

    /// One column.
    pub fn column(values: Vec<Value>) -> Res<Array> {
        Array::new(values.len(), 1, values)
    }

    /// One row.
    pub fn row(values: Vec<Value>) -> Res<Array> {
        Array::new(1, values.len(), values)
    }

    pub fn single(value: Value) -> Array {
        Array {
            rows: 1,
            cols: 1,
            held_rows: 1,
            held_cols: 1,
            data: vec![value],
            rest: Value::Empty,
        }
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn len(&self) -> usize {
        self.rows * self.cols
    }

    /// The rows and columns kept one by one; the others all hold
    /// [`Self::rest`].
    pub fn held(&self) -> (usize, usize) {
        (self.held_rows, self.held_cols)
    }

    pub fn rest(&self) -> &Value {
        &self.rest
    }

    /// How many places hold [`Self::rest`].
    pub fn rest_count(&self) -> usize {
        self.len() - self.held_rows * self.held_cols
    }

    pub fn get(&self, row: usize, col: usize) -> &Value {
        if row < self.held_rows && col < self.held_cols {
            &self.data[row * self.held_cols + col]
        } else {
            &self.rest
        }
    }

    /// The value at a place counted along the rows, for arrays of one row
    /// or one column.
    pub fn nth(&self, i: usize) -> &Value {
        self.get(i / self.cols, i % self.cols)
    }

    /// The values kept one by one, row by row.
    pub fn held_values(&self) -> &[Value] {
        &self.data
    }

    /// Every value, row by row. Slow for whole columns; where the rest can
    /// be told apart, use [`Self::held_values`] and [`Self::rest_count`].
    pub fn values(&self) -> impl Iterator<Item = &Value> {
        (0..self.rows).flat_map(move |r| (0..self.cols).map(move |c| self.get(r, c)))
    }

    pub fn into_first(self) -> Value {
        if self.held_rows == 0 || self.held_cols == 0 {
            return self.rest;
        }
        self.data.into_iter().next().unwrap_or_default()
    }

    /// Each value put through `f`.
    pub fn map(&self, mut f: impl FnMut(&Value) -> Value) -> Array {
        Array {
            data: self.data.iter().map(&mut f).collect(),
            rest: if self.rest_count() > 0 {
                f(&self.rest)
            } else {
                Value::Empty
            },
            ..*self
        }
    }

    pub fn transposed(&self) -> Array {
        let mut data = Vec::with_capacity(self.data.len());
        for c in 0..self.held_cols {
            for r in 0..self.held_rows {
                data.push(self.data[r * self.held_cols + c].clone());
            }
        }
        Array {
            rows: self.cols,
            cols: self.rows,
            held_rows: self.held_cols,
            held_cols: self.held_rows,
            data,
            rest: self.rest.clone(),
        }
    }

    /// One row as an array.
    pub fn row_at(&self, row: usize) -> Array {
        let held = if row < self.held_rows {
            self.held_cols
        } else {
            0
        };
        let from = row * self.held_cols;
        Array {
            rows: 1,
            cols: self.cols,
            held_rows: usize::from(held > 0),
            held_cols: held,
            data: if held > 0 {
                self.data[from..from + held].to_vec()
            } else {
                Vec::new()
            },
            rest: self.rest.clone(),
        }
    }

    /// One column as an array.
    pub fn col_at(&self, col: usize) -> Array {
        let held = if col < self.held_cols {
            self.held_rows
        } else {
            0
        };
        Array {
            rows: self.rows,
            cols: 1,
            held_rows: held,
            held_cols: usize::from(held > 0),
            data: (0..held)
                .map(|r| self.data[r * self.held_cols + col].clone())
                .collect(),
            rest: self.rest.clone(),
        }
    }
}

/// How many values a side of a result holds when `parts` are gone through
/// together: the longest, where one of length 1 goes with any.
fn joint(parts: impl Iterator<Item = usize>) -> usize {
    parts.max().unwrap_or(1)
}

/// Puts arrays through `f` place by place. An array of one row or one
/// column goes with every row or column of the others; places that only
/// some of them have are `#N/A`, as in Excel.
pub(crate) fn zip_arrays(arrays: &[&Array], mut f: impl FnMut(&[&Value]) -> Value) -> Res<Array> {
    let rows = joint(arrays.iter().map(|a| a.rows));
    let cols = joint(arrays.iter().map(|a| a.cols));
    // Which places have to be worked out one by one: those some array
    // holds. An array repeated along a side holds its values all along it.
    let mut held_rows = 0;
    let mut held_cols = 0;
    for a in arrays {
        if a.rows == 1 && a.cols == 1 {
            continue;
        }
        let (mut r, mut c) = a.held();
        if a.rows == 1 && rows > 1 && c > 0 {
            r = rows;
        }
        if a.cols == 1 && cols > 1 && r > 0 {
            c = cols;
        }
        // Past the end of a shorter array is #N/A, not its rest.
        if a.rows != 1 && a.rows < rows {
            r = rows;
            c = c.max(1);
        }
        if a.cols != 1 && a.cols < cols {
            c = cols;
            r = r.max(1);
        }
        held_rows = held_rows.max(r);
        held_cols = held_cols.max(c);
    }
    // The places outside are all alike only if none of the arrays changes
    // along a side it is not held to the end of.
    if held_rows > 0 && held_cols == 0 || held_cols > 0 && held_rows == 0 {
        held_rows = held_rows.max(1);
        held_cols = held_cols.max(1);
    }
    let mixed = arrays
        .iter()
        .any(|a| (a.rows != rows && a.rows != 1) || (a.cols != cols && a.cols != 1));
    if mixed {
        (held_rows, held_cols) = (rows, cols);
    }
    let place = |a: &Array, r: usize, c: usize| -> Option<(usize, usize)> {
        let r = if a.rows == 1 { 0 } else { r };
        let c = if a.cols == 1 { 0 } else { c };
        (r < a.rows && c < a.cols).then_some((r, c))
    };
    // Below what the arrays of many rows hold, one row is like the next
    // even where a row goes with them, as in `A:A={"x","y"}`. Mostly it is
    // the same all along too, and then that is the rest; so with columns.
    let used = |side: fn(&Array) -> (usize, usize)| {
        let sides = arrays.iter().map(|a| side(a));
        let held = sides.filter(|(len, _)| *len > 1).map(|(_, held)| held);
        held.max().unwrap_or(0)
    };
    let (below, right) = (
        used(|a| (a.rows, a.held_rows)),
        used(|a| (a.cols, a.held_cols)),
    );
    let mut at = |r: usize, c: usize| {
        let args: Vec<&Value> = arrays
            .iter()
            .filter_map(|a| place(a, r, c).map(|(r, c)| a.get(r, c)))
            .collect();
        f(&args)
    };
    let mut row_below: Vec<Value> = Vec::new();
    if !mixed && below < held_rows {
        row_below = (0..held_cols).map(|c| at(below, c)).collect();
        let corner = (held_cols < cols).then(|| at(below, cols - 1));
        let mut others = row_below.iter().skip(1).chain(&corner);
        if others.all(|value| *value == row_below[0]) {
            held_rows = below.max(1);
        }
    }
    if !mixed && right < held_cols {
        let column: Vec<Value> = (0..held_rows).map(|r| at(r, right)).collect();
        let corner = (held_rows < rows).then(|| at(rows - 1, right));
        let mut others = column.iter().skip(1).chain(&corner);
        if others.all(|value| *value == column[0]) {
            held_cols = right.max(1);
        }
    }
    if held_rows as u64 * held_cols as u64 > MAX_ARRAY {
        return Err(CellError::Num);
    }
    let mut args: Vec<&Value> = Vec::with_capacity(arrays.len());
    let mut data = Vec::with_capacity(held_rows * held_cols);
    for r in 0..held_rows {
        if r >= below && !row_below.is_empty() {
            data.extend_from_slice(&row_below[..held_cols]);
            continue;
        }
        for c in 0..held_cols {
            args.clear();
            for a in arrays {
                match place(a, r, c) {
                    Some((r, c)) => args.push(a.get(r, c)),
                    None => break,
                }
            }
            data.push(if args.len() == arrays.len() {
                f(&args)
            } else {
                Value::Error(CellError::Na)
            });
        }
    }
    let rest = if held_rows * held_cols < rows * cols {
        args.clear();
        for a in arrays {
            // The far corner lies outside what every array holds.
            args.push(match place(a, rows - 1, cols - 1) {
                Some((r, c)) => a.get(r, c),
                None => &Value::Error(CellError::Na),
            });
        }
        f(&args)
    } else {
        Value::Empty
    };
    Ok(Array::with_rest(
        (rows, cols),
        (held_rows, held_cols),
        data,
        rest,
    ))
}

/// A grid of what an [`Array`] cannot hold: functions side by side, as
/// GROUPBY takes them, or references, as OFFSET gives them for an array of
/// rows.
#[derive(Debug)]
pub(crate) struct Stack {
    pub rows: usize,
    pub cols: usize,
    /// Row by row: functions or references, and single values among them,
    /// such as labels or errors.
    pub vals: Vec<Val>,
}

impl Stack {
    /// Whether it is of references and not of functions.
    pub fn has_references(&self) -> bool {
        self.vals.iter().any(Val::is_reference)
    }

    pub fn get(&self, row: usize, col: usize) -> &Val {
        &self.vals[row * self.cols + col]
    }
}

/// A function made with LAMBDA, or one of Excel's own named without its
/// parentheses.
#[derive(Debug)]
pub(crate) enum Lambda {
    Made {
        params: Arc<[Param]>,
        body: Arc<Node>,
        /// The names in force where it was made.
        scope: Scope,
    },
    Built(&'static Func),
}

/// A parameter of LAMBDA.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Param {
    /// In upper case.
    pub name: Arc<str>,
    pub optional: bool,
}

/// The names LET and LAMBDA give, innermost first.
#[derive(Clone, Debug, Default)]
pub(crate) struct Scope(Option<Arc<Given>>);

#[derive(Debug)]
struct Given {
    name: Arc<str>,
    val: Val,
    outer: Scope,
}

impl Scope {
    pub fn with(&self, name: Arc<str>, val: Val) -> Scope {
        Scope(Some(Arc::new(Given {
            name,
            val,
            outer: self.clone(),
        })))
    }

    pub fn get(&self, name: &str) -> Option<&Val> {
        let mut at = self;
        while let Some(given) = &at.0 {
            if *given.name == *name {
                return Some(&given.val);
            }
            at = &given.outer;
        }
        None
    }
}

impl Drop for Scope {
    /// Long chains, as REDUCE could make of names or of functions that hold
    /// functions, are taken apart one by one rather than by dropping each
    /// inside the last.
    fn drop(&mut self) {
        let mut next = self.0.take();
        let mut held: Vec<Val> = Vec::new();
        loop {
            while let Some(given) = next.take().and_then(Arc::into_inner) {
                let Given { val, mut outer, .. } = given;
                if matches!(val, Val::Lambda(_) | Val::Stack(_)) {
                    held.push(val);
                }
                next = outer.0.take();
            }
            match held.pop() {
                Some(Val::Lambda(lambda)) => {
                    if let Some(Lambda::Made { mut scope, .. }) = Arc::into_inner(lambda) {
                        next = scope.0.take();
                    }
                }
                Some(Val::Stack(stack)) => {
                    let vals = Arc::into_inner(stack).map(|stack| stack.vals);
                    held.extend(vals.into_iter().flatten());
                }
                Some(_) => {}
                None => return,
            }
        }
    }
}

/// A finite number as a value, anything else `#NUM!`.
pub(crate) fn number(n: f64) -> Value {
    if n.is_finite() {
        // No negative zero.
        Value::Number(if n == 0.0 { 0.0 } else { n })
    } else {
        Value::Error(CellError::Num)
    }
}

/// A value as a number, as arithmetic takes it.
pub(crate) fn to_number(value: &Value) -> Res<f64> {
    match value {
        Value::Number(n) => Ok(*n),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Empty => Ok(0.0),
        Value::Text(text) => super::text_value::number_in(text).ok_or(CellError::Value),
        Value::Error(error) => Err(*error),
    }
}

/// A number as text in a formula, with up to 15 significant digits.
pub(crate) fn number_to_text(n: f64) -> String {
    // Whole numbers are by far the most common, and need no rounding.
    if n == n.trunc() && n.abs() < 1e15 {
        return format!("{}", n as i64);
    }
    let n = round15(n);
    if n == 0.0 {
        return "0".into();
    }
    // Excel writes a number in full while that takes 20 digits or fewer.
    let abs = n.abs();
    if abs >= 1e20 {
        return crate::format::scientific(n, 14);
    }
    let text = format!("{n}");
    if text.trim_start_matches('-').len() > 21 {
        crate::format::scientific(n, 14)
    } else {
        text
    }
}

/// A value as text.
pub(crate) fn to_text(value: &Value) -> Res<String> {
    match value {
        Value::Number(n) => Ok(number_to_text(*n)),
        Value::Text(text) => Ok(text.clone()),
        Value::Bool(true) => Ok("TRUE".into()),
        Value::Bool(false) => Ok("FALSE".into()),
        Value::Empty => Ok(String::new()),
        Value::Error(error) => Err(*error),
    }
}

pub(crate) fn to_bool(value: &Value) -> Res<bool> {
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

/// Two numbers as Excel compares them: by their first 15 digits, so that
/// `0.1+0.2` equals `0.3`.
pub(crate) fn compare_numbers(x: f64, y: f64) -> Ordering {
    if x == y {
        return Ordering::Equal;
    }
    // Further apart than the 15th digit could hide.
    if (x - y).abs() > x.abs().max(y.abs()) * 1e-14 {
        return x.partial_cmp(&y).unwrap_or(Ordering::Equal);
    }
    round15(x)
        .partial_cmp(&round15(y))
        .unwrap_or(Ordering::Equal)
}

/// Where each Chinese character stands in the order of its pinyin, counted
/// from 1 and by its distance from U+4E00; 0 for the ones that are not
/// among the 3755 of level 1 of GB 2312, which that standard lists by
/// pinyin.
static PINYIN: LazyLock<Vec<u16>> = LazyLock::new(|| {
    let mut order = vec![0; HAN.end as usize - HAN.start as usize];
    let mut count = 0;
    for lead in 0xb0..=0xd7u8 {
        for trail in 0xa1..=0xfeu8 {
            let bytes = [lead, trail];
            let (text, _, wrong) = encoding_rs::GBK.decode(&bytes);
            if let (false, Some(c)) = (wrong, text.chars().next())
                && HAN.contains(&(c as u32))
            {
                count += 1;
                order[(c as u32 - HAN.start) as usize] = count;
            }
        }
    }
    order
});

/// The common Chinese characters.
const HAN: std::ops::Range<u32> = 0x4e00..0xa000;

/// Where a character goes among others: Chinese ones after all others, the
/// common ones by their pinyin as Excel on a Chinese system has them, and
/// the rare ones after those.
fn place_of(c: char) -> u32 {
    let code = c as u32;
    if !HAN.contains(&code) {
        return code;
    }
    match PINYIN[(code - HAN.start) as usize] {
        0 => 0x30_0000 + code,
        at => 0x20_0000 + u32::from(at),
    }
}

/// The characters of text without their case. A sigma at the end of a word
/// is one like the others.
pub(crate) fn folded(text: &str) -> impl Iterator<Item = char> {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ς' { 'σ' } else { c })
}

/// What [`compare_text`] compares of a text.
pub(crate) fn text_places(text: &str) -> Vec<u32> {
    folded(text).map(place_of).collect()
}

/// Text as Excel compares it: letters without regard to case, and Chinese
/// by pinyin.
pub(crate) fn compare_text(x: &str, y: &str) -> Ordering {
    if x.is_ascii() && y.is_ascii() {
        return x
            .bytes()
            .map(|b| b.to_ascii_lowercase())
            .cmp(y.bytes().map(|b| b.to_ascii_lowercase()));
    }
    folded(x).map(place_of).cmp(folded(y).map(place_of))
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
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => compare_numbers(*x, *y),
        (Value::Text(x), Value::Text(y)) => compare_text(x, y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Empty, Value::Empty) => Ordering::Equal,
        (Value::Empty, Value::Text(y)) => compare_text("", y),
        (Value::Text(x), Value::Empty) => compare_text(x, ""),
        (Value::Empty, Value::Bool(y)) => false.cmp(y),
        (Value::Bool(x), Value::Empty) => x.cmp(&false),
        (Value::Empty, Value::Number(y)) => compare_numbers(0.0, *y),
        (Value::Number(x), Value::Empty) => compare_numbers(*x, 0.0),
        _ => rank(a).cmp(&rank(b)),
    }
}

/// The order SORT and the like put values in: numbers, text, logical
/// values, errors, and empty cells last.
pub(crate) fn sort_order(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Empty, Value::Empty) => Ordering::Equal,
        (Value::Empty, _) => Ordering::Greater,
        (_, Value::Empty) => Ordering::Less,
        _ => compare(a, b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(x: f64) -> Value {
        Value::Number(x)
    }

    #[test]
    fn arrays_go_together_as_in_excel() {
        let add = |v: &[&Value]| match (v[0], v[1]) {
            (Value::Number(a), Value::Number(b)) => n(a + b),
            _ => Value::Empty,
        };
        let column = Array::column(vec![n(1.), n(2.), n(3.)]).unwrap();
        let row = Array::row(vec![n(10.), n(20.)]).unwrap();
        let sum = zip_arrays(&[&column, &row], add).unwrap();
        assert_eq!((sum.rows(), sum.cols()), (3, 2));
        assert_eq!(*sum.get(2, 1), n(23.));
        // A shorter one has no value for the places past its end.
        let two = Array::column(vec![n(1.), n(2.)]).unwrap();
        let sum = zip_arrays(&[&column, &two], add).unwrap();
        assert_eq!(*sum.get(1, 0), n(4.));
        assert_eq!(*sum.get(2, 0), Value::Error(CellError::Na));
    }

    #[test]
    fn whole_columns_are_held_only_where_used() {
        let whole = Array::with_rest((1000, 1), (2, 1), vec![n(1.), n(2.)], Value::Empty);
        let more = Array::with_rest((1000, 1), (3, 1), vec![n(5.), n(6.), n(7.)], n(9.));
        let is = |v: &[&Value]| Value::Bool(v[0].is_empty() && *v[1] == Value::Number(9.));
        let both = zip_arrays(&[&whole, &more], is).unwrap();
        assert_eq!(both.held(), (3, 1));
        assert_eq!(*both.get(2, 0), Value::Bool(false));
        assert_eq!(*both.get(999, 0), Value::Bool(true));
        assert_eq!(both.rest_count(), 997);
        // With a row, every row of it differs, so all are held.
        let row = Array::row(vec![n(1.), n(2.)]).unwrap();
        let grid = zip_arrays(&[&whole, &row], |v| v[1].clone()).unwrap();
        assert_eq!((grid.rows(), grid.cols()), (1000, 2));
        assert_eq!(*grid.get(999, 1), n(2.));
        assert_eq!(grid.held().0, 1000);
        // Unless what comes of it is the same.
        let is = |v: &[&Value]| Value::Bool(v[0] == v[1]);
        let grid = zip_arrays(&[&whole, &row], is).unwrap();
        assert_eq!((grid.rows(), grid.cols(), grid.held()), (1000, 2, (2, 2)));
        assert_eq!(*grid.get(1, 1), Value::Bool(true));
        assert_eq!(*grid.get(999, 1), Value::Bool(false));
        let turned = zip_arrays(&[&row.transposed(), &whole.transposed()], is).unwrap();
        assert_eq!(turned, grid.transposed());
        // An empty column, and one held to its end.
        let empty = Array::with_rest((1000, 1), (0, 0), Vec::new(), Value::Empty);
        let grid = zip_arrays(&[&empty, &row], is).unwrap();
        assert_eq!((grid.held(), grid.rest()), ((1, 2), &Value::Bool(false)));
        assert_eq!(grid.rest_count(), 1998);
    }

    /// Whatever is held, each place is what it would be alone.
    #[test]
    fn arrays_go_together_place_by_place() {
        let mut state = 7u32;
        let mut random = |below: usize| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as usize % below
        };
        for _ in 0..3000 {
            let sides = [[1, 1], [6, 1], [1, 5], [6, 5], [3, 5], [6, 2]];
            let mut array = || {
                let most = if random(4) > 0 { 4 } else { 6 };
                let [rows, cols] = sides[random(most)];
                let held = match random(4) {
                    0 => (rows, cols),
                    _ => (random(rows + 1), random(cols + 1)),
                };
                let held = if held.0 * held.1 == 0 { (0, 0) } else { held };
                let data = (0..held.0 * held.1).map(|_| n(random(2) as f64)).collect();
                Array::with_rest((rows, cols), held, data, n(random(2) as f64))
            };
            let (a, b, c) = (array(), array(), array());
            let sum = |v: &[&Value]| {
                let numbers = v.iter().map(|v| match v {
                    Value::Number(n) => *n,
                    _ => 100.,
                });
                n((numbers.sum::<f64>() / 2.).floor())
            };
            let all = zip_arrays(&[&a, &b, &c], sum).unwrap();
            for (r, c_) in (0..all.rows()).flat_map(|r| (0..all.cols()).map(move |c| (r, c))) {
                let one = |array: &Array| {
                    let r = if array.rows() == 1 { 0 } else { r };
                    let c = if array.cols() == 1 { 0 } else { c_ };
                    (r < array.rows() && c < array.cols()).then(|| array.get(r, c).clone())
                };
                let values: Option<Vec<Value>> = [&a, &b, &c].into_iter().map(one).collect();
                let wanted = match &values {
                    Some(values) => sum(&values.iter().collect::<Vec<_>>()),
                    None => Value::Error(CellError::Na),
                };
                assert_eq!(*all.get(r, c_), wanted, "{a:?} {b:?} {c:?} at {r}, {c_}");
            }
        }
    }

    #[test]
    fn numbers_compare_by_fifteen_digits() {
        assert_eq!(compare_numbers(0.1 + 0.2, 0.3), Ordering::Equal);
        assert_eq!(compare_numbers(1.0, 1.0 + 1e-13), Ordering::Less);
    }

    #[test]
    fn chinese_compares_by_pinyin() {
        let mut places = ["中埔", "西壤", "Zeta", "平城", "北路", "东阳", "1号"];
        places.sort_by(|a, b| compare_text(a, b));
        assert_eq!(
            places,
            ["1号", "Zeta", "北路", "东阳", "平城", "西壤", "中埔"]
        );
        assert_eq!(compare_text("ＡＢ文", "ａｂ文"), Ordering::Equal);
        // Characters outside level 1 still differ from one another.
        assert_ne!(compare_text("鑫", "犇"), Ordering::Equal);
    }

    #[test]
    fn numbers_as_text() {
        assert_eq!(number_to_text(1.0 / 3.0), "0.333333333333333");
        assert_eq!(number_to_text(-1234.5), "-1234.5");
        assert_eq!(number_to_text(1e15), "1000000000000000");
        assert_eq!(number_to_text(1.5e-7), "0.00000015");
        assert_eq!(number_to_text(1e21), "1E+21");
    }
}
