//! Formulas: reading them ([`parse`]), the tree ([`Expr`]) and printing it
//! back, evaluation and reference adjustment.

pub mod ast;
pub(crate) mod eval;
pub mod functions;
mod help;
mod parse;
pub(crate) mod refs;
mod scan;

pub use ast::{Addr, Area, BinaryOp, Expr, Line, Reference, UnaryOp};
pub use functions::{FUNCTIONS, is_known};
pub use help::{Category, FunctionHelp, function_help, functions_in};
pub use parse::{ParseError, parse};
pub use scan::{FoundReference, call_at_end, references_in};

/// A formula's text as it would read copied `rows` down and `cols` right,
/// relative references moved; `None` if it does not parse. References
/// that would leave the sheet become `#REF!`.
pub fn offset_text(text: &str, rows: i64, cols: i64) -> Option<String> {
    let mut expr = parse(text).ok()?;
    refs::offset_formula(&mut expr, rows, cols);
    Some(expr.to_text())
}
