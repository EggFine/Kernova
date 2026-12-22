//! Formulas: reading them ([`parse`]), the tree ([`Expr`]) and printing it
//! back, evaluation and reference adjustment.

pub mod ast;
pub(crate) mod eval;
pub mod functions;
mod help;
mod parse;
pub(crate) mod refs;
mod scan;
mod template;
pub(crate) mod tokens;

pub use ast::{Addr, Area, BinaryOp, Expr, Line, Reference, UnaryOp};
pub use functions::{FUNCTIONS, is_known};
pub use help::{Category, FunctionHelp, function_help, functions_in};
pub use parse::{ParseError, parse};
pub use scan::{FoundReference, call_at_end, references_in};
pub use template::Template;

/// A formula's text as it would read copied `rows` down and `cols` right,
/// relative references moved. References that would leave the sheet become
/// `#REF!`. In a formula Kernova cannot read, everything else stays as it
/// was written.
pub fn offset_text(text: &str, rows: i64, cols: i64) -> String {
    match parse(text) {
        Ok(mut expr) => {
            refs::offset_formula(&mut expr, rows, cols);
            expr.to_text()
        }
        Err(_) => refs::rewrite_tokens(text, |reference| {
            Some(Reference {
                sheet: reference.sheet.clone(),
                area: refs::offset_area(reference.area, rows, cols)?,
            })
        })
        .unwrap_or_else(|| text.to_owned()),
    }
}
