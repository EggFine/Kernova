//! A look at a file before it takes the place of the one it was made from:
//! does it hold together, and does it say what the workbook says?

use crate::XlsxError;
use crate::import::{Read, import};
use kernova_ooxml::edit::new_faults;
use kernova_sheet::{CellContent, CellRef, Sheet, SheetId, Value, Workbook};
use std::collections::{BTreeSet, HashMap};

/// Whether a cell read back says what it was to say.
fn is_same(now: &CellContent, read: &CellContent) -> bool {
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
            (text == read || text.contains('[')) && same_value(cached, value)
        }
        (CellContent::Value(a), CellContent::Value(b)) => same_value(a, b),
        _ => false,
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

/// The first cell that says something else in the file.
fn different_cell(
    now: &Sheet,
    read: &Sheet,
    headings: &HashMap<(SheetId, CellRef), String>,
) -> Option<CellRef> {
    let known = |at: CellRef| headings.contains_key(&(now.id(), at));
    let mut a = cells(now).filter(|(at, _)| !known(*at));
    let mut b = cells(read).filter(|(at, _)| !known(*at));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return None,
            (Some((at, now)), Some((at2, read))) if at == at2 && is_same(now, read) => {}
            (a, b) => {
                let place = |cell: Option<(CellRef, &CellContent)>| cell.map(|(at, _)| at);
                return place(a).into_iter().chain(place(b)).min();
            }
        }
    }
}

/// Reads the file that was made for `now` from `source`, and gives what it
/// says. `headings` are the cells that a table has a say in.
pub(super) fn check(
    source: &[u8],
    bytes: &[u8],
    now: &Workbook,
    headings: &HashMap<(SheetId, CellRef), String>,
) -> Result<Read, XlsxError> {
    let fault = |message: String| Err(XlsxError::Check(message));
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
    for (sheet, back) in now.sheets().iter().zip(read.sheets()) {
        // The cells that array formulas entered with Ctrl+Shift+Enter fill.
        let filled = |book: &Workbook, sheet: &Sheet| -> BTreeSet<CellRef> {
            let arrays = sheet.cells().filter(|(_, cell)| cell.fills().is_some());
            let arrays = arrays.filter_map(|(at, _)| book.file_formula(sheet.id(), at)?.array);
            let arrays = arrays.filter(|array| !array.dynamic);
            arrays
                .flat_map(|array| [array.range.start, array.range.end])
                .collect()
        };
        if filled(now, sheet) != filled(read, back) {
            return fault(format!("{}: array", sheet.name()));
        }
        if let Some(at) = different_cell(sheet, back, headings) {
            return fault(format!("{}!{at}", sheet.name()));
        }
        let merges = |sheet: &Sheet| -> BTreeSet<(CellRef, CellRef)> {
            let merges = sheet.props().merges.iter();
            merges.map(|range| (range.start, range.end)).collect()
        };
        if merges(sheet) != merges(back) {
            return fault(format!("{}: mergeCells", sheet.name()));
        }
    }
    Ok(made)
}
