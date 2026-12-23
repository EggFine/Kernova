//! A look at a file before it takes the place of the one it was made from:
//! does it hold together, and does it say what the workbook says?

use crate::import::{Read, import};
use crate::{Fault, XlsxError};
use kernova_ooxml::edit::new_faults;
use kernova_sheet::{CellContent, CellRef, Sheet, SheetId, Value, Workbook};
use std::collections::{BTreeSet, HashMap};

/// How a cell read back compares with what it was to say.
#[derive(PartialEq, Eq)]
enum Compared {
    Same,
    /// The same formula gives something else.
    OtherValue,
    Other,
}

fn compare(now: &CellContent, read: &CellContent) -> Compared {
    let same = |same: bool, other: Compared| if same { Compared::Same } else { other };
    match (now, read) {
        (
            CellContent::Formula { text, cached, .. },
            CellContent::Formula {
                text: read,
                cached: value,
                ..
            },
        ) => {
            // One about the columns of a table follows their names, which
            // the workbook learns only from the file.
            if text == read || text.contains('[') {
                same(same_value(cached, value), Compared::OtherValue)
            } else {
                Compared::Other
            }
        }
        (CellContent::Value(a), CellContent::Value(b)) => same(same_value(a, b), Compared::Other),
        _ => Compared::Other,
    }
}

fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            a == b || (a - b).abs() <= a.abs().max(b.abs()) * 1e-12
        }
        // XML has no way to write some characters.
        (Value::Text(a), Value::Text(b)) => {
            a == b
                || a.chars()
                    .filter(|c| !c.is_control())
                    .eq(b.chars().filter(|c| !c.is_control()))
        }
        _ => a == b,
    }
}

fn cells(sheet: &Sheet) -> impl Iterator<Item = (CellRef, &CellContent)> {
    sheet
        .cells()
        .map(|(at, cell)| (at, &cell.content))
        .filter(|(_, content)| **content != CellContent::default())
}

/// What was found of a sheet whose cells hold together.
struct Looked {
    /// The first cell that says something else in the file.
    different: Option<CellRef>,
    /// The formulas that are the same and give something else.
    other_values: Vec<CellRef>,
}

/// Compares the cells of a sheet with those of the file.
fn look(
    (now, on): (&Workbook, &Sheet),
    (read, back): (&Workbook, &Sheet),
    is_heading: impl Fn(CellRef) -> bool,
) -> Looked {
    let mut other_values = Vec::new();
    let mut a = cells(on).filter(|(at, _)| !is_heading(*at));
    let mut b = cells(back).filter(|(at, _)| !is_heading(*at));
    let different = loop {
        let (a, b) = (a.next(), b.next());
        if let (Some((at, a)), Some((at2, b))) = (a, b)
            && at == at2
        {
            match compare(a, b) {
                Compared::Same => continue,
                Compared::OtherValue => {
                    other_values.push(at);
                    continue;
                }
                // Written otherwise it can still be the same to a file: `@`
                // before a formula that gives one value anyway.
                Compared::Other
                    if a.is_formula()
                        && now.file_formula(on.id(), at) == read.file_formula(back.id(), at) =>
                {
                    continue;
                }
                Compared::Other => {}
            }
        }
        let place = |cell: Option<(CellRef, &CellContent)>| cell.map(|(at, _)| at);
        break place(a).into_iter().chain(place(b)).min();
    };
    if different.is_none() && !now.spills_alike(on.id(), read, back.id()) {
        other_values.extend(now.spilled_otherwise(on.id(), read, back.id()));
        other_values.sort_unstable();
        other_values.dedup();
    }
    Looked {
        different,
        other_values,
    }
}

/// A file that says what the workbook does, as it was read.
pub(super) struct Checked {
    pub read: Read,
    /// The formulas that give something else there, though they should not:
    /// see [`Exported::unsettled`](crate::Exported::unsettled).
    pub unsettled: Vec<(SheetId, CellRef)>,
}

/// Reads the file that was made for `now` from `source`, and gives what it
/// says. `headings` are the cells that a table has a say in.
pub(super) fn check(
    source: &[u8],
    bytes: &[u8],
    now: &Workbook,
    headings: &HashMap<(SheetId, CellRef), String>,
) -> Result<Checked, XlsxError> {
    let fault = |detail: String| {
        Err(XlsxError::Check(Fault {
            sheet: None,
            cell: None,
            detail,
        }))
    };
    if let Some(found) = new_faults(source, bytes)?.first() {
        return fault(found.clone());
    }
    let made = match import(bytes) {
        Ok(read) => read,
        Err(error) => return fault(error.to_string()),
    };
    let read = &made.workbook;
    let names = |book: &Workbook| -> Vec<(String, bool)> {
        book.sheets()
            .iter()
            .map(|sheet| (sheet.name().to_owned(), sheet.hidden()))
            .collect()
    };
    if names(now) != names(read) {
        return fault(format!("{:?} != {:?}", names(now), names(read)));
    }
    let mut unsettled = Vec::new();
    for (sheet, back) in now.sheets().iter().zip(read.sheets()) {
        let fault = |cell: Option<CellRef>, what: &str| {
            Err(XlsxError::Check(Fault {
                sheet: Some(sheet.name().to_owned()),
                cell,
                detail: match cell {
                    Some(cell) => format!("{}!{cell}: {what}", sheet.name()),
                    None => format!("{}: {what}", sheet.name()),
                },
            }))
        };
        // What a table's headings say is the table's.
        let is_heading = |at: CellRef| headings.contains_key(&(sheet.id(), at));
        // The cells that array formulas entered with Ctrl+Shift+Enter fill.
        let filled = |book: &Workbook, sheet: &Sheet| -> BTreeSet<(CellRef, CellRef)> {
            let arrays = sheet.cells().filter(|(_, cell)| cell.fills().is_some());
            let arrays = arrays.filter(|(at, _)| !is_heading(*at));
            let arrays = arrays.filter_map(|(at, _)| book.file_formula(sheet.id(), at)?.array);
            let arrays = arrays.filter(|array| !array.dynamic);
            arrays
                .map(|array| (array.range.start, array.range.end))
                .collect()
        };
        let (ours, theirs) = (filled(now, sheet), filled(read, back));
        if let Some((at, _)) = ours.symmetric_difference(&theirs).next() {
            return fault(Some(*at), "array");
        }
        let looked = look((now, sheet), (read, back), is_heading);
        if let Some(at) = looked.different {
            return fault(Some(at), "cell");
        }
        unsettled.extend(looked.other_values.into_iter().map(|at| (sheet.id(), at)));
        let merges = |sheet: &Sheet| -> BTreeSet<(CellRef, CellRef)> {
            let merges = sheet.props().merges.iter();
            merges.map(|range| (range.start, range.end)).collect()
        };
        let (ours, theirs) = (merges(sheet), merges(back));
        if let Some((at, _)) = ours.symmetric_difference(&theirs).next() {
            return fault(Some(*at), "mergeCells");
        }
    }
    // What a formula gives is no reason not to save: the file has the
    // formula, and Excel is asked to calculate it. The time of day is
    // another one now, a circle goes on from where it was, and by hand
    // nothing is calculated that waits.
    if !unsettled.is_empty() {
        let wavering = now.wavering();
        unsettled.retain(|place| !wavering.contains(place));
        if now.is_stale() {
            unsettled.clear();
        }
        if let Some((sheet, at)) = unsettled.first() {
            let name = now.sheet(*sheet).map_or("", |sheet| sheet.name());
            log::warn!(
                "{} formulas give something else in the file saved, the first in {name}!{at}",
                unsettled.len()
            );
        }
    }
    Ok(Checked {
        read: made,
        unsettled,
    })
}
