//! Following the cells of the source file to where they are now.

use crate::import::Read;
use kernova_sheet::formula::{FileFormula, Names, Template};
use kernova_sheet::{CellRange, CellRef, Change, Placed, Sheet, SheetId, Workbook};
use std::collections::HashMap;

/// The workbook as its source has it, as it is now, and the edits between.
pub(super) struct Follow<'a> {
    pub base: &'a Read,
    pub now: &'a Workbook,
    trail: &'a [Change],
    /// The sheets of the source by their names in lower case.
    names: HashMap<String, SheetId>,
    /// The ids the sheets of the source have now, in its order.
    ids: Vec<SheetId>,
    /// Whether a sheet has another name than in the source, or is gone.
    renamed: bool,
}

impl<'a> Follow<'a> {
    pub fn new(base: &'a Read, now: &'a Workbook, ids: Vec<SheetId>) -> Self {
        let sheets = base.workbook.sheets();
        let names = sheets
            .iter()
            .zip(&ids)
            .map(|(sheet, id)| (sheet.name().to_lowercase(), *id))
            .collect();
        let renamed = sheets
            .iter()
            .zip(&ids)
            .any(|(sheet, id)| now.sheet(*id).is_none_or(|now| now.name() != sheet.name()));
        Follow {
            base,
            now,
            trail: now.trail(),
            names,
            ids,
            renamed,
        }
    }

    /// The ids of the source's sheets, in its order.
    pub fn ids(&self) -> &[SheetId] {
        &self.ids
    }

    /// The sheet with the id as the source has it.
    pub fn base_sheet(&self, id: SheetId) -> Option<&'a Sheet> {
        let index = self.ids.iter().position(|known| *known == id)?;
        self.base.workbook.sheets().get(index)
    }

    /// The formula of a cell of the source, for its file.
    pub fn base_formula(&self, id: SheetId, at: CellRef) -> Option<FileFormula> {
        let sheet = self.base_sheet(id)?.id();
        self.base.workbook.file_formula(sheet, at)
    }

    /// The names the source defines.
    pub fn names(&self) -> &'a Names {
        self.base.workbook.defined_names()
    }

    /// Whether names are defined otherwise than in the source.
    pub fn redefines(&self) -> bool {
        self.names() != self.now.defined_names()
    }

    /// Whether what formulas show in other cells of a sheet is what they
    /// showed in the source.
    pub fn shows_the_same(&self, id: SheetId) -> bool {
        self.base_sheet(id)
            .is_some_and(|base| self.base.workbook.spills_alike(base.id(), self.now, id))
    }

    /// Whether cells of the sheet moved, or others came to it.
    pub fn touches(&self, id: SheetId) -> bool {
        self.trail.iter().any(|change| match change {
            Change::Shift { sheet, .. } | Change::Sort { sheet, .. } => *sheet == id,
            Change::Move { from, to, .. } => *from == id || *to == id,
        })
    }

    /// Whether a formula may read differently now: cells moved somewhere,
    /// or a sheet has another name.
    pub fn moves_formulas(&self) -> bool {
        self.renamed || !self.trail.is_empty()
    }

    pub fn read(&self, text: &str) -> Template {
        Template::read(text, |name| self.names.get(&name.to_lowercase()).copied())
    }

    pub fn write(&self, template: &Template) -> String {
        template.write(|id| Some(self.now.sheet(id)?.name().to_owned()))
    }

    /// The formula `text`, which belongs to `own` as a whole (a chart on
    /// it, a name) and not to one of its cells.
    pub fn formula(&self, text: &str, own: SheetId) -> String {
        if !self.moves_formulas() {
            return text.to_owned();
        }
        let mut template = self.read(text);
        for change in self.trail {
            template.follow(change, own, own);
        }
        self.write(&template)
    }

    /// The cells a formula that names every sheet refers to now.
    pub fn template(&self, text: &str, own: SheetId) -> Template {
        let mut template = self.read(text);
        for change in self.trail {
            template.follow(change, own, own);
        }
        template
    }

    /// The formula of a cell, which moves with it.
    pub fn cell_formula(&self, text: &str, mut sheet: SheetId, mut at: CellRef) -> String {
        if !self.moves_formulas() {
            return text.to_owned();
        }
        let mut template = self.read(text);
        for change in self.trail {
            let Some((next, place)) = change.cell(sheet, at) else {
                break;
            };
            if matches!(change, Change::Sort { .. }) {
                template.offset(
                    i64::from(place.row) - i64::from(at.row),
                    i64::from(place.col) - i64::from(at.col),
                );
            }
            template.follow(change, sheet, next);
            (sheet, at) = (next, place);
        }
        self.write(&template)
    }

    /// Where a cell is now; `None` if it or its sheet is gone.
    pub fn cell(&self, mut sheet: SheetId, mut at: CellRef) -> Option<(SheetId, CellRef)> {
        for change in self.trail {
            (sheet, at) = change.cell(sheet, at)?;
        }
        self.now.sheet(sheet).map(|_| (sheet, at))
    }

    /// What one thing over `range`, such as a table, is over now.
    pub fn range(&self, mut sheet: SheetId, mut range: CellRange) -> Option<(SheetId, CellRange)> {
        for change in self.trail {
            (sheet, range) = change.range(sheet, range)?;
        }
        self.now.sheet(sheet).map(|_| (sheet, range))
    }

    /// Where a whole row or column is now.
    pub fn line(&self, sheet: SheetId, row: bool, index: u32) -> Option<u32> {
        self.trail
            .iter()
            .try_fold(index, |index, change| change.line(sheet, row, index))
    }

    /// Where something set on a group of cells is now, with its formulas.
    pub fn placed(&self, placed: Placed) -> Vec<Placed> {
        let mut places = vec![placed];
        for change in self.trail {
            places = places
                .into_iter()
                .flat_map(|placed| placed.follow(change))
                .collect();
        }
        places.retain(|placed| self.now.sheet(placed.sheet).is_some());
        places
    }

    pub fn trail(&self) -> &'a [Change] {
        self.trail
    }
}
