//! Results that are taken from a file instead of being calculated: with 手动
//! a workbook shows what its formulas last gave until it is calculated
//! again, whoever opens it.

use super::fixed::is_empty;
use super::spill::{Spill, Spills};
use super::{Engine, Parts};
use crate::formula::value::Array;
use crate::{CellRange, SheetId, Value};
use serde::{Deserialize, Serialize, Serializer};
use std::sync::Arc;

/// More spilled values than this are not worth keeping in Kernova's own
/// files: opening one calculates the formulas instead.
const MOST_VALUES: u64 = 1_000_000;

/// What formulas gave besides the values in their own cells, which the
/// cells keep.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Kept {
    /// Something waited to be calculated.
    pub stale: bool,
    pub spilled: Vec<KeptSpill>,
}

/// The values a formula gave, row by row, over the cells they were in; its
/// own is the first.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct KeptSpill {
    pub sheet: SheetId,
    pub range: CellRange,
    pub values: Vec<Value>,
}

impl Engine {
    /// Whether opening the workbook again finds what its formulas gave.
    pub fn is_found_again(&self) -> bool {
        !self.by_hand
    }

    /// Writes what the formulas gave, for Kernova's own files.
    pub fn write_results<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.kept().serialize(serializer)
    }

    /// What a file has to say for the workbook to open as it is, unless
    /// that is too much.
    pub fn kept(&self) -> Option<Kept> {
        let spills = self.spills();
        let all = || {
            let sheets = spills.order.iter().enumerate();
            sheets.flat_map(|(i, id)| spills.on(i).map(|(_, spill)| (*id, spill)))
        };
        let values: u64 = all().map(|(_, spill)| spill.range.len()).sum();
        (values <= MOST_VALUES).then(|| Kept {
            stale: self.stale,
            spilled: all()
                .map(|(sheet, spill)| KeptSpill {
                    sheet,
                    range: spill.range,
                    values: spill.range.iter().map(|at| spill.value(at)).collect(),
                })
                .collect(),
        })
    }

    /// Takes the values cells have for what their formulas last gave, and
    /// what those had spilled besides. Formulas that have given nothing yet
    /// are calculated.
    pub fn adopt(&mut self, parts: &mut Parts, kept: Kept) {
        self.load(parts);
        let Some(loaded) = &mut self.loaded else {
            return;
        };
        let spills: &mut Spills = Arc::make_mut(&mut self.spills);
        for KeptSpill {
            sheet,
            range,
            values,
        } in kept.spilled
        {
            let Some(index) = parts.sheets.iter().position(|there| there.id() == sheet) else {
                continue;
            };
            let there = &parts.sheets[index];
            let is_formula = |at| {
                there
                    .cell(at)
                    .is_some_and(|cell| cell.formula_text().is_some())
            };
            // Where a file has something else in the cells, the formula has
            // no room any more.
            if range.len() != values.len() as u64
                || range.len() < 2
                || !range.is_valid()
                || !is_formula(range.start)
                || !is_empty(there, range)
                || !spills.meeting(index, range).is_empty()
            {
                continue;
            }
            let (rows, cols) = (range.rows() as usize, range.cols() as usize);
            if let Ok(values) = Array::new(rows, cols, values) {
                let values = Arc::new(values);
                spills.put(index, Spill { range, values });
                loaded.uses(index, range.end);
            }
        }
        self.stale = kept.stale;
        let formulas = parts.sheets.iter().enumerate().flat_map(|(i, sheet)| {
            let cells = sheet.cells.formula_cells();
            let new = cells.filter(|(_, cell)| cell.computed().is_empty());
            new.map(move |(at, _)| (i, at.col, at.row))
        });
        let new: Vec<(usize, u32, u32)> = formulas.collect();
        self.calculate_new(parts, &new);
    }
}
