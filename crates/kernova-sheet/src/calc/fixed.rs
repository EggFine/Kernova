//! Array formulas entered with Ctrl+Shift+Enter, which fill as many cells as
//! they were entered in.

use super::ranges::Ranges;
use crate::{CellContent, CellRange, CellRef, Extent, Sheet, Value};
use std::collections::BTreeMap;

/// Such formulas, by sheet and place.
pub(crate) type Fixed = BTreeMap<(usize, CellRef), Extent>;

/// Those that have the cells they fill to themselves. Excel lets nobody
/// change some of the cells alone, but where two people's edits meet it
/// happens all the same: then the formula spills like any other.
pub(crate) fn with_room(all: &Fixed, sheets: &[Sheet]) -> Fixed {
    let mut taken: Vec<Ranges> = Vec::new();
    let mut found = Fixed::new();
    for (&(index, at), &extent) in all {
        let (Some(sheet), Some(range)) = (sheets.get(index), extent.from(at)) else {
            continue;
        };
        if range.len() > 1 {
            taken.resize_with(taken.len().max(index + 1), Ranges::default);
            let mut free = is_empty(sheet, range);
            taken[index].meeting(range, |_, _| free = false);
            taken[index].add(range, 0);
            if !free {
                continue;
            }
        }
        found.insert((index, at), extent);
    }
    found
}

/// Whether nothing but the formula in its first cell is in a range.
pub(crate) fn is_empty(sheet: &Sheet, range: CellRange) -> bool {
    let nothing = CellContent::Value(Value::Empty);
    let mut merges = sheet.props.merges.iter();
    !merges.any(|merge| merge.intersects(&range))
        && sheet
            .cells
            .range(range)
            .all(|(at, cell)| at == range.start || cell.content == nothing)
}

/// The cells of those that are in only one of two lists.
pub(crate) fn differing(one: &Fixed, two: &Fixed) -> Vec<(usize, CellRange)> {
    let only = |a: &Fixed, b: &Fixed| -> Vec<(usize, CellRange)> {
        let gone = a
            .iter()
            .filter(|(place, extent)| b.get(place) != Some(extent));
        gone.filter_map(|(&(sheet, at), extent)| Some((sheet, extent.from(at)?)))
            .collect()
    };
    let mut found = only(one, two);
    found.extend(only(two, one));
    found
}
