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
mod template;
pub(crate) mod text_value;
pub(crate) mod tokens;
mod value;

pub use ast::{Addr, Area, BinaryOp, Expr, Line, Reference, UnaryOp};
#[doc(hidden)]
pub use clock::fix_clock;
pub use functions::{Category, FUNCTIONS, is_known};
pub use help::{ArgumentHelp, FunctionHelp, function_help, functions_in};
pub use parse::{ParseError, parse};
pub use scan::{FoundReference, call_at_end, references_in};
pub use template::Template;

/// Cells of a sheet as a formula names them wherever it stands:
/// `Sheet1!$A$1:$B$5`.
pub fn fixed(sheet: &str, range: crate::CellRange) -> String {
    let mut text = String::new();
    ast::write_sheet(&mut text, sheet);
    let cell = |at: crate::CellRef| format!("${}${}", crate::column_name(at.col), at.row + 1);
    text.push_str(&cell(range.start));
    if range.start != range.end {
        text.push(':');
        text.push_str(&cell(range.end));
    }
    text
}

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
