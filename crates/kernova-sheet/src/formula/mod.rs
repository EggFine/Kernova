//! Formulas: reading them ([`parse`]), the tree ([`Expr`]) and printing it
//! back, evaluation and reference adjustment.

mod again;
pub mod ast;
pub(crate) mod clock;
mod dynamic;
pub(crate) mod eval;
pub mod functions;
mod help;
pub(crate) mod node;
mod parse;
pub(crate) mod reads;
pub(crate) mod refs;
mod scan;
mod template;
pub(crate) mod text_value;
pub(crate) mod tokens;
pub(crate) mod totals;
pub(crate) mod value;

pub use ast::{Addr, Area, BinaryOp, Expr, Line, Reference, UnaryOp};
#[doc(hidden)]
pub use clock::fix_clock;
pub(crate) use dynamic::to_file;
pub use dynamic::{FileArray, FileFormula, Names, from_file};
pub use functions::{Category, FUNCTIONS, is_known};
pub use help::{ArgumentHelp, FunctionHelp, function_help, functions_in};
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
                area: refs::offset_area(reference.area, rows, cols)?,
                ..reference.clone()
            })
        })
        .unwrap_or_else(|| text.to_owned()),
    }
}
