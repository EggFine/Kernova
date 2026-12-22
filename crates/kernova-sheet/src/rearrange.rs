//! Moving cells about, and what that does to formulas.
//!
//! Rows put in or taken out, a sort, a cut and paste: each is one
//! [`Change`], recorded as it is and not by the cells it moves, so putting
//! a row into a sheet of a million cells takes a few bytes to undo. To be
//! turned back exactly it must take nothing away, so whatever it would is
//! taken away first, in steps of their own: the cells of the rows that go,
//! and in each formula what the change would lose.
//!
//! [`Follow`] says what a formula is after a change and what it must be
//! before it for nothing to be lost. Putting rows in, taking them out and
//! renaming a sheet all go through it, and so do the changes people make at
//! the same time.
//!
//! A sort is different: references elsewhere stay where they are, and the
//! formulas that move point as far from their row as they did, as if they
//! were copied there. What each becomes is written down with the sort.

use crate::formula::refs::write_run;
use crate::formula::tokens::{Found, Named, references};
use crate::formula::{Area, ast};
use crate::trail::{Change, Followed, MoveId};
use crate::{CellRef, SheetId, same_sheet_name};
use std::borrow::Cow;

/// Cells moved, with what formulas call the sheets they are on.
#[derive(Clone, Debug, PartialEq)]
pub struct Rearrange {
    pub change: Change,
    /// The name of the sheet the change is on, and of the one a cut goes
    /// to: the same but for a cut to another sheet.
    pub from: String,
    pub to: String,
    /// For a sort, the formulas that change as they move.
    pub reworded: Vec<Reworded>,
    pub(crate) id: MoveId,
}

/// A formula a sort changes: where it was, and its text there and where it
/// went.
#[derive(Clone, Debug, PartialEq)]
pub struct Reworded {
    pub at: CellRef,
    pub old: String,
    pub new: String,
}

impl Rearrange {
    pub(crate) fn new(change: Change, from: &str, to: &str) -> Self {
        Rearrange {
            change,
            from: from.to_owned(),
            to: to.to_owned(),
            reworded: Vec::new(),
            id: MoveId::new(),
        }
    }

    pub fn inverted(&self) -> Self {
        let sheet = self.change.sheets().0;
        let reworded = self.reworded.iter().map(|formula| Reworded {
            at: (self.change.cell(sheet, formula.at)).map_or(formula.at, |(_, at)| at),
            old: formula.new.clone(),
            new: formula.old.clone(),
        });
        let mut reworded: Vec<Reworded> = reworded.collect();
        reworded.sort_by_key(|formula| formula.at);
        Rearrange {
            change: self.change.inverted(),
            from: self.to.clone(),
            to: self.from.clone(),
            reworded,
            id: self.id,
        }
    }
}

/// What formulas follow.
#[derive(Clone, Debug)]
pub(crate) enum Follow<'a> {
    Cells {
        change: Cow<'a, Change>,
        from: &'a str,
        to: &'a str,
    },
    /// A sheet with another name.
    Name { old: &'a str, new: &'a str },
    /// A sheet that is no longer there.
    Gone { name: &'a str },
}

/// A formula next to a change. What is `None` is as the formula was.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Traced {
    /// What it must be before the change for nothing to be lost by it.
    pub before: Option<String>,
    pub after: Option<String>,
    /// Whether something is lost, and it is not only written otherwise.
    pub lossy: bool,
}

type Pointed = (Named, Area);

fn same(a: &str, b: &str) -> bool {
    a == b || same_sheet_name(a, b)
}

fn write(out: &mut String, sheet: &Named, area: Area) {
    match sheet {
        Named::Own => {}
        Named::One(name) => ast::write_sheet(out, name),
        Named::Run(a, b) => return write_run(out, a, b, area),
    }
    area.write(out);
}

impl<'a> Follow<'a> {
    pub fn of(rearranged: &'a Rearrange) -> Self {
        Follow::Cells {
            change: Cow::Borrowed(&rearranged.change),
            from: &rearranged.from,
            to: &rearranged.to,
        }
    }

    /// The way back.
    fn back(&self) -> Option<Follow<'a>> {
        Some(match self {
            Follow::Cells { change, from, to } => Follow::Cells {
                change: Cow::Owned(change.inverted()),
                from: to,
                to: from,
            },
            Follow::Name { old, new } => Follow::Name { old: new, new: old },
            Follow::Gone { .. } => return None,
        })
    }

    /// What a reference is afterwards, in a formula that was on the sheet
    /// `was` and is on `now`; `None` once its cells have gone.
    fn pointed(
        &self,
        sheet: &Named,
        area: Area,
        was: Option<SheetId>,
        now: Option<SheetId>,
    ) -> Option<Pointed> {
        let unchanged = || Some((sheet.clone(), area));
        match self {
            Follow::Cells { change, from, to } => {
                let ids = change.sheets();
                let target = match sheet {
                    Named::Own => was,
                    Named::One(name) if same(name, from) => Some(ids.0),
                    Named::One(name) if same(name, to) => Some(ids.1),
                    // The same cells of a run of sheets stay, as in Excel.
                    Named::One(_) | Named::Run(..) => return unchanged(),
                };
                let Some(target) = target else {
                    return unchanged();
                };
                let (at, area) = match change.area(target, area) {
                    Followed::Same => (target, area),
                    Followed::Moved(at, area) => (at, area),
                    Followed::Gone => return None,
                };
                let called = || Named::One(if at == ids.1 { to } else { from }.to_string());
                let named = match sheet {
                    Named::Own if Some(at) == now => Named::Own,
                    Named::Own => called(),
                    // One that names its sheet goes on naming it.
                    _ if at == target => sheet.clone(),
                    _ => called(),
                };
                Some((named, area))
            }
            Follow::Name { old, new } => {
                let renamed = |name: &String| {
                    if same(name, old) {
                        new.to_string()
                    } else {
                        name.clone()
                    }
                };
                let sheet = match sheet {
                    Named::Own => Named::Own,
                    Named::One(name) => Named::One(renamed(name)),
                    Named::Run(a, b) => Named::Run(renamed(a), renamed(b)),
                };
                Some((sheet, area))
            }
            Follow::Gone { name: gone } => match sheet {
                Named::One(name) if same(name, gone) => None,
                Named::Run(a, b) if same(a, gone) || same(b, gone) => None,
                _ => unchanged(),
            },
        }
    }

    /// Whether a formula cannot have anything to follow, told at a glance.
    fn is_apart(&self, text: &str, was: Option<SheetId>, now: Option<SheetId>) -> bool {
        let own = match self {
            Follow::Cells { change, .. } => {
                if matches!(**change, Change::Sort { .. }) {
                    return true;
                }
                let ids = change.sheets();
                was != now || was == Some(ids.0) || was == Some(ids.1)
            }
            _ => false,
        };
        !own && !text.contains('!')
    }

    /// What a formula is before and after, on the sheet `was` and then on
    /// `now`: `None` for one a name stands for, which has no sheet.
    pub fn trace(&self, text: &str, was: Option<SheetId>, now: Option<SheetId>) -> Traced {
        if self.is_apart(text, was, now) {
            return Traced::default();
        }
        let back = self.back();
        let mut traced = Traced::default();
        let (mut before, mut after) = (String::new(), String::new());
        let (mut told_before, mut told_after) = (0, 0);
        let mut written = String::new();
        for Found { span, sheet, area } in references(text) {
            let raw = &text[span.clone()];
            let found_area = area;
            let next = self.pointed(&sheet, area, was, now);
            let changed = next.as_ref() != Some(&(sheet.clone(), area));
            let mut first = None;
            match &next {
                None => {
                    first = Some("#REF!");
                    traced.lossy = true;
                }
                Some((sheet, area)) => {
                    // Back from there it must be what it was, to the letter.
                    let returned = (back.as_ref())
                        .and_then(|back| back.pointed(sheet, *area, now, was))
                        .unwrap_or((sheet.clone(), *area));
                    if returned.1 != found_area {
                        traced.lossy = true;
                    }
                    if changed || returned != (sheet.clone(), *area) {
                        written.clear();
                        write(&mut written, &returned.0, returned.1);
                        first = (written != raw).then_some(written.as_str());
                    }
                }
            }
            if let Some(first) = first {
                before.push_str(&text[told_before..span.start]);
                before.push_str(first);
                told_before = span.end;
            }
            if changed {
                after.reserve(text.len() + 8);
                after.push_str(&text[told_after..span.start]);
                match &next {
                    Some((sheet, area)) => write(&mut after, sheet, *area),
                    None => after.push_str("#REF!"),
                }
                told_after = span.end;
            }
        }
        if told_before > 0 {
            before.push_str(&text[told_before..]);
            traced.before = Some(before);
        }
        if told_after > 0 {
            after.push_str(&text[told_after..]);
            traced.after = Some(after);
        }
        traced
    }

    /// What a formula is afterwards, if anything else.
    pub fn after(&self, text: &str, was: Option<SheetId>, now: Option<SheetId>) -> Option<String> {
        if self.is_apart(text, was, now) {
            return None;
        }
        let mut after = String::new();
        let mut told = 0;
        for Found { span, sheet, area } in references(text) {
            let next = self.pointed(&sheet, area, was, now);
            if next.as_ref() == Some(&(sheet, area)) {
                continue;
            }
            after.reserve(text.len() + 8);
            after.push_str(&text[told..span.start]);
            match &next {
                Some((sheet, area)) => write(&mut after, sheet, *area),
                None => after.push_str("#REF!"),
            }
            told = span.end;
        }
        (told > 0).then(|| after + &text[told..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CellRange;

    const A: SheetId = SheetId(1);
    const B: SheetId = SheetId(2);

    fn rows(at: u32, count: i64) -> Rearrange {
        let change = Change::Shift {
            sheet: A,
            rows: true,
            at,
            count,
        };
        Rearrange::new(change, "Data", "Data")
    }

    fn cut(range: &str, to: SheetId, at: &str) -> Rearrange {
        let change = Change::Move {
            from: A,
            range: range.parse::<CellRange>().unwrap(),
            to,
            at: at.parse().unwrap(),
        };
        Rearrange::new(change, "Data", if to == A { "Data" } else { "Other" })
    }

    /// The formula before and after, on Data.
    fn traced(change: &Rearrange, text: &str) -> (String, String) {
        let traced = Follow::of(change).trace(text, Some(A), Some(A));
        let or = |new: Option<String>| new.unwrap_or(text.to_owned());
        assert_eq!(
            Follow::of(change).after(text, Some(A), Some(A)),
            traced.after
        );
        (or(traced.before), or(traced.after))
    }

    #[test]
    fn what_a_change_would_lose_goes_first() {
        let both = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        // Rows put in: ranges around them grow, and nothing is lost.
        let put = rows(4, 3);
        assert_eq!(
            traced(&put, "SUM(A1:A9)+A5"),
            both("SUM(A1:A9)+A5", "SUM(A1:A12)+A8")
        );
        assert_eq!(traced(&put, "SUM(A1:A4)"), both("SUM(A1:A4)", "SUM(A1:A4)"));
        assert_eq!(
            traced(&put, "sum( a1:$a$9 )"),
            both("sum( A1:$A$9 )", "sum( A1:$A$12 )")
        );
        assert_eq!(
            traced(&put, "SUM(B:B)+B1:B1048576"),
            both("SUM(B:B)+B1:B1048573", "SUM(B:B)+B1:B1048576")
        );
        // Rows taken out: what ends in them is cut short first.
        let out = rows(4, -3);
        assert_eq!(traced(&out, "SUM(A1:A9)"), both("SUM(A1:A9)", "SUM(A1:A6)"));
        assert_eq!(traced(&out, "SUM(A1:A6)"), both("SUM(A1:A4)", "SUM(A1:A4)"));
        assert_eq!(
            traced(&out, "SUM(A6:A9)+A5"),
            both("SUM(A8:A9)+#REF!", "SUM(A5:A6)+#REF!")
        );
        // The first text goes to the second, and back.
        for text in ["SUM(A6:A9)+A5", "A1:A6*Data!C7", "Other!A5"] {
            let (before, after) = traced(&out, text);
            assert_eq!(traced(&out, &before), (before.clone(), after.clone()));
            assert_eq!(traced(&out.inverted(), &after).1, before);
        }
        assert_eq!(traced(&out, "Other!A5"), both("Other!A5", "Other!A5"));
    }

    #[test]
    fn references_go_with_a_cut() {
        let both = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let near = cut("B2:B4", A, "D2");
        assert_eq!(
            traced(&near, "SUM(B2:B3)+B1"),
            both("SUM(B2:B3)+B1", "SUM(D2:D3)+B1")
        );
        assert_eq!(
            traced(&near, "SUM(B1:B4)+D3"),
            both("SUM(B1:B4)+#REF!", "SUM(B1:B4)+#REF!")
        );
        let away = cut("B2:B4", B, "B2");
        assert_eq!(traced(&away, "B2+C2"), both("Data!B2+C2", "Other!B2+C2"));
        // A formula that goes along goes on pointing where it did.
        let gone = Follow::of(&away).trace("B2*C2+Other!A1", Some(A), Some(B));
        assert_eq!(gone.after.as_deref(), Some("B2*Data!C2+Other!A1"));
        assert_eq!(gone.before.as_deref(), Some("B2*Data!C2+Other!A1"));
    }

    #[test]
    fn a_sheet_changes_its_name_or_goes() {
        let name = Follow::Name {
            old: "Data",
            new: "二月",
        };
        let traced = name.trace("Data!A1+'data'!B2+A1+Data:Other!C1", None, None);
        assert_eq!(
            traced.after.as_deref(),
            Some("二月!A1+二月!B2+A1+二月:Other!C1")
        );
        assert_eq!(
            traced.before.as_deref(),
            Some("Data!A1+Data!B2+A1+Data:Other!C1")
        );
        let gone = Follow::Gone { name: "Data" };
        let traced = gone.trace("Data!A1+A1", Some(B), Some(B));
        assert_eq!(traced.after.as_deref(), Some("#REF!+A1"));
        assert_eq!(traced.before, traced.after);
        assert_eq!(gone.trace("Other!A1", None, None), Traced::default());
    }
}
