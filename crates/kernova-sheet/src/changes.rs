//! What an edit did that the values of formulas can depend on.

use crate::settings::SheetSetting;
use crate::step::{CellChange, SheetList};
use crate::trail::Change;
use crate::{CellRef, SheetId};

/// What an edit, an undo or a redo did that the values of formulas can
/// depend on, gathered while its steps are made.
///
/// Whoever keeps something about cells by their places, such as what each
/// formula reads, moves it as `moves` say, in order, and then looks at
/// `cells` anew. A move is itself a change to every range it takes cells
/// from, puts them in or crosses: rows that are deleted take their cells
/// out of `SUM(A:A)` though nothing in `cells` says so.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    /// The cells that hold something else now, or a formula with another
    /// text, by where they are after the edit: in reading order, sheet by
    /// sheet, each once. Those emptied are among them, and so is every
    /// formula that followed something moved, renamed or deleted. Cells
    /// with only another style are not, nor those of sheets added.
    pub cells: Vec<(SheetId, CellRef)>,
    /// How cells were moved, in order.
    pub moves: Vec<Change>,
    pub sheets: SheetChanges,
    /// Whether a defined name came, went or stands for something else.
    pub names: bool,
    pub tables: bool,
    /// The sheets with a row that is hidden or shown now and was not.
    pub rows_shown: Vec<SheetId>,
    /// The sheets with other merged cells, which arrays cannot spill over.
    pub merged: Vec<SheetId>,
}

/// What became of the sheets themselves. One both removed and added was
/// put in place of itself, perhaps with other cells.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetChanges {
    pub added: Vec<SheetId>,
    pub removed: Vec<SheetId>,
    pub renamed: Vec<SheetId>,
    /// Whether those that stayed are in another order.
    pub reordered: bool,
}

impl SheetChanges {
    pub fn is_empty(&self) -> bool {
        *self == SheetChanges::default()
    }
}

impl Changes {
    /// Whether no formula can give anything else than it did.
    pub fn is_empty(&self) -> bool {
        *self == Changes::default()
    }

    pub(crate) fn set_cells(&mut self, cells: &[CellChange]) {
        let changed = cells.iter().filter(|cell| cell.content.is_some());
        self.cells.extend(changed.map(|cell| (cell.sheet, cell.at)));
    }

    /// Notes a move, before the formulas that followed it are noted.
    pub(crate) fn moved(&mut self, change: &Change) {
        self.settle();
        let after = self.cells.iter();
        let after = after.filter_map(|(sheet, at)| change.cell(*sheet, *at));
        self.cells = after.collect();
        self.moves.push(change.clone());
    }

    pub(crate) fn set(&mut self, sheet: SheetId, old: &SheetSetting, new: &SheetSetting) {
        self.tables |= matches!(new, SheetSetting::Tables(_));
        let flat = |setting: &SheetSetting| match setting {
            SheetSetting::RowHeight(_, height) => *height == Some(0.0),
            _ => false,
        };
        let hides = |setting: &SheetSetting| match setting {
            SheetSetting::Filter(filter) => filter.as_ref().map(|filter| filter.hidden.clone()),
            _ => None,
        };
        let shown = flat(old) != flat(new)
            || hides(old).unwrap_or_default() != hides(new).unwrap_or_default();
        if shown {
            note(&mut self.rows_shown, sheet);
        }
        if matches!(new, SheetSetting::Merged(..)) {
            note(&mut self.merged, sheet);
        }
    }

    pub(crate) fn set_sheets(&mut self, list: &SheetList) {
        for sheet in &list.removed {
            let id = sheet.id();
            self.cells.retain(|(sheet, _)| *sheet != id);
            self.rows_shown.retain(|sheet| *sheet != id);
            self.merged.retain(|sheet| *sheet != id);
            self.sheets.renamed.retain(|sheet| *sheet != id);
            match self.sheets.added.iter().position(|sheet| *sheet == id) {
                Some(new) => drop(self.sheets.added.remove(new)),
                None => note(&mut self.sheets.removed, id),
            }
        }
        for sheet in &list.added {
            note(&mut self.sheets.added, sheet.id());
        }
        let stayed = |of: &[SheetId], other: &[SheetId]| -> Vec<SheetId> {
            let both = of.iter().filter(|id| other.contains(id));
            both.copied().collect()
        };
        self.sheets.reordered |= stayed(&list.old, &list.new) != stayed(&list.new, &list.old);
    }

    pub(crate) fn renamed(&mut self, sheet: SheetId) {
        if !self.sheets.added.contains(&sheet) {
            note(&mut self.sheets.renamed, sheet);
        }
    }

    /// Brings the cells in order, each once.
    fn settle(&mut self) {
        self.cells.sort_unstable();
        self.cells.dedup();
    }

    pub(crate) fn finished(mut self) -> Self {
        let added = std::mem::take(&mut self.sheets.added);
        self.cells.retain(|(sheet, _)| !added.contains(sheet));
        self.rows_shown.retain(|sheet| !added.contains(sheet));
        self.merged.retain(|sheet| !added.contains(sheet));
        self.sheets.added = added;
        self.settle();
        self
    }
}

#[cfg(test)]
thread_local! {
    /// What the last edit was said to have done.
    pub(crate) static LAST: std::cell::Cell<Changes> = std::cell::Cell::default();
}

fn note(ids: &mut Vec<SheetId>, id: SheetId) {
    if !ids.contains(&id) {
        ids.push(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Rng, random_edit, random_workbook, seeds};
    use crate::{CellContent, CellRange, Origin, Workbook};
    use std::collections::{BTreeMap, BTreeSet};

    fn cells(book: &Workbook) -> BTreeMap<(SheetId, CellRef), String> {
        let cells = book.sheets().iter().flat_map(|sheet| {
            let id = sheet.id();
            sheet.cells().filter_map(move |(at, cell)| {
                let holds = match &cell.content {
                    CellContent::Formula { text, .. } => format!("={text}"),
                    content if *content == CellContent::default() => return None,
                    content => format!("{content:?}"),
                };
                Some(((id, at), holds))
            })
        });
        cells.collect()
    }

    /// Whoever moves what they know of the cells as the moves say, and then
    /// reads those listed, knows them all.
    fn tells_all(before: &Workbook, after: &Workbook, changes: &Changes) -> Result<(), String> {
        let mut known = cells(before);
        let gone = |id: &SheetId| changes.sheets.removed.contains(id);
        let ids = |book: &Workbook| book.sheets().iter().map(|s| s.id()).collect::<Vec<_>>();
        for change in &changes.moves {
            let moved = known.into_iter().filter_map(|((sheet, at), holds)| {
                // A sheet that is gone in the end may have had moves the
                // cells it had before do not fit.
                Some((change.cell(sheet, at)?, holds))
            });
            known = moved.collect();
        }
        known.retain(|(sheet, _), _| !gone(sheet));
        let now = cells(after);
        for place in &changes.cells {
            match now.get(place) {
                Some(holds) => known.insert(*place, holds.clone()),
                None => known.remove(place),
            };
        }
        let added = |id: &SheetId| changes.sheets.added.contains(id);
        known.extend(
            (now.iter().filter(|((id, _), _)| added(id)))
                .map(|(place, holds)| (*place, holds.clone())),
        );
        if known != now {
            let places: BTreeSet<_> = known.keys().chain(now.keys()).collect();
            let differ = (places.into_iter())
                .filter(|place| known.get(place) != now.get(place))
                .map(|place| (place, known.get(place), now.get(place)));
            return Err(format!("{:?}", differ.take(5).collect::<Vec<_>>()));
        }
        let mut sheets: Vec<_> = ids(before).into_iter().filter(|id| !gone(id)).collect();
        sheets.extend(&changes.sheets.added);
        let (one, two): (BTreeSet<_>, BTreeSet<_>) = (
            sheets.iter().copied().collect(),
            ids(after).into_iter().collect(),
        );
        if one != two {
            return Err(format!("sheets {one:?} {two:?}"));
        }
        for sheet in after.sheets() {
            let name = |sheet: &crate::Sheet| sheet.name().to_owned();
            let was = before.sheet(sheet.id()).map(name);
            let known = added(&sheet.id()) || changes.sheets.renamed.contains(&sheet.id());
            if !known && was != Some(name(sheet)) {
                return Err(format!("renamed {:?}", sheet.id()));
            }
        }
        let names = |book: &Workbook| book.names().cloned().collect::<Vec<_>>();
        if !changes.names && names(before) != names(after) {
            return Err("names".to_owned());
        }
        Ok(())
    }

    fn check(before: &Workbook, after: &Workbook, changes: &Changes, seed: u64) {
        if let Err(what) = tells_all(before, after, changes) {
            panic!("seed {seed}: {what}\n{changes:#?}");
        }
        let mut sorted = changes.cells.clone();
        sorted.dedup();
        assert!(sorted.is_sorted() && sorted == changes.cells, "seed {seed}");
    }

    /// Edits, undos and redos all tell everything they changed.
    #[test]
    fn nothing_that_changes_goes_untold() {
        for seed in seeds(400) {
            let mut rng = Rng::new(seed);
            let mut book = random_workbook(&mut rng);
            for _ in 0..3 {
                let before = book.clone();
                LAST.take();
                let edit = random_edit(&mut book, &mut rng, "");
                let after = book.clone();
                check(&before, &after, &LAST.take(), seed);
                book.apply(&edit.inverted()).unwrap();
                check(&after, &before, &LAST.take(), seed);
                book.apply(&edit).unwrap();
                check(&before, &after, &LAST.take(), seed);
            }
        }
    }

    #[test]
    fn tells_what_a_change_did_and_no_more() {
        let mut book = Workbook::new();
        let sheet = book.active();
        let at = |text: &str| text.parse::<CellRef>().unwrap();
        let range = |text: &str| text.parse::<CellRange>().unwrap();
        let edit = |book: &mut Workbook, f: &dyn Fn(&mut crate::Tx<'_>)| {
            book.edit(Origin::User, |tx| {
                f(tx);
                Ok(())
            })
            .unwrap();
            LAST.take()
        };
        edit(&mut book, &|tx| {
            for (cell, text) in [("A5", "5"), ("A7", "7"), ("B1", "=A7"), ("B2", "=A1")] {
                tx.set_input(sheet, at(cell), text).unwrap();
            }
        });
        // A formula that follows is listed where it is, one that does not
        // is not; what was in a row that goes is not anywhere.
        let changes = edit(&mut book, &|tx| {
            tx.set_input(sheet, at("A6"), "6").unwrap();
            tx.set_input(sheet, at("A9"), "9").unwrap();
            tx.delete_rows(sheet, 5, 1).unwrap();
        });
        assert_eq!(changes.cells, [(sheet, at("B1")), (sheet, at("A8"))]);
        assert_eq!(changes.moves.len(), 1);
        assert!(changes.sheets.is_empty() && !changes.names && changes.rows_shown.is_empty());
        // How it looks is nothing to a formula.
        let changes = edit(&mut book, &|tx| {
            tx.update_style(sheet, range("A1:A9"), |style| style.bold = true)
                .unwrap();
            tx.set_row_height(sheet, 3, Some(30.0)).unwrap();
        });
        assert!(changes.is_empty());
        let changes = edit(&mut book, &|tx| {
            tx.set_row_height(sheet, 3, Some(0.0)).unwrap();
        });
        assert_eq!(changes.rows_shown, [sheet]);
        // A sheet that comes and goes in one edit was never there.
        let changes = edit(&mut book, &|tx| {
            let new = tx.add_sheet(Some("另一张"), None).unwrap();
            tx.set_input(new, at("A1"), "1").unwrap();
            tx.delete_sheet(new).unwrap();
        });
        assert!(changes.is_empty(), "{changes:?}");
    }
}
