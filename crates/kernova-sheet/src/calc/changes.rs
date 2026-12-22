//! What an edit changed, as far as the formulas are concerned.

use crate::transaction::Step;
use crate::{Cell, CellContent, CellRef, Sheet, SheetId};

/// What has to be looked at again after an edit.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Changes {
    /// Cells that hold something else now, or nothing.
    pub cells: Vec<(SheetId, CellRef)>,
    /// Those of them that hold another formula now, put there by itself and
    /// not moved along with others.
    pub typed: Vec<(SheetId, CellRef)>,
    /// Sheets came, went, or changed their order or names.
    pub sheets: bool,
    /// The names the workbook defines.
    pub names: bool,
    /// Which rows are hidden or filtered out, somewhere.
    pub rows_shown: bool,
    /// Sheets whose merged cells changed, which formulas cannot spill over.
    pub merged: Vec<SheetId>,
}

impl Changes {
    /// What the steps of an edit changed.
    pub fn of(steps: &[Step]) -> Changes {
        let mut changes = Changes::default();
        for step in steps {
            match step {
                Step::SetCell {
                    sheet,
                    at,
                    old,
                    new,
                } => {
                    if !same_content(old.as_ref(), new.as_ref()) {
                        changes.cells.push((*sheet, *at));
                        let text =
                            |cell: &Option<Cell>| cell.as_ref()?.formula_text().map(str::to_owned);
                        if text(new).is_some_and(|new| text(old).as_ref() != Some(&new)) {
                            changes.typed.push((*sheet, *at));
                        }
                    }
                }
                Step::ReplaceSheet { old, new } => {
                    changes.props(new.id(), old, new);
                    changes.replaced(old, new);
                }
                Step::ReplaceSheets { .. } => changes.sheets = true,
                Step::SetSheetProps { sheet, old, new } => {
                    changes.sheets |= old.name != new.name;
                    changes.rows_shown |= old.rows != new.rows || old.filter != new.filter;
                    if old.merges != new.merges {
                        changes.merged.push(*sheet);
                    }
                }
                Step::SetName { .. } => changes.names = true,
                Step::AddStyle { .. }
                | Step::RemoveStyle { .. }
                | Step::SetActive { .. }
                | Step::SetMeta { .. }
                | Step::SetTheme { .. }
                | Step::Track(_)
                | Step::Untrack(_) => {}
            }
        }
        changes
    }

    fn props(&mut self, sheet: SheetId, old: &Sheet, new: &Sheet) {
        let (old, new) = (old.props(), new.props());
        self.sheets |= old.name != new.name;
        self.rows_shown |= old.rows != new.rows || old.filter != new.filter;
        if old.merges != new.merges {
            self.merged.push(sheet);
        }
    }

    /// The cells that differ between two versions of a sheet.
    fn replaced(&mut self, old: &Sheet, new: &Sheet) {
        let (mut before, mut after) = (old.cells().peekable(), new.cells().peekable());
        loop {
            let at = match (before.peek(), after.peek()) {
                (Some((a, _)), Some((b, _))) => *a.min(b),
                (Some((at, _)), None) | (None, Some((at, _))) => *at,
                (None, None) => return,
            };
            let was = before.next_if(|(a, _)| *a == at).map(|(_, cell)| cell);
            let now = after.next_if(|(b, _)| *b == at).map(|(_, cell)| cell);
            if !same_content(was, now) {
                self.cells.push((new.id(), at));
            }
        }
    }

    /// Whether nothing changed that a formula could tell.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
            && !self.sheets
            && !self.names
            && !self.rows_shown
            && self.merged.is_empty()
    }
}

/// Whether two cells hold the same, whatever their looks. A formula that is
/// the same but has another value came with it from elsewhere, as when cells
/// are sorted, and has to be calculated in its place.
fn same_content(a: Option<&Cell>, b: Option<&Cell>) -> bool {
    fn content(cell: Option<&Cell>) -> Option<&CellContent> {
        match cell.map(|cell| &cell.content) {
            Some(CellContent::Value(value)) if value.is_empty() => None,
            other => other,
        }
    }
    content(a) == content(b)
}
