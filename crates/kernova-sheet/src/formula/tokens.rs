//! Finding the references in formula text without reading the rest of it.
//!
//! [`parse`](super::parse) reads the formulas Kernova evaluates. A workbook
//! holds others: table references, array constants, functions and operators
//! Kernova has not heard of, and formulas in charts, conditional formats
//! and names. Their references still have to follow the cells. This finds
//! them and leaves every other character alone.

use super::ast::{Addr, Area, Line, write_sheet};
use super::refs::write_run;
use crate::cell::{MAX_COLS, MAX_ROWS, parse_column};
use std::ops::Range;

/// The sheet or sheets a reference names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Named {
    /// None: the formula's own sheet.
    Own,
    One(String),
    /// `一月:三月!A1`, the same cells of a run of sheets.
    Run(String, String),
}

impl Named {
    /// Writes a reference to cells there.
    pub fn write(&self, out: &mut String, area: Area) {
        match self {
            Named::Own => {}
            Named::One(name) => write_sheet(out, name),
            Named::Run(a, b) => return write_run(out, a, b, area),
        }
        area.write(out);
    }
}

/// A reference found in formula text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    /// Where it is, in bytes, its sheet's name included.
    pub span: Range<usize>,
    pub sheet: Named,
    pub area: Area,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '_' | '.' | '$' | '\\' | '?')
        || (!c.is_ascii() && !c.is_whitespace())
}

/// One end of a reference: a row, a column, or both, with whether each is
/// absolute, and where it ends.
struct End {
    row: Option<(u32, bool)>,
    col: Option<(u32, bool)>,
    end: usize,
}

struct Scanner<'a> {
    text: &'a str,
    /// The characters with their places, unless each is a byte.
    chars: Option<Vec<(usize, char)>>,
}

impl Scanner<'_> {
    fn at(&self, i: usize) -> Option<char> {
        match &self.chars {
            None => self.text.as_bytes().get(i).map(|byte| char::from(*byte)),
            Some(chars) => chars.get(i).map(|(_, c)| *c),
        }
    }

    fn byte(&self, i: usize) -> usize {
        match &self.chars {
            None => i.min(self.text.len()),
            Some(chars) => chars.get(i).map_or(self.text.len(), |(at, _)| *at),
        }
    }

    fn slice(&self, from: usize, to: usize) -> &str {
        &self.text[self.byte(from)..self.byte(to)]
    }

    fn end_at(&self, from: usize) -> Option<End> {
        let mut i = from;
        let mut dollar = self.at(i) == Some('$');
        i += usize::from(dollar);
        let letters_from = i;
        while self.at(i).is_some_and(|c| c.is_ascii_alphabetic()) {
            i += 1;
        }
        let letters = self.slice(letters_from, i);
        let col = if letters.is_empty() {
            None
        } else {
            let col = (parse_column(letters)?, dollar);
            dollar = self.at(i) == Some('$');
            i += usize::from(dollar);
            Some(col)
        };
        let digits_from = i;
        while self.at(i).is_some_and(|c| c.is_ascii_digit()) {
            i += 1;
        }
        if digits_from == i {
            // A column alone; a `$` after it belongs to nothing.
            return (col.is_some() && !dollar).then_some(End {
                row: None,
                col,
                end: i,
            });
        }
        let digits = self.slice(digits_from, i);
        let row: u32 = digits.parse().ok()?;
        if row == 0 || row > MAX_ROWS || digits.starts_with('0') {
            return None;
        }
        Some(End {
            row: Some((row - 1, dollar)),
            col,
            end: i,
        })
    }

    /// The reference starting at `from`, and where it ends.
    fn area_at(&self, from: usize) -> Option<(Area, usize)> {
        let ends_here = |i: usize| {
            self.at(i)
                .is_none_or(|c| !is_word(c) && !matches!(c, '(' | '!' | '['))
        };
        let first = self.end_at(from)?;
        if self.at(first.end) == Some(':')
            && let Some(second) = self.end_at(first.end + 1)
            && ends_here(second.end)
        {
            let addr = |row: (u32, bool), col: (u32, bool)| Addr {
                row: row.0,
                col: col.0,
                row_abs: row.1,
                col_abs: col.1,
            };
            let line = |(index, abs): (u32, bool)| Line { index, abs };
            let area = match (first.row, first.col, second.row, second.col) {
                (Some(r), Some(c), Some(r2), Some(c2)) => {
                    Some(Area::Range(addr(r, c), addr(r2, c2)))
                }
                (None, Some(c), None, Some(c2)) => Some(Area::Cols(line(c), line(c2))),
                (Some(r), None, Some(r2), None) => Some(Area::Rows(line(r), line(r2))),
                _ => None,
            };
            if let Some(area) = area {
                return Some((area, second.end));
            }
        }
        match (first.row, first.col) {
            (Some((row, row_abs)), Some((col, col_abs))) if ends_here(first.end) => Some((
                Area::Cell(Addr {
                    row,
                    col,
                    row_abs,
                    col_abs,
                }),
                first.end,
            )),
            _ => None,
        }
    }

    /// Past the text in double quotes that starts at `i`.
    fn past_text(&self, mut i: usize) -> usize {
        i += 1;
        while let Some(c) = self.at(i) {
            i += 1;
            if c == '"' {
                if self.at(i) != Some('"') {
                    break;
                }
                i += 1;
            }
        }
        i
    }

    /// Past the brackets that start at `i`: a table's columns, or another
    /// workbook's number. In a table's, `'` keeps the next character from
    /// meaning anything.
    fn past_brackets(&self, mut i: usize) -> usize {
        let mut depth = 0usize;
        while let Some(c) = self.at(i) {
            i += 1;
            match c {
                '\'' => i += 1,
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        i.min(self.chars.as_ref().map_or(self.text.len(), Vec::len))
    }

    fn past_word(&self, mut i: usize) -> usize {
        while self.at(i).is_some_and(is_word) {
            i += 1;
        }
        i
    }

    /// The name in single quotes that starts at `i`, and where it ends.
    fn quoted(&self, mut i: usize) -> Option<(String, usize)> {
        let mut name = String::new();
        i += 1;
        while let Some(c) = self.at(i) {
            i += 1;
            if c == '\'' {
                if self.at(i) != Some('\'') {
                    return Some((name, i));
                }
                i += 1;
            }
            name.push(c);
        }
        None
    }

    fn word(&self, from: usize, to: usize) -> String {
        self.slice(from, to).to_owned()
    }

    /// Past an area that is none of this workbook's, such as the one in
    /// `[1]Sheet1!A1`.
    fn past_area(&self, i: usize) -> usize {
        self.area_at(i)
            .map_or_else(|| self.past_word(i), |(_, end)| end)
    }
}

/// The references in a formula, in order. Those to other workbooks are
/// left out, and so are names, table references, and anything in quotes.
pub(crate) fn references(text: &str) -> Vec<Found> {
    let scan = Scanner {
        text,
        chars: (!text.is_ascii()).then(|| text.char_indices().collect()),
    };
    let mut found = Vec::with_capacity(4);
    let mut i = 0;
    while let Some(c) = scan.at(i) {
        let start = i;
        let (sheet, from) = match c {
            '"' => {
                i = scan.past_text(i);
                continue;
            }
            '[' => {
                // `[1]Sheet1!A1`, unless it is a table's, which comes right
                // after the table's name and ends the word.
                i = scan.past_brackets(i);
                let word = scan.past_word(i);
                if scan.at(word) == Some('!') {
                    i = scan.past_area(word + 1);
                }
                continue;
            }
            '#' => {
                // An error, `#REF!`, and an area after it that is lost too.
                i += 1;
                while scan
                    .at(i)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '/')
                {
                    i += 1;
                }
                if matches!(scan.at(i), Some('!' | '?')) {
                    i = scan.past_area(i + 1);
                }
                continue;
            }
            '\'' => {
                let Some((name, end)) = scan.quoted(i) else {
                    break;
                };
                if scan.at(end) != Some('!') {
                    i = end;
                    continue;
                }
                // Another workbook's sheet, with or without its path.
                if name.contains(['[', ']', '\\', '/']) {
                    i = scan.past_area(end + 1);
                    continue;
                }
                let sheet = match name.split_once(':') {
                    Some((a, b)) => Named::Run(a.to_owned(), b.to_owned()),
                    None => Named::One(name),
                };
                (sheet, end + 1)
            }
            c if is_word(c) => {
                let end = scan.past_word(i);
                if scan.at(end) == Some('!') {
                    (Named::One(scan.word(i, end)), end + 1)
                } else if scan.at(end) == Some(':')
                    && let last = scan.past_word(end + 1)
                    && last > end + 1
                    && scan.at(last) == Some('!')
                    && scan.area_at(i).is_none()
                {
                    let run = Named::Run(scan.word(i, end), scan.word(end + 1, last));
                    (run, last + 1)
                } else {
                    (Named::Own, i)
                }
            }
            _ => {
                i += 1;
                continue;
            }
        };
        match scan.area_at(from) {
            Some((area, end)) => {
                found.push(Found {
                    span: scan.byte(start)..scan.byte(end),
                    sheet,
                    area,
                });
                i = end;
            }
            None => {
                // A name, a function or a number, and a table's brackets.
                i = scan.past_word(from).max(i + 1);
                if scan.at(i) == Some('[') {
                    i = scan.past_brackets(i);
                }
            }
        }
    }
    debug_assert!(found.iter().all(|f| f.area.bounds().3 < MAX_COLS));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(text: &str) -> Vec<&str> {
        references(text)
            .into_iter()
            .map(|found| &text[found.span])
            .collect()
    }

    #[test]
    fn finds_what_the_parser_cannot_read() {
        assert_eq!(
            spans("_xlfn.ANCHORARRAY(B2)+SUM(表1[[#This Row],[A1]:[B2]],$C3:D$4)"),
            ["B2", "$C3:D$4"]
        );
        assert_eq!(spans("{1,2;3,4}*'销售 明细'!$A:$B"), ["'销售 明细'!$A:$B"]);
        assert_eq!(
            spans("(Sheet1!$A$1:$A$3,Sheet1!$C$1)"),
            ["Sheet1!$A$1:$A$3", "Sheet1!$C$1"]
        );
        assert_eq!(spans("OFFSET(A1:INDEX(B:B,9),0,0)"), ["A1", "B:B"]);
    }

    #[test]
    fn leaves_other_workbooks_errors_names_and_text() {
        assert!(spans("[1]Sheet1!A1+'[2]a b'!$B$2").is_empty());
        assert!(spans("'C:\\x\\[b.xlsx]S'!A1&\"A1\"\"B2\"").is_empty());
        assert!(spans("#REF!$A$1+#N/A+Sheet1!#REF!").is_empty());
        assert!(spans("LOG10(1E5)+TAX2024x+A1_b+率A1").is_empty());
        assert!(spans("Tax[A1]+Tax[a'[A1']b]").is_empty());
        assert_eq!(spans("#REF!+A1"), ["A1"]);
        assert_eq!(spans("IF(#N/A,A1,B1)"), ["A1", "B1"]);
    }

    #[test]
    fn reads_runs_of_sheets() {
        let found = references("SUM(一月:三月!B2,'a b:c d'!C3,X!A1:B2)");
        assert_eq!(found[0].sheet, Named::Run("一月".into(), "三月".into()));
        assert_eq!(found[1].sheet, Named::Run("a b".into(), "c d".into()));
        assert_eq!(found[2].sheet, Named::One("X".into()));
        assert_eq!(found.len(), 3);
    }
}
