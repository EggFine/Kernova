//! Formulas: reading them ([`parse`]), the tree ([`Expr`]) and printing it
//! back, evaluation and reference adjustment.

pub mod ast;
mod clock;
pub(crate) mod eval;
pub mod functions;
mod help;
mod node;
mod parse;
pub(crate) mod refs;
mod scan;
pub(crate) mod text_value;
mod value;

pub use ast::{Addr, Area, BinaryOp, Expr, Line, Reference, UnaryOp};
#[doc(hidden)]
pub use clock::fix_clock;
pub use functions::{Category, FUNCTIONS, is_known};
pub use help::{ArgumentHelp, FunctionHelp, function_help, functions_in};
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
