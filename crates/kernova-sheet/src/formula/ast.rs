//! Formulas as trees, and printing them back as text.

use crate::CellError;
use crate::cell::{MAX_COLS, MAX_ROWS, column_name};
use std::fmt::{self, Write};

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
/// `None`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reference {
    pub sheet: Option<String>,
    pub area: Area,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    Neg,
    Plus,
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
}

impl BinaryOp {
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
    Ref(Reference),
    /// A name Kernova does not know, such as a defined name. Evaluates to
    /// `#NAME?`.
    Name(String),
    Unary(UnaryOp, Box<Expr>),
    Percent(Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    /// A function call; the name is in upper case, without Excel's
    /// `_xlfn.` prefix.
    Call(String, Vec<Expr>),
    Paren(Box<Expr>),
    /// An argument left out, as in `IF(A1,,1)`.
    Missing,
}

impl Expr {
    /// Calls `f` on every reference, in order.
    pub fn visit_refs(&self, f: &mut impl FnMut(&Reference)) {
        match self {
            Expr::Ref(reference) => f(reference),
            Expr::Unary(_, e) | Expr::Percent(e) | Expr::Paren(e) => e.visit_refs(f),
            Expr::Binary(_, a, b) => {
                a.visit_refs(f);
                b.visit_refs(f);
            }
            Expr::Call(_, args) => args.iter().for_each(|arg| arg.visit_refs(f)),
            _ => {}
        }
    }

    /// Replaces every reference with what `f` gives: `Some` of a new
    /// reference, or `None` for `#REF!`. Returns whether anything changed.
    pub fn map_refs(&mut self, f: &mut impl FnMut(&Reference) -> Option<Reference>) -> bool {
        match self {
            Expr::Ref(reference) => match f(reference) {
                Some(new) if new == *reference => false,
                Some(new) => {
                    *reference = new;
                    true
                }
                None => {
                    *self = Expr::Error(CellError::Ref);
                    true
                }
            },
            Expr::Unary(_, e) | Expr::Percent(e) | Expr::Paren(e) => e.map_refs(f),
            Expr::Binary(_, a, b) => {
                let left = a.map_refs(f);
                b.map_refs(f) || left
            }
            Expr::Call(_, args) => {
                // Every argument is visited, so no short-circuiting.
                let mut changed = false;
                for arg in args {
                    changed |= arg.map_refs(f);
                }
                changed
            }
            _ => false,
        }
    }

    /// Calls `f` on every function's name.
    pub fn visit_calls(&self, f: &mut impl FnMut(&str)) {
        match self {
            Expr::Unary(_, e) | Expr::Percent(e) | Expr::Paren(e) => e.visit_calls(f),
            Expr::Binary(_, a, b) => {
                a.visit_calls(f);
                b.visit_calls(f);
            }
            Expr::Call(name, args) => {
                f(name);
                args.iter().for_each(|arg| arg.visit_calls(f));
            }
            _ => {}
        }
    }

    /// Calls `f` on every defined name.
    pub fn visit_names(&self, f: &mut impl FnMut(&str)) {
        match self {
            Expr::Name(name) => f(name),
            Expr::Unary(_, e) | Expr::Percent(e) | Expr::Paren(e) => e.visit_names(f),
            Expr::Binary(_, a, b) => {
                a.visit_names(f);
                b.visit_names(f);
            }
            Expr::Call(_, args) => args.iter().for_each(|arg| arg.visit_names(f)),
            _ => {}
        }
    }

    /// Whether Kernova can evaluate the formula: every function is one it
    /// knows and no unknown names appear.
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
    if !(first.is_ascii_alphabetic() || first == '_') {
        return true;
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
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
    out.push_str(&column_name(addr.col));
    if addr.row_abs {
        out.push('$');
    }
    let _ = write!(out, "{}", addr.row as u64 + 1);
}

fn write_line(out: &mut String, line: Line, column: bool) {
    if line.abs {
        out.push('$');
    }
    if column {
        out.push_str(&column_name(line.index));
    } else {
        let _ = write!(out, "{}", line.index as u64 + 1);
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
        if let Some(sheet) = &self.sheet {
            write_sheet(out, sheet);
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

impl Expr {
    /// Writes the formula, without a leading `=`. `prefix_new` adds
    /// Excel's `_xlfn.` to functions newer than Excel 2007, as files
    /// store them.
    pub fn write(&self, out: &mut String, prefix_new: bool) {
        match self {
            Expr::Number(n) => out.push_str(&number_text(*n)),
            Expr::Text(text) => {
                out.push('"');
                out.push_str(&text.replace('"', "\"\""));
                out.push('"');
            }
            Expr::Bool(true) => out.push_str("TRUE"),
            Expr::Bool(false) => out.push_str("FALSE"),
            Expr::Error(error) => out.push_str(error.as_str()),
            Expr::Ref(reference) => reference.write(out),
            Expr::Name(name) => out.push_str(name),
            Expr::Unary(op, e) => {
                out.push(if *op == UnaryOp::Neg { '-' } else { '+' });
                e.write(out, prefix_new);
            }
            Expr::Percent(e) => {
                e.write(out, prefix_new);
                out.push('%');
            }
            Expr::Binary(op, a, b) => {
                a.write(out, prefix_new);
                out.push_str(op.as_str());
                b.write(out, prefix_new);
            }
            Expr::Call(name, args) => {
                if prefix_new && super::functions::is_new_in_file(name) {
                    out.push_str("_xlfn.");
                }
                out.push_str(name);
                out.push('(');
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    arg.write(out, prefix_new);
                }
                out.push(')');
            }
            Expr::Paren(e) => {
                out.push('(');
                e.write(out, prefix_new);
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
