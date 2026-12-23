//! Formulas as trees, and printing them back as text.

use crate::cell::{MAX_COLS, MAX_ROWS, push_column, push_row};
use crate::{CellError, Value};
use std::fmt;

/// One end of a reference: a cell's place, and whether the row and the
/// column are absolute (`$`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Addr {
    pub row: u32,
    pub col: u32,
    pub row_abs: bool,
    pub col_abs: bool,
}

/// One end of a whole-row or whole-column reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Line {
    pub index: u32,
    pub abs: bool,
}

/// What a reference covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Area {
    Cell(Addr),
    Range(Addr, Addr),
    /// Whole columns, `A:C`.
    Cols(Line, Line),
    /// Whole rows, `1:3`.
    Rows(Line, Line),
}

impl Area {
    /// The cells covered, top left and bottom right.
    pub fn bounds(&self) -> (u32, u32, u32, u32) {
        match *self {
            Area::Cell(a) => (a.row, a.col, a.row, a.col),
            Area::Range(a, b) => (
                a.row.min(b.row),
                a.col.min(b.col),
                a.row.max(b.row),
                a.col.max(b.col),
            ),
            Area::Cols(a, b) => (0, a.index.min(b.index), MAX_ROWS - 1, a.index.max(b.index)),
            Area::Rows(a, b) => (a.index.min(b.index), 0, a.index.max(b.index), MAX_COLS - 1),
        }
    }
}

/// A reference to cells, on the formula's own sheet when `sheet` is
/// `None`. With `last`, it covers the same cells of every sheet from
/// `sheet` to `last`, as in `一月:三月!B2`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reference {
    pub sheet: Option<String>,
    pub last: Option<String>,
    pub area: Area,
}

impl Reference {
    pub fn new(sheet: Option<String>, area: Area) -> Self {
        Reference {
            sheet,
            last: None,
            area,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    Neg,
    Plus,
    /// `@`: the one value of a range or an array that lines up with the
    /// formula's own cell.
    At,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Concat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// `:` between two references that are not plain cells, as in
    /// `A1:INDEX(B:B,5)`.
    Range,
    /// `,` between references in parentheses, as in `(A1,B2)`.
    Union,
    /// A space between references: the cells they share.
    Intersect,
}

impl BinaryOp {
    /// Whether it makes one reference of two.
    pub fn joins_references(self) -> bool {
        matches!(
            self,
            BinaryOp::Range | BinaryOp::Union | BinaryOp::Intersect
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Pow => "^",
            BinaryOp::Concat => "&",
            BinaryOp::Eq => "=",
            BinaryOp::Ne => "<>",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::Range => ":",
            BinaryOp::Union => ",",
            BinaryOp::Intersect => " ",
        }
    }
}

/// A formula as a tree. Parentheses are kept, so that printing gives the
/// formula back as it was written (less spaces).
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(f64),
    Text(String),
    Bool(bool),
    Error(CellError),
    /// An array constant, `{1,2;3,4}`, row by row. Every row is as long as
    /// the first.
    Array(Vec<Vec<Value>>),
    Ref(Reference),
    /// A name: one the workbook defines, one LET or LAMBDA gives, or a
    /// function named without its parentheses.
    Name(String),
    Unary(UnaryOp, Box<Expr>),
    Percent(Box<Expr>),
    /// `A1#`: the cells the array formula in a cell spreads into.
    Spilled(Box<Expr>),
    /// Values with operators of one precedence between them, worked out from
    /// the left: `1+2-3` is one chain, and `1+2*3` one in another. However
    /// long a sum is, the tree is no deeper.
    Chain(Box<Expr>, Vec<(BinaryOp, Expr)>),
    /// A function call; the name is in upper case, without Excel's
    /// `_xlfn.` prefix. A function Kernova does not know keeps the name as
    /// it was written.
    Call(String, Vec<Expr>),
    /// What an expression gives, called: `LAMBDA(x,x+1)(2)`.
    Apply(Box<Expr>, Vec<Expr>),
    /// A parameter of LAMBDA that may be left out, `[x]`.
    Optional(String),
    Paren(Box<Expr>),
    /// An argument left out, as in `IF(A1,,1)`.
    Missing,
}

/// The names LET and LAMBDA give in a call, in upper case, with the index
/// of the first argument that may use each.
fn names_given(name: &str, args: &[Expr]) -> Vec<(usize, String)> {
    match name {
        "LET" => args
            .iter()
            .enumerate()
            .step_by(2)
            .take(args.len() / 2)
            .filter_map(|(i, arg)| match arg {
                Expr::Name(name) => Some((i, name.to_uppercase())),
                _ => None,
            })
            .collect(),
        "LAMBDA" => args[..args.len().saturating_sub(1)]
            .iter()
            .filter_map(|arg| match arg {
                Expr::Name(name) | Expr::Optional(name) => Some((0, name.to_uppercase())),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

impl Expr {
    /// The parts of an expression, in order.
    pub(super) fn parts(&self) -> Vec<&Expr> {
        match self {
            Expr::Unary(_, e) | Expr::Percent(e) | Expr::Paren(e) | Expr::Spilled(e) => vec![e],
            Expr::Chain(first, rest) => {
                let rest = rest.iter().map(|(_, next)| next);
                std::iter::once(&**first).chain(rest).collect()
            }
            Expr::Call(_, args) => args.iter().collect(),
            Expr::Apply(e, args) => std::iter::once(&**e).chain(args).collect(),
            Expr::Number(_)
            | Expr::Text(_)
            | Expr::Bool(_)
            | Expr::Error(_)
            | Expr::Array(_)
            | Expr::Ref(_)
            | Expr::Name(_)
            | Expr::Optional(_)
            | Expr::Missing => Vec::new(),
        }
    }

    pub(crate) fn parts_mut(&mut self) -> Vec<&mut Expr> {
        match self {
            Expr::Unary(_, e) | Expr::Percent(e) | Expr::Paren(e) | Expr::Spilled(e) => vec![e],
            Expr::Chain(first, rest) => {
                let rest = rest.iter_mut().map(|(_, next)| next);
                std::iter::once(&mut **first).chain(rest).collect()
            }
            Expr::Call(_, args) => args.iter_mut().collect(),
            Expr::Apply(e, args) => std::iter::once(&mut **e).chain(args).collect(),
            Expr::Number(_)
            | Expr::Text(_)
            | Expr::Bool(_)
            | Expr::Error(_)
            | Expr::Array(_)
            | Expr::Ref(_)
            | Expr::Name(_)
            | Expr::Optional(_)
            | Expr::Missing => Vec::new(),
        }
    }

    /// Calls `f` on every reference, in order.
    pub fn visit_refs(&self, f: &mut impl FnMut(&Reference)) {
        if let Expr::Ref(reference) = self {
            f(reference);
        }
        for part in self.parts() {
            part.visit_refs(f);
        }
    }

    /// Replaces every reference with what `f` gives: `Some` of a new
    /// reference, or `None` for `#REF!`. Returns whether anything changed.
    pub fn map_refs(&mut self, f: &mut impl FnMut(&Reference) -> Option<Reference>) -> bool {
        if let Expr::Ref(reference) = self {
            return match f(reference) {
                Some(new) if new == *reference => false,
                Some(new) => {
                    *reference = new;
                    true
                }
                None => {
                    *self = Expr::Error(CellError::Ref);
                    true
                }
            };
        }
        // Every part is visited, so no short-circuiting.
        let mut changed = false;
        for part in self.parts_mut() {
            changed |= part.map_refs(f);
        }
        changed
    }

    /// Calls `f` on the name of every function called, leaving out names
    /// that LET or LAMBDA give.
    pub fn visit_calls(&self, f: &mut impl FnMut(&str)) {
        self.calls_in(&mut Vec::new(), f);
    }

    fn calls_in(&self, given: &mut Vec<String>, f: &mut impl FnMut(&str)) {
        let Expr::Call(name, args) = self else {
            for part in self.parts() {
                part.calls_in(given, f);
            }
            return;
        };
        if !given.contains(&name.to_uppercase()) {
            f(name);
        }
        let new = names_given(name, args);
        let before = given.len();
        for (i, arg) in args.iter().enumerate() {
            given.truncate(before);
            given.extend(
                new.iter()
                    .filter(|(from, _)| i >= *from)
                    .map(|(_, name)| name.clone()),
            );
            arg.calls_in(given, f);
        }
        given.truncate(before);
    }

    /// Calls `f` on every defined name.
    pub fn visit_names(&self, f: &mut impl FnMut(&str)) {
        if let Expr::Name(name) = self {
            f(name);
        }
        for part in self.parts() {
            part.visit_names(f);
        }
    }

    /// Whether it takes in cells that none of its references names, as
    /// `A1:INDEX(B:B,5)` and `A1#` do.
    pub fn finds_cells(&self) -> bool {
        let finds = match self {
            Expr::Spilled(_) => true,
            Expr::Chain(_, rest) => matches!(rest.first(), Some((BinaryOp::Range, _))),
            _ => false,
        };
        finds || self.parts().into_iter().any(Expr::finds_cells)
    }

    /// Whether Kernova can evaluate the formula: every function is one it
    /// knows.
    pub fn is_supported(&self) -> bool {
        let mut supported = true;
        self.visit_calls(&mut |name| supported &= super::functions::is_known(name));
        supported
    }
}

/// Whether a sheet name must be quoted in a reference.
pub fn needs_quotes(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return true;
    };
    if !(first.is_alphabetic() || first == '_') {
        return true;
    }
    if !name
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
    {
        return true;
    }
    // Names that read as a cell address or a logical value.
    let upper = name.to_ascii_uppercase();
    if upper == "TRUE" || upper == "FALSE" {
        return true;
    }
    if name.parse::<crate::CellRef>().is_ok() {
        return true;
    }
    // R1C1-style addresses.

    upper.strip_prefix('R').is_some_and(|rest| {
        rest.chars()
            .next()
            .is_none_or(|c| c.is_ascii_digit() || c == 'C')
    }) || upper
        .strip_prefix('C')
        .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
}

pub(crate) fn write_sheet(out: &mut String, name: &str) {
    if needs_quotes(name) {
        out.push('\'');
        out.push_str(&name.replace('\'', "''"));
        out.push('\'');
    } else {
        out.push_str(name);
    }
    out.push('!');
}

fn write_addr(out: &mut String, addr: Addr) {
    if addr.col_abs {
        out.push('$');
    }
    push_column(out, addr.col);
    if addr.row_abs {
        out.push('$');
    }
    push_row(out, addr.row);
}

fn write_line(out: &mut String, line: Line, column: bool) {
    if line.abs {
        out.push('$');
    }
    if column {
        push_column(out, line.index);
    } else {
        push_row(out, line.index);
    }
}

/// A number as a formula writes it.
pub fn number_text(n: f64) -> String {
    if n.is_finite() && n == n.trunc() && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let text = format!("{n}");
        if text.len() > 20 {
            format!("{n:e}").replace('e', "E")
        } else {
            text
        }
    }
}

impl Reference {
    pub fn write(&self, out: &mut String) {
        match (&self.sheet, &self.last) {
            (Some(sheet), Some(last)) => {
                if needs_quotes(sheet) || needs_quotes(last) {
                    out.push('\'');
                    out.push_str(&sheet.replace('\'', "''"));
                    out.push(':');
                    out.push_str(&last.replace('\'', "''"));
                    out.push_str("'!");
                } else {
                    out.push_str(sheet);
                    out.push(':');
                    out.push_str(last);
                    out.push('!');
                }
            }
            (Some(sheet), None) => write_sheet(out, sheet),
            _ => {}
        }
        self.area.write(out);
    }
}

impl Area {
    pub(crate) fn write(&self, out: &mut String) {
        match *self {
            Area::Cell(a) => write_addr(out, a),
            Area::Range(a, b) => {
                write_addr(out, a);
                out.push(':');
                write_addr(out, b);
            }
            Area::Cols(a, b) => {
                write_line(out, a, true);
                out.push(':');
                write_line(out, b, true);
            }
            Area::Rows(a, b) => {
                write_line(out, a, false);
                out.push(':');
                write_line(out, b, false);
            }
        }
    }
}

fn write_text(out: &mut String, text: &str) {
    out.push('"');
    out.push_str(&text.replace('"', "\"\""));
    out.push('"');
}

fn write_args(out: &mut String, args: &[Expr], in_file: bool, given: &mut Vec<String>) {
    out.push('(');
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        arg.write_in(out, in_file, given);
    }
    out.push(')');
}

impl Expr {
    /// Writes the formula, without a leading `=`. `in_file` writes it as
    /// XLSX files store it: `_xlfn.` before functions newer than Excel
    /// 2007, `_xlpm.` before the names LET and LAMBDA give, and functions
    /// for `@` and `#`.
    pub fn write(&self, out: &mut String, in_file: bool) {
        self.write_in(out, in_file, &mut Vec::new());
    }

    /// `given` holds the names LET and LAMBDA give around this part.
    fn write_in(&self, out: &mut String, in_file: bool, given: &mut Vec<String>) {
        match self {
            Expr::Number(n) => out.push_str(&number_text(*n)),
            Expr::Text(text) => write_text(out, text),
            Expr::Bool(true) => out.push_str("TRUE"),
            Expr::Bool(false) => out.push_str("FALSE"),
            Expr::Error(error) => out.push_str(error.as_str()),
            Expr::Array(rows) => {
                out.push('{');
                for (r, row) in rows.iter().enumerate() {
                    if r > 0 {
                        out.push(';');
                    }
                    for (c, value) in row.iter().enumerate() {
                        if c > 0 {
                            out.push(',');
                        }
                        match value {
                            Value::Number(n) => out.push_str(&number_text(*n)),
                            Value::Text(text) => write_text(out, text),
                            other => out.push_str(&other.display()),
                        }
                    }
                }
                out.push('}');
            }
            Expr::Ref(reference) => reference.write(out),
            Expr::Name(name) => {
                let mut name = name.as_str();
                if in_file {
                    let upper = name.to_uppercase();
                    if given.contains(&upper) {
                        out.push_str("_xlpm.");
                    } else if super::functions::is_known(&upper) {
                        out.push_str("_xleta.");
                        name = super::functions::file_name(name);
                    }
                }
                out.push_str(name);
            }
            Expr::Optional(name) => {
                if in_file {
                    out.push_str("_xlop.");
                    out.push_str(name);
                } else {
                    out.push('[');
                    out.push_str(name);
                    out.push(']');
                }
            }
            Expr::Unary(UnaryOp::At, e) if in_file => {
                out.push_str("_xlfn.SINGLE(");
                e.write_in(out, in_file, given);
                out.push(')');
            }
            Expr::Unary(op, e) => {
                out.push(match op {
                    UnaryOp::Neg => '-',
                    UnaryOp::Plus => '+',
                    UnaryOp::At => '@',
                });
                e.write_in(out, in_file, given);
            }
            Expr::Percent(e) => {
                e.write_in(out, in_file, given);
                out.push('%');
            }
            Expr::Spilled(e) if in_file => {
                out.push_str("_xlfn.ANCHORARRAY(");
                e.write_in(out, in_file, given);
                out.push(')');
            }
            Expr::Spilled(e) => {
                e.write_in(out, in_file, given);
                out.push('#');
            }
            Expr::Chain(first, rest) => {
                first.write_in(out, in_file, given);
                for (op, next) in rest {
                    out.push_str(op.as_str());
                    next.write_in(out, in_file, given);
                }
            }
            Expr::Call(name, args) => {
                if !in_file {
                    out.push_str(name);
                } else if given.contains(&name.to_uppercase()) {
                    out.push_str("_xlpm.");
                    out.push_str(name);
                } else {
                    out.push_str(super::functions::file_prefix(name));
                    out.push_str(super::functions::file_name(name));
                }
                let before = given.len();
                given.extend(names_given(name, args).into_iter().map(|(_, name)| name));
                write_args(out, args, in_file, given);
                given.truncate(before);
            }
            Expr::Apply(e, args) => {
                e.write_in(out, in_file, given);
                write_args(out, args, in_file, given);
            }
            Expr::Paren(e) => {
                out.push('(');
                e.write_in(out, in_file, given);
                out.push(')');
            }
            Expr::Missing => {}
        }
    }

    /// The formula's text as Kernova keeps it.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, false);
        out
    }

    /// The formula's text as an XLSX file stores it.
    pub fn to_file_text(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, true);
        out
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}
