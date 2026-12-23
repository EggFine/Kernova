//! Cell addresses, values and contents.

use crate::StyleId;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::num::NonZeroU32;
use std::str::FromStr;

/// Rows a sheet may have, as in Excel.
pub const MAX_ROWS: u32 = 1_048_576;
/// Columns a sheet may have, as in Excel (`A` to `XFD`).
pub const MAX_COLS: u32 = 16_384;

/// A cell's place, zero-based. Shown and parsed as `A1`; `$A$1` parses
/// too. Ordered by row, then column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellRef {
    pub row: u32,
    pub col: u32,
}

impl CellRef {
    pub const fn new(row: u32, col: u32) -> Self {
        CellRef { row, col }
    }

    /// Whether the address is inside a sheet.
    pub fn is_valid(self) -> bool {
        self.row < MAX_ROWS && self.col < MAX_COLS
    }

    /// Moves by an offset; `None` if that leaves the sheet.
    pub fn offset(self, rows: i64, cols: i64) -> Option<CellRef> {
        let row = i64::from(self.row) + rows;
        let col = i64::from(self.col) + cols;
        ((0..i64::from(MAX_ROWS)).contains(&row) && (0..i64::from(MAX_COLS)).contains(&col))
            .then(|| CellRef::new(row as u32, col as u32))
    }
}

/// A column's letters: 0 is `A`, 26 is `AA`.
pub fn column_name(col: u32) -> String {
    let mut letters = String::new();
    push_column(&mut letters, col);
    letters
}

/// Writes a column's letters.
pub(crate) fn push_column(out: &mut String, col: u32) {
    if col >= 26 {
        push_column(out, col / 26 - 1);
    }
    out.push(char::from(b'A' + (col % 26) as u8));
}

/// Writes a row as people count it, from 1.
pub(crate) fn push_row(out: &mut String, row: u32) {
    let mut left = u64::from(row) + 1;
    let mut digits = [0u8; 10];
    let mut from = digits.len();
    while left > 0 {
        from -= 1;
        digits[from] = b'0' + (left % 10) as u8;
        left /= 10;
    }
    out.extend(digits[from..].iter().map(|digit| char::from(*digit)));
}

/// A column from its letters, in either case; `None` if not letters or
/// past `XFD`.
pub fn parse_column(letters: &str) -> Option<u32> {
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let mut n: u32 = 0;
    for b in letters.bytes() {
        if !b.is_ascii_alphabetic() {
            return None;
        }
        n = n * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1);
    }
    (1..=MAX_COLS).contains(&n).then(|| n - 1)
}

impl fmt::Display for CellRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", column_name(self.col), self.row as u64 + 1)
    }
}

/// Why text is not a cell address or range.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a cell address")]
pub struct BadAddress(pub String);

impl FromStr for CellRef {
    type Err = BadAddress;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || BadAddress(s.to_owned());
        let t = s.trim();
        let t = t.strip_prefix('$').unwrap_or(t);
        let split = t.find(|c: char| !c.is_ascii_alphabetic()).ok_or_else(bad)?;
        let (letters, rest) = t.split_at(split);
        let rest = rest.strip_prefix('$').unwrap_or(rest);
        let col = parse_column(letters).ok_or_else(bad)?;
        if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) || rest.starts_with('0') {
            return Err(bad());
        }
        let row: u32 = rest.parse().map_err(|_| bad())?;
        if row == 0 || row > MAX_ROWS {
            return Err(bad());
        }
        Ok(CellRef::new(row - 1, col))
    }
}

impl Serialize for CellRef {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for CellRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// A rectangle of cells, both corners included, `start` top left. Shown as
/// `A1:C3`; parses `A1`, `A1:C3`, whole columns `A:C` and whole rows `1:3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellRange {
    pub start: CellRef,
    pub end: CellRef,
}

impl CellRange {
    /// The range between two corners, in any order.
    pub fn new(a: CellRef, b: CellRef) -> Self {
        CellRange {
            start: CellRef::new(a.row.min(b.row), a.col.min(b.col)),
            end: CellRef::new(a.row.max(b.row), a.col.max(b.col)),
        }
    }

    pub fn cell(at: CellRef) -> Self {
        CellRange { start: at, end: at }
    }

    pub fn rows(&self) -> u32 {
        self.end.row - self.start.row + 1
    }

    pub fn cols(&self) -> u32 {
        self.end.col - self.start.col + 1
    }

    /// Cells in the range.
    pub fn len(&self) -> u64 {
        u64::from(self.rows()) * u64::from(self.cols())
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn contains(&self, at: CellRef) -> bool {
        (self.start.row..=self.end.row).contains(&at.row)
            && (self.start.col..=self.end.col).contains(&at.col)
    }

    pub fn intersects(&self, other: &CellRange) -> bool {
        self.start.row <= other.end.row
            && other.start.row <= self.end.row
            && self.start.col <= other.end.col
            && other.start.col <= self.end.col
    }

    /// The smallest range that takes in this one and another.
    pub fn around(self, other: CellRange) -> CellRange {
        let (a, b) = (self, other);
        CellRange {
            start: CellRef::new(a.start.row.min(b.start.row), a.start.col.min(b.start.col)),
            end: CellRef::new(a.end.row.max(b.end.row), a.end.col.max(b.end.col)),
        }
    }

    /// The cells it shares with another range.
    pub fn shared(&self, other: CellRange) -> Option<CellRange> {
        self.intersects(&other).then(|| CellRange {
            start: CellRef::new(
                self.start.row.max(other.start.row),
                self.start.col.max(other.start.col),
            ),
            end: CellRef::new(
                self.end.row.min(other.end.row),
                self.end.col.min(other.end.col),
            ),
        })
    }

    pub fn is_valid(&self) -> bool {
        self.start.is_valid()
            && self.end.is_valid()
            && self.start.row <= self.end.row
            && self.start.col <= self.end.col
    }

    /// Every cell, row by row.
    pub fn iter(&self) -> impl Iterator<Item = CellRef> + use<> {
        let (r0, r1, c0, c1) = (self.start.row, self.end.row, self.start.col, self.end.col);
        (r0..=r1).flat_map(move |row| (c0..=c1).map(move |col| CellRef::new(row, col)))
    }
}

impl fmt::Display for CellRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let whole_cols = self.start.row == 0 && self.end.row == MAX_ROWS - 1;
        let whole_rows = self.start.col == 0 && self.end.col == MAX_COLS - 1;
        if whole_cols && !whole_rows {
            write!(
                f,
                "{}:{}",
                column_name(self.start.col),
                column_name(self.end.col)
            )
        } else if whole_rows && !whole_cols {
            write!(f, "{}:{}", self.start.row + 1, self.end.row + 1)
        } else if self.start == self.end {
            write!(f, "{}", self.start)
        } else {
            write!(f, "{}:{}", self.start, self.end)
        }
    }
}

impl FromStr for CellRange {
    type Err = BadAddress;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || BadAddress(s.to_owned());
        let t = s.trim();
        let Some((a, b)) = t.split_once(':') else {
            return t.parse().map(CellRange::cell).map_err(|_| bad());
        };
        let strip = |p: &str| p.trim().replace('$', "");
        let (a, b) = (strip(a), strip(b));
        if let (Some(c0), Some(c1)) = (parse_column(&a), parse_column(&b)) {
            return Ok(CellRange::new(
                CellRef::new(0, c0),
                CellRef::new(MAX_ROWS - 1, c1),
            ));
        }
        let row = |p: &str| -> Option<u32> {
            let n: u32 = p.parse().ok()?;
            (1..=MAX_ROWS).contains(&n).then(|| n - 1)
        };
        if let (Some(r0), Some(r1)) = (row(&a), row(&b)) {
            return Ok(CellRange::new(
                CellRef::new(r0, 0),
                CellRef::new(r1, MAX_COLS - 1),
            ));
        }
        let a: CellRef = a.parse().map_err(|_| bad())?;
        let b: CellRef = b.parse().map_err(|_| bad())?;
        Ok(CellRange::new(a, b))
    }
}

impl Serialize for CellRange {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for CellRange {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// Excel's error values, and Kernova's own for circular references.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CellError {
    Div0,
    Na,
    Name,
    Null,
    Num,
    Ref,
    Value,
    /// A formula's array has no room to spread into (`#SPILL!`).
    Spill,
    /// A calculation the engine cannot give, such as an empty array or a
    /// LAMBDA left uncalled (`#CALC!`).
    Calc,
    /// A resource Kernova may not reach, such as a web address the user
    /// has not allowed (`#BLOCKED!`).
    Blocked,
    /// A service that did not answer (`#CONNECT!`).
    Connect,
    /// Data still being fetched (`#BUSY!`).
    Busy,
    /// Data still being fetched, as older files have it
    /// (`#GETTING_DATA`).
    GettingData,
    /// A field a linked data type does not have (`#FIELD!`).
    Field,
    /// A data type Kernova does not know (`#UNKNOWN!`).
    Unknown,
    /// The formula refers to itself, directly or through other cells.
    /// Kernova's own: Excel has no such value, and XLSX export writes the
    /// formula without a cached value.
    Circular,
}

impl CellError {
    /// Every error, longest names first where one starts another.
    pub const ALL: [CellError; 16] = [
        CellError::Div0,
        CellError::Na,
        CellError::Name,
        CellError::Null,
        CellError::Num,
        CellError::Ref,
        CellError::Value,
        CellError::Spill,
        CellError::Calc,
        CellError::Blocked,
        CellError::Connect,
        CellError::Busy,
        CellError::GettingData,
        CellError::Field,
        CellError::Unknown,
        CellError::Circular,
    ];

    /// The error as Excel shows it.
    pub fn as_str(self) -> &'static str {
        match self {
            CellError::Div0 => "#DIV/0!",
            CellError::Na => "#N/A",
            CellError::Name => "#NAME?",
            CellError::Null => "#NULL!",
            CellError::Num => "#NUM!",
            CellError::Ref => "#REF!",
            CellError::Value => "#VALUE!",
            CellError::Spill => "#SPILL!",
            CellError::Calc => "#CALC!",
            CellError::Blocked => "#BLOCKED!",
            CellError::Connect => "#CONNECT!",
            CellError::Busy => "#BUSY!",
            CellError::GettingData => "#GETTING_DATA",
            CellError::Field => "#FIELD!",
            CellError::Unknown => "#UNKNOWN!",
            CellError::Circular => "#CIRC!",
        }
    }

    /// Parses an error as Excel writes it, in either case.
    pub fn parse(text: &str) -> Option<CellError> {
        let upper = text.trim().to_ascii_uppercase();
        CellError::ALL
            .into_iter()
            .find(|error| error.as_str() == upper)
    }
}

impl fmt::Display for CellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A cell's value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type", content = "value")]
pub enum Value {
    #[default]
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
    Error(CellError),
}

impl Value {
    pub fn is_empty(&self) -> bool {
        matches!(self, Value::Empty)
    }

    /// The value as Excel's General format shows it.
    pub fn display(&self) -> String {
        match self {
            Value::Empty => String::new(),
            Value::Number(n) => crate::format::general(*n),
            Value::Text(text) => text.clone(),
            Value::Bool(true) => "TRUE".into(),
            Value::Bool(false) => "FALSE".into(),
            Value::Error(error) => error.as_str().into(),
        }
    }
}

/// What a cell holds: a value, or a formula with the value it last gave.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CellContent {
    Value(Value),
    Formula {
        /// The formula without its leading `=`.
        text: String,
        /// The value the formula gave when last calculated (or, for a
        /// formula Kernova cannot evaluate, the value the file had).
        cached: Value,
        /// The cells it fills, if it was entered with Ctrl+Shift+Enter;
        /// any other formula spills over as many as it gives values for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fills: Option<Extent>,
    },
}

/// How many rows and columns an array formula of the old kind fills,
/// however many values it gives: one value goes into all of them, and those
/// there is no value for show `#N/A`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Extent {
    rows: NonZeroU32,
    cols: NonZeroU32,
}

impl CellContent {
    pub fn is_formula(&self) -> bool {
        matches!(self, CellContent::Formula { .. })
    }
}

impl Extent {
    /// That of a range.
    pub fn of(range: CellRange) -> Self {
        let one = NonZeroU32::MIN;
        Extent {
            rows: one.saturating_add(range.rows() - 1),
            cols: one.saturating_add(range.cols() - 1),
        }
    }

    pub fn rows(self) -> u32 {
        self.rows.get()
    }

    pub fn cols(self) -> u32 {
        self.cols.get()
    }

    /// The cells filled from a cell on; `None` where the sheet ends before.
    pub fn from(self, start: CellRef) -> Option<CellRange> {
        let end = start.offset(i64::from(self.rows()) - 1, i64::from(self.cols()) - 1)?;
        Some(CellRange { start, end })
    }
}

impl Default for CellContent {
    fn default() -> Self {
        CellContent::Value(Value::Empty)
    }
}

/// A cell: its content and its style.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cell {
    pub content: CellContent,
    #[serde(default, skip_serializing_if = "StyleId::is_default")]
    pub style: StyleId,
}

impl Cell {
    pub fn value(value: Value) -> Self {
        Cell {
            content: CellContent::Value(value),
            style: StyleId::DEFAULT,
        }
    }

    pub fn formula(text: impl Into<String>) -> Self {
        Cell {
            content: CellContent::Formula {
                text: text.into(),
                cached: Value::Empty,
                fills: None,
            },
            style: StyleId::DEFAULT,
        }
    }

    /// The cells the formula here fills, if it was entered with
    /// Ctrl+Shift+Enter.
    pub fn fills(&self) -> Option<Extent> {
        match &self.content {
            CellContent::Formula { fills, .. } => *fills,
            CellContent::Value(_) => None,
        }
    }

    /// The cell's value: its own, or its formula's.
    pub fn computed(&self) -> &Value {
        match &self.content {
            CellContent::Value(value) => value,
            CellContent::Formula { cached, .. } => cached,
        }
    }

    pub fn formula_text(&self) -> Option<&str> {
        match &self.content {
            CellContent::Formula { text, .. } => Some(text),
            CellContent::Value(_) => None,
        }
    }

    /// Whether the cell holds nothing and has the default style, so a
    /// sheet need not keep it.
    pub fn is_blank(&self) -> bool {
        self.style.is_default() && matches!(self.content, CellContent::Value(Value::Empty))
    }
}
