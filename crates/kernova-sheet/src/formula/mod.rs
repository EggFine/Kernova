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
/// `#REF!`. Everything else stays as it was written.
pub fn offset_text(text: &str, rows: i64, cols: i64) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    let mut from = 0;
    for tokens::Found { span, sheet, area } in tokens::references(text) {
        let moved = refs::offset_area(area, rows, cols);
        if moved == Some(area) {
            continue;
        }
        out.push_str(&text[from..span.start]);
        match moved {
            Some(area) => sheet.write(&mut out, area),
            None => out.push_str("#REF!"),
        }
        from = span.end;
    }
    out.push_str(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moved by finding the references in the text, and by reading the
    /// formula and writing it anew.
    #[test]
    fn a_formula_moves_the_same_both_ways() {
        let formulas = [
            "A1+$B$2*C$3-$D4",
            "SUM(A1:B2,$A$1:A5,C:C,$3:7)",
            "'一 月'!A1&Data!B2&\"A1\"",
            "IF(A1>=10%,\"B2\",LOG10(C3))",
            "SUM(一月:三月!A1:B2)",
            "{1,2;3,4}*A1#",
            "LET(a,B2,b,C3,LAMBDA(x,x+a*b)(D4))",
            "-A1^2%=B1<>C1",
            "INDEX(A1:B9,2,1):C10",
            "#REF!+A1+#N/A",
            "@A1:A9+XFD1048576",
        ];
        for text in formulas {
            let text = parse(text).unwrap().to_text();
            for (rows, cols) in [(0, 0), (1, 0), (0, 2), (-1, 0), (0, -1), (5, 7), (-3, 1)] {
                let mut read = parse(&text).unwrap();
                read.map_refs(&mut |reference| {
                    Some(Reference {
                        area: refs::offset_area(reference.area, rows, cols)?,
                        ..reference.clone()
                    })
                });
                assert_eq!(offset_text(&text, rows, cols), read.to_text(), "{text}");
            }
        }
    }
}
