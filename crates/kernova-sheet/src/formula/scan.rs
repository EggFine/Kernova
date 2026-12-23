//! Reading formula text as it is being typed, which need not parse yet:
//! the references in it, for outlining them in colours as Excel does, and
//! the function call the text ends inside, for its argument hint.

use crate::cell::{MAX_COLS, MAX_ROWS, parse_column};
use crate::{CellRange, CellRef};
use std::ops::Range;

/// A reference found in formula text: where it is, in bytes, the sheet it
/// names, and the cells it covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundReference {
    pub span: Range<usize>,
    pub sheet: Option<String>,
    pub range: CellRange,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '_' | '.' | '$' | '\\')
        || (!c.is_ascii() && !c.is_whitespace())
}

/// One end of a reference at `at`: `$B$2`, `B2`, a column `$B` or a row
/// `2`, as (row, col), where a column has no row and a row no column; and
/// where it ends.
fn end_at(chars: &[(usize, char)], at: usize) -> Option<(Option<u32>, Option<u32>, usize)> {
    let mut i = at;
    if chars.get(i).is_some_and(|(_, c)| *c == '$') {
        i += 1;
    }
    let letters_from = i;
    while chars.get(i).is_some_and(|(_, c)| c.is_ascii_alphabetic()) {
        i += 1;
    }
    let letters: String = chars[letters_from..i].iter().map(|(_, c)| *c).collect();
    let after_letters = i;
    if chars.get(i).is_some_and(|(_, c)| *c == '$') && !letters.is_empty() {
        i += 1;
    }
    let digits_from = i;
    while chars.get(i).is_some_and(|(_, c)| c.is_ascii_digit()) {
        i += 1;
    }
    let digits: String = chars[digits_from..i].iter().map(|(_, c)| *c).collect();
    let col = if letters.is_empty() {
        None
    } else {
        Some(parse_column(&letters).filter(|col| *col < MAX_COLS)?)
    };
    let row = if digits.is_empty() {
        None
    } else {
        let row: u32 = digits.parse().ok()?;
        if row == 0 || row > MAX_ROWS {
            return None;
        }
        Some(row - 1)
    };
    match (col, row) {
        (None, None) => None,
        // A `$` after the letters belongs to a row.
        (Some(_), None) if i != after_letters => None,
        _ => Some((row, col, i)),
    }
}

/// The reference starting at `at`, if one does: a cell, a range, whole
/// columns or whole rows, with where it ends.
fn area_at(chars: &[(usize, char)], at: usize) -> Option<(CellRange, usize)> {
    let (row, col, end) = end_at(chars, at)?;
    let colon = chars.get(end).is_some_and(|(_, c)| *c == ':');
    let second = colon.then(|| end_at(chars, end + 1)).flatten();
    let bounded = |end: usize| {
        chars
            .get(end)
            .is_none_or(|(_, c)| !is_word(*c) && *c != '(' && *c != '!')
    };
    match (row, col, second) {
        (Some(r), Some(c), Some((Some(r2), Some(c2), far))) if bounded(far) => Some((
            CellRange::new(CellRef::new(r, c), CellRef::new(r2, c2)),
            far,
        )),
        (Some(r), Some(c), _) if bounded(end) => Some((CellRange::cell(CellRef::new(r, c)), end)),
        (None, Some(c), Some((None, Some(c2), far))) if bounded(far) => Some((
            CellRange::new(CellRef::new(0, c), CellRef::new(MAX_ROWS - 1, c2)),
            far,
        )),
        (Some(r), None, Some((Some(r2), None, far))) if bounded(far) => Some((
            CellRange::new(CellRef::new(r, 0), CellRef::new(r2, MAX_COLS - 1)),
            far,
        )),
        _ => None,
    }
}

/// The references in formula text, in order, as far as they can be read:
/// `B2`, `$B$2:D5`, `A:C`, `3:4`, `汇总!B1`, `'销售 明细'!A1`. Text in
/// quotes holds none, and names of functions are not references.
pub fn references_in(text: &str) -> Vec<FoundReference> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let byte = |i: usize| chars.get(i).map_or(text.len(), |(at, _)| *at);
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].1;
        if c == '"' {
            i += 1;
            while i < chars.len() {
                if chars[i].1 == '"' {
                    if chars.get(i + 1).is_some_and(|(_, c)| *c == '"') {
                        i += 2;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        let start = i;
        // A sheet in quotes: 'name'!
        let mut sheet = None;
        let mut area_from = i;
        if c == '\'' {
            let mut name = String::new();
            let mut j = i + 1;
            let mut closed = false;
            while j < chars.len() {
                match chars[j].1 {
                    '\'' if chars.get(j + 1).is_some_and(|(_, c)| *c == '\'') => {
                        name.push('\'');
                        j += 2;
                    }
                    '\'' => {
                        closed = true;
                        j += 1;
                        break;
                    }
                    other => {
                        name.push(other);
                        j += 1;
                    }
                }
            }
            if !(closed && chars.get(j).is_some_and(|(_, c)| *c == '!')) {
                i = j.max(i + 1);
                continue;
            }
            sheet = Some(name);
            area_from = j + 1;
        } else if is_word(c) || c.is_ascii_digit() {
            if i > 0 && is_word(chars[i - 1].1) {
                i += 1;
                continue;
            }
            let mut j = i;
            while j < chars.len() && is_word(chars[j].1) {
                j += 1;
            }
            if chars.get(j).is_some_and(|(_, c)| *c == '!') {
                sheet = Some(chars[i..j].iter().map(|(_, c)| *c).collect());
                area_from = j + 1;
            }
        } else {
            i += 1;
            continue;
        }
        match area_at(&chars, area_from) {
            Some((range, end)) => {
                found.push(FoundReference {
                    span: byte(start)..byte(end),
                    sheet,
                    range,
                });
                i = end;
            }
            None => {
                // Past the word, which is no reference.
                let mut j = area_from.max(i + 1);
                while j < chars.len() && is_word(chars[j].1) {
                    j += 1;
                }
                i = j;
            }
        }
    }
    found
}

/// A call of a function in formula text, finished or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallAt {
    /// The function's name in upper case, as [`function_help`] knows it.
    ///
    /// [`function_help`]: super::function_help
    pub name: String,
    /// The whole of it, in bytes: from its name to past its `)`, or to the
    /// end of the text.
    pub span: Range<usize>,
    /// Where its arguments are, spaces round them included; none for `()`.
    pub args: Vec<Range<usize>>,
    /// Which of them the caret is in, from 0.
    pub at: usize,
}

/// A `(` that is open: a function's, or one round part of a formula.
struct Open {
    name: Option<(usize, String)>,
    paren: usize,
    args: Vec<Range<usize>>,
    /// Where the argument it is at starts.
    from: usize,
}

impl Open {
    /// The call, ending at `end` and with what is past its `)` from `after`.
    fn close(mut self, text: &str, end: usize, after: usize, caret: usize) -> Option<CallAt> {
        let (start, name) = self.name?;
        self.args.push(self.from..end);
        let at = self.args.iter().filter(|arg| arg.end < caret).count();
        let at = at.min(self.args.len() - 1);
        if self.args.len() == 1 && text[self.args[0].clone()].trim().is_empty() {
            self.args.clear();
        }
        Some(CallAt {
            name,
            span: start..after,
            args: self.args,
            at,
        })
    }
}

/// The innermost call of a function whose arguments the caret is among, as
/// typing leaves it; `caret` is in bytes.
pub fn call_around(text: &str, caret: usize) -> Option<CallAt> {
    let bytes = text.as_bytes();
    let mut open: Vec<Open> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            // Text, and a sheet's name: a quote in it stands twice.
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == quote {
                        if bytes.get(i + 1) != Some(&quote) {
                            break;
                        }
                        i += 1;
                    }
                    i += 1;
                }
            }
            // The commas of an array and of a table's columns are its own.
            b'{' => i = past(bytes, i, b'{', b'}'),
            b'[' => i = past(bytes, i, b'[', b']'),
            b'(' => open.push(Open {
                name: name_before(text, i),
                paren: i,
                args: Vec::new(),
                from: i + 1,
            }),
            b')' => {
                if let Some(call) = open.pop()
                    && call.paren < caret
                    && caret <= i
                    && let Some(call) = call.close(text, i, i + 1, caret)
                {
                    return Some(call);
                }
            }
            b',' => {
                if let Some(call) = open.last_mut() {
                    call.args.push(call.from..i);
                    call.from = i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let end = text.len();
    open.into_iter()
        .rev()
        .filter(|call| call.paren < caret)
        .find_map(|call| call.close(text, end, end, caret))
}

/// The last place of what opens at `from`: its closing bracket, or the end.
fn past(bytes: &[u8], from: usize, opening: u8, closing: u8) -> usize {
    let mut depth = 0;
    let mut text = false;
    for (i, byte) in bytes.iter().enumerate().skip(from) {
        if *byte == b'"' {
            text = !text;
        } else if !text && *byte == opening {
            depth += 1;
        } else if !text && *byte == closing {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
    }
    bytes.len()
}

/// The function's name right before the `(` at `paren`, with where it
/// starts; `None` if the bracket is only one round part of a formula.
fn name_before(text: &str, paren: usize) -> Option<(usize, String)> {
    let start = text[..paren]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()?
        .0;
    let upper = text[start..paren].to_uppercase();
    let name = ["_XLFN._XLWS.", "_XLFN.", "_XLWS."]
        .iter()
        .find_map(|prefix| upper.strip_prefix(prefix).map(str::to_owned))
        .unwrap_or(upper);
    Some((start, name))
}

/// The function call that `text` ends inside, as typing leaves it: its
/// name in upper case and which of its arguments is being typed, from 0.
pub fn call_at_end(text: &str) -> Option<(String, usize)> {
    call_around(text, text.len()).map(|call| (call.name, call.at))
}

/// Just inside the first call of a function in a formula, a place for
/// [`call_around`].
pub fn first_call(text: &str) -> Option<usize> {
    text.match_indices('(')
        .map(|(paren, _)| paren)
        .find(|paren| name_before(text, *paren).is_some() && !in_text(&text[..*paren]))
        .map(|paren| paren + 1)
}

/// Whether text in quotes goes on past the end.
fn in_text(before: &str) -> bool {
    before.matches('"').count() % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(text: &str) -> Vec<(&str, Option<String>, String)> {
        references_in(text)
            .into_iter()
            .map(|found| {
                (
                    &text[found.span.clone()],
                    found.sheet,
                    format!("{}:{}", found.range.start, found.range.end),
                )
            })
            .collect()
    }

    #[test]
    fn finds_cells_ranges_lines_and_sheets_while_typing() {
        assert_eq!(
            spans("=SUM(B2:D2)+$A$1*汇总!B1"),
            [
                ("B2:D2", None, "B2:D2".into()),
                ("$A$1", None, "A1:A1".into()),
                ("汇总!B1", Some("汇总".into()), "B1:B1".into()),
            ]
        );
        // Unfinished, as typed so far.
        assert_eq!(spans("=SUM(B2:"), [("B2", None, "B2:B2".into())]);
        assert_eq!(
            spans("='销售 明细'!A1+A:B+3:4"),
            [
                ("'销售 明细'!A1", Some("销售 明细".into()), "A1:A1".into()),
                ("A:B", None, "A1:B1048576".into()),
                ("3:4", None, "A3:XFD4".into()),
            ]
        );
    }

    #[test]
    fn leaves_out_text_functions_and_names() {
        assert!(spans("=\"B2\"&LOG10(100)").is_empty());
        assert!(spans("=AB2C+增长率").is_empty());
        assert_eq!(spans("=B2&\"x\"\"y\"&C3").len(), 2);
    }

    #[test]
    fn finds_the_call_being_typed_and_its_argument() {
        assert_eq!(call_at_end("=SUM("), Some(("SUM".into(), 0)));
        assert_eq!(call_at_end("=IF(A1>0,"), Some(("IF".into(), 1)));
        assert_eq!(
            call_at_end("=IF(SUM(A1,B1),\"a,b\","),
            Some(("IF".into(), 2))
        );
        assert_eq!(call_at_end("=ROUND((A1+B1)*2"), Some(("ROUND".into(), 0)));
        assert_eq!(call_at_end("=SUM(A1)"), None);
        assert_eq!(call_at_end("=SUM({1,2;3,4},"), Some(("SUM".into(), 1)));
        assert_eq!(
            call_at_end("=SUM('一,(月'!A1,表1[[a],[b]],"),
            Some(("SUM".into(), 2))
        );
        assert_eq!(call_at_end("=_xlfn.IFS("), Some(("IFS".into(), 0)));
    }

    /// `|` is where the caret is.
    fn around(marked: &str) -> Option<(String, String, Vec<String>, usize)> {
        let caret = marked.find('|').unwrap();
        let text = marked.replacen('|', "", 1);
        let call = call_around(&text, caret)?;
        let args = call.args.iter().map(|arg| text[arg.clone()].to_owned());
        Some((
            call.name,
            text[call.span.clone()].to_owned(),
            args.collect(),
            call.at,
        ))
    }

    #[test]
    fn finds_the_call_the_caret_is_in() {
        let call = |name: &str, text: &str, args: &[&str], at: usize| {
            let args = args.iter().map(|arg| (*arg).to_owned()).collect();
            Some((name.to_owned(), text.to_owned(), args, at))
        };
        assert_eq!(
            around("=1+IF(A1>0, |\"a,b\",C3)*2"),
            call("IF", "IF(A1>0, \"a,b\",C3)", &["A1>0", " \"a,b\"", "C3"], 1)
        );
        assert_eq!(
            around("=IF(SUM(A1,B|1),2,3)"),
            call("SUM", "SUM(A1,B1)", &["A1", "B1"], 1)
        );
        assert_eq!(
            around("=IF(SUM(A1,B1)|,2,3)"),
            call("IF", "IF(SUM(A1,B1),2,3)", &["SUM(A1,B1)", "2", "3"], 0)
        );
        assert_eq!(around("=TODAY(|)"), call("TODAY", "TODAY()", &[], 0));
        assert_eq!(around("=SUM(A1,|"), call("SUM", "SUM(A1,", &["A1", ""], 1));
        assert_eq!(around("=S|UM(A1)"), None);
        assert_eq!(around("=SUM(A1)|"), None);
        assert_eq!(around("=(A1+|B1)"), None);
        assert_eq!(first_call("=\"(a(\"&(1+SUM(2))"), Some(14));
        assert_eq!(first_call("=(1+2)*3"), None);
    }
}
