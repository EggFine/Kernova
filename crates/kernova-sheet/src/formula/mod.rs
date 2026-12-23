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
pub use clock::now;
pub use dynamic::{FileArray, FileFormula, Names, from_file};
pub(crate) use dynamic::{one_value, to_file};
pub use functions::{Category, FUNCTIONS, going_out, is_known};
pub use help::{ArgumentHelp, FunctionHelp, function_help, functions_in};
pub use parse::{ParseError, parse};
pub use scan::{CallAt, FoundReference, call_around, call_at_end, first_call, references_in};
pub use template::Template;

use std::ops::Range;

/// Does something that may go deep, on more stack if less than `LEFT` is
/// left, which is more than anything takes before it asks again. The main
/// thread has a megabyte on Windows, and threads of a pool may have half
/// that.
fn with_stack<T>(work: impl FnOnce() -> T) -> T {
    const LEFT: usize = 192 * 1024;
    const MORE: usize = 4 * 1024 * 1024;
    stacker::maybe_grow(LEFT, MORE, work)
}

/// A formula as files write it, with the names of newer functions marked.
pub(crate) fn file_text(text: &str) -> String {
    parse(text).map_or_else(|_| text.to_owned(), |expr| expr.to_file_text())
}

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

/// F4 in formula text being typed, as Excel has it: the references that
/// `selected` (bytes; empty for a caret) touches go from `A1` to `$A$1`,
/// `A$1`, `$A1` and back. Of a range, only the ends it touches do. Gives
/// what part of the text changes and what it becomes; `None` where no
/// reference is.
pub fn next_absolute(text: &str, selected: Range<usize>) -> Option<(Range<usize>, String)> {
    let touched = |place: &Range<usize>| place.start <= selected.end && selected.start <= place.end;
    let next = |addr: Addr| {
        let (row_abs, col_abs) = match (addr.row_abs, addr.col_abs) {
            (false, false) => (true, true),
            (true, true) => (true, false),
            (true, false) => (false, true),
            (false, true) => (false, false),
        };
        Addr {
            row_abs,
            col_abs,
            ..addr
        }
    };
    let line = |line: Line| Line {
        abs: !line.abs,
        ..line
    };
    let mut changed: Option<(Range<usize>, String)> = None;
    for tokens::Found { span, area, .. } in tokens::references(text) {
        if !touched(&span) {
            continue;
        }
        let written = &text[span.clone()];
        // Past the sheet's name.
        let start = span.start + written.rfind('!').map_or(0, |at| at + 1);
        let (first, second) = match text[start..span.end].find(':') {
            Some(colon) => (start..start + colon, start + colon + 1..span.end),
            None => (start..span.end, start..span.end),
        };
        // On the sheet's name, the whole of it.
        let named = !touched(&(start..span.end));
        let (first, second) = (named || touched(&first), named || touched(&second));
        let area = match area {
            Area::Cell(addr) => Area::Cell(next(addr)),
            Area::Range(a, b) => Area::Range(
                if first { next(a) } else { a },
                if second { next(b) } else { b },
            ),
            Area::Rows(a, b) => Area::Rows(
                if first { line(a) } else { a },
                if second { line(b) } else { b },
            ),
            Area::Cols(a, b) => Area::Cols(
                if first { line(a) } else { a },
                if second { line(b) } else { b },
            ),
        };
        let (place, out) = changed.get_or_insert_with(|| (start..start, String::new()));
        out.push_str(&text[place.end..start]);
        area.write(out);
        place.end = span.end;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `|` is where the caret is, or both ends of what is selected.
    #[track_caller]
    fn f4(marked: &str) -> String {
        let places: Vec<usize> = marked.match_indices('|').map(|(at, _)| at).collect();
        let text = marked.replace('|', "");
        let from = places[0];
        let to = places.get(1).map_or(from, |at| at - 1);
        match next_absolute(&text, from..to) {
            Some((span, new)) => format!("{}{new}{}", &text[..span.start], &text[span.end..]),
            None => text,
        }
    }

    #[test]
    fn f4_goes_round_the_four_ways_to_write_a_reference() {
        assert_eq!(f4("=A1|"), "=$A$1");
        assert_eq!(f4("=$A$1|"), "=A$1");
        assert_eq!(f4("=A$1|"), "=$A1");
        assert_eq!(f4("=$A1|"), "=A1");
        assert_eq!(f4("=|b2*C3"), "=$B$2*C3");
        assert_eq!(f4("=B2*C|3"), "=B2*$C$3");
        assert_eq!(f4("=SUM(|A:A)"), "=SUM($A:A)");
        assert_eq!(f4("=SUM(|3:7|)"), "=SUM($3:$7)");
        assert_eq!(f4("='一 月'!A1|+1"), "='一 月'!$A$1+1");
        assert_eq!(f4("=一|月!A1:B2"), "=一月!$A$1:$B$2");
    }

    #[test]
    fn f4_changes_the_ends_of_a_range_it_touches() {
        assert_eq!(f4("=SUM(A1:A10|)"), "=SUM(A1:$A$10)");
        assert_eq!(f4("=SUM(A|1:A10)"), "=SUM($A$1:A10)");
        assert_eq!(f4("=SUM(A1|:|A10)"), "=SUM($A$1:$A$10)");
        assert_eq!(f4("=SUM(|$A$1:$A$10|)"), "=SUM(A$1:A$10)");
        assert_eq!(f4("|=A1+Data!B2*\"C3\"|"), "=$A$1+Data!$B$2*\"C3\"");
    }

    #[test]
    fn f4_leaves_what_is_no_reference() {
        assert_eq!(f4("=LOG10|(A1)"), "=LOG10(A1)");
        assert_eq!(f4("=\"A1|\""), "=\"A1\"");
        assert_eq!(f4("=1+|2"), "=1+2");
        assert_eq!(f4("|"), "");
    }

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
