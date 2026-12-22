//! Formulas the workbook does not hold, following its cells.

use super::ast::{Area, needs_quotes, write_sheet};
use super::refs::{offset_area, write_run};
use super::tokens::{Named, references};
use crate::trail::Followed;
use crate::{CellRange, CellRef, Change, SheetId};

/// The text of a formula in a file (in a chart, a conditional format, a
/// name), its references bound to the sheets they name, so that they can
/// follow the cells through [`Change`]s and the sheets through new names.
///
/// Everything that is not a reference to one of the workbook's sheets is
/// kept as it was written, and so is a reference nothing has changed.
#[derive(Clone, Debug)]
pub struct Template {
    pieces: Vec<Piece>,
}

#[derive(Clone, Debug)]
enum Piece {
    Text(String),
    Ref {
        /// How it was written, and how it would be written for the same
        /// cells and names.
        was: (String, String),
        sheets: Sheets,
        /// `None` once the cells have gone.
        area: Option<Area>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sheets {
    Own,
    One(SheetId),
    Run(SheetId, SheetId),
}

impl Template {
    /// Reads a formula. `sheet` gives the sheet with a name; references to
    /// names it does not know are left alone for good.
    pub fn read(text: &str, sheet: impl Fn(&str) -> Option<SheetId>) -> Template {
        let mut pieces = Vec::new();
        let mut from = 0;
        for found in references(text) {
            let sheets = match &found.sheet {
                Named::Own => Some((Sheets::Own, Vec::new())),
                Named::One(name) => sheet(name).map(|id| (Sheets::One(id), vec![(id, name)])),
                Named::Run(a, b) => sheet(a)
                    .zip(sheet(b))
                    .map(|(first, last)| (Sheets::Run(first, last), vec![(first, a), (last, b)])),
            };
            let Some((sheets, names)) = sheets else {
                continue;
            };
            pieces.push(Piece::Text(text[from..found.span.start].to_owned()));
            let written = write(sheets, Some(found.area), &|id| {
                let (_, name) = names.iter().find(|(known, _)| *known == id)?;
                Some((*name).clone())
            });
            pieces.push(Piece::Ref {
                was: (text[found.span.clone()].to_owned(), written),
                sheets,
                area: Some(found.area),
            });
            from = found.span.end;
        }
        pieces.push(Piece::Text(text[from..].to_owned()));
        Template { pieces }
    }

    /// Follows an edit. The formula was on sheet `was`, where its
    /// references that name no sheet point, and is on `now` after it; the
    /// two differ only for a formula that went with a cut.
    pub fn follow(&mut self, change: &Change, was: SheetId, now: SheetId) {
        for piece in &mut self.pieces {
            let Piece::Ref { sheets, area, .. } = piece else {
                continue;
            };
            let Some(old) = *area else {
                continue;
            };
            let target = match *sheets {
                Sheets::Own => was,
                Sheets::One(id) => id,
                // The same cells of every sheet: they stay, as in Excel.
                Sheets::Run(..) => continue,
            };
            let target = match change.area(target, old) {
                Followed::Same => target,
                Followed::Moved(sheet, new) => {
                    *area = Some(new);
                    // One that names its sheet goes on naming it.
                    if *sheets != Sheets::Own {
                        *sheets = Sheets::One(sheet);
                    }
                    sheet
                }
                Followed::Gone => {
                    *area = None;
                    continue;
                }
            };
            if *sheets == Sheets::Own && target != now {
                *sheets = Sheets::One(target);
            }
        }
    }

    /// Moves the relative references as copying the formula `rows` down
    /// and `cols` right does.
    pub fn offset(&mut self, rows: i64, cols: i64) {
        if rows == 0 && cols == 0 {
            return;
        }
        for piece in &mut self.pieces {
            if let Piece::Ref { area, .. } = piece {
                *area = area.and_then(|area| offset_area(area, rows, cols));
            }
        }
    }

    /// Whether the formula refers to cells of the workbook at all.
    pub fn has_references(&self) -> bool {
        self.pieces
            .iter()
            .any(|piece| matches!(piece, Piece::Ref { .. }))
    }

    /// The cells the formula refers to, in order: the sheet, `own` where
    /// it names none, and the range. Runs of sheets are left out.
    pub fn ranges(&self, own: SheetId) -> Vec<(SheetId, CellRange)> {
        self.pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Ref {
                    sheets,
                    area: Some(area),
                    ..
                } => {
                    let sheet = match *sheets {
                        Sheets::Own => own,
                        Sheets::One(id) => id,
                        Sheets::Run(..) => return None,
                    };
                    let (r0, c0, r1, c1) = area.bounds();
                    Some((
                        sheet,
                        CellRange::new(CellRef::new(r0, c0), CellRef::new(r1, c1)),
                    ))
                }
                _ => None,
            })
            .collect()
    }

    /// Whether the formula is nothing but references, separated by commas
    /// and in parentheses at most, as the data of a chart is.
    pub fn is_plain(&self) -> bool {
        self.has_references()
            && self.pieces.iter().all(|piece| match piece {
                Piece::Text(text) => text
                    .chars()
                    .all(|c| matches!(c, '(' | ')' | ',') || c.is_whitespace()),
                Piece::Ref { sheets, area, .. } => {
                    area.is_some() && !matches!(sheets, Sheets::Run(..))
                }
            })
    }

    /// The formula's text, with the name `sheet` gives for each sheet it
    /// names. References to cells or sheets that have gone are `#REF!`.
    pub fn write(&self, sheet: impl Fn(SheetId) -> Option<String>) -> String {
        let mut out = String::new();
        for piece in &self.pieces {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Ref { was, sheets, area } => {
                    let now = write(*sheets, *area, &sheet);
                    out.push_str(if now == was.1 { &was.0 } else { &now });
                }
            }
        }
        out
    }
}

fn write(sheets: Sheets, area: Option<Area>, name: &dyn Fn(SheetId) -> Option<String>) -> String {
    let lost = || "#REF!".to_owned();
    let Some(area) = area else {
        return lost();
    };
    let mut out = String::new();
    match sheets {
        Sheets::Own => area.write(&mut out),
        Sheets::One(id) => {
            let Some(name) = name(id) else {
                return lost();
            };
            // As Excel writes it, which quotes fewer names than Kernova's
            // formula bar does.
            if needs_quotes(&name) && !is_bare(&name) {
                write_sheet(&mut out, &name);
            } else {
                out.push_str(&name);
                out.push('!');
            }
            area.write(&mut out);
        }
        Sheets::Run(first, last) => {
            let (Some(first), Some(last)) = (name(first), name(last)) else {
                return lost();
            };
            write_run(&mut out, &first, &last, area);
        }
    }
    out
}

/// Whether Excel writes a sheet's name without quotes though it is not all
/// ASCII, such as `销售`.
fn is_bare(name: &str) -> bool {
    !name.is_ascii()
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: SheetId = SheetId(1);
    const B: SheetId = SheetId(2);

    fn read(text: &str) -> Template {
        Template::read(text, |name| match name {
            "Sheet1" => Some(A),
            "销售" => Some(B),
            _ => None,
        })
    }

    fn name(id: SheetId) -> Option<String> {
        match id {
            A => Some("总 表".into()),
            B => Some("销售".into()),
            _ => None,
        }
    }

    #[test]
    fn keeps_what_it_does_not_change() {
        for text in [
            "'销售'!$b$2:$B$5",
            "Tax[[#This Row],[A1]]+别的!A1+[1]Sheet1!A1",
            "  SUM( A1 , a2 )",
        ] {
            assert_eq!(read(text).write(name), text);
        }
        assert_eq!(read("Sheet1!A1*2").write(name), "'总 表'!A1*2");
        assert_eq!(read("销售!A1").write(|_| None), "#REF!");
    }

    #[test]
    fn follows_rows_and_cuts() {
        let insert = Change::Shift {
            sheet: B,
            rows: true,
            at: 2,
            count: 1,
        };
        let mut formula = read("SUM(销售!$B$2:$B$5)+B4");
        formula.follow(&insert, A, A);
        assert_eq!(formula.write(name), "SUM(销售!$B$2:$B$6)+B4");
        formula.follow(&insert, B, B);
        assert_eq!(formula.write(name), "SUM(销售!$B$2:$B$7)+B5");
        let cut = Change::Move {
            from: A,
            range: "A1:A3".parse().unwrap(),
            to: B,
            at: CellRef::new(0, 4),
        };
        let mut formula = read("A2>B2");
        formula.follow(&cut, A, B);
        assert_eq!(formula.write(name), "E2>'总 表'!B2");
        let mut formula = read("A2>B2");
        formula.follow(&cut, A, A);
        assert_eq!(formula.write(name), "销售!E2>B2");
    }

    #[test]
    fn moves_relative_references_with_a_copy() {
        let mut formula = read("$A1>B$1+C3");
        formula.offset(2, 1);
        assert_eq!(formula.write(name), "$A3>C$1+D5");
        formula.offset(-3, 0);
        assert_eq!(formula.write(name), "#REF!>C$1+D2");
    }
}
