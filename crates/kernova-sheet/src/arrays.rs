//! Array formulas of the old kind, entered with Ctrl+Shift+Enter: each
//! fills the cells it was entered into, no more and no fewer.

use crate::formula::parse;
use crate::{
    Cell, CellContent, CellError, CellRange, CellRef, EditError, Extent, Sheet, SheetId, Tx, Value,
    Workbook,
};

pub(crate) const NOT_IN_MERGES: &str = "数组公式对合并单元格无效。";

impl Workbook {
    /// The cells that an array formula entered with Ctrl+Shift+Enter fills,
    /// if a cell is one of them. Only the formula as a whole can be changed.
    pub fn array_at(&self, sheet: SheetId, at: CellRef) -> Option<CellRange> {
        let index = self.sheet_index(sheet)?;
        let start = self.spill_at(sheet, at).map_or(at, |range| range.start);
        self.engine.fills(index, start)?.from(start)
    }

    /// The cells of every such formula in a sheet that fills more than one.
    pub fn arrays(&self, sheet: SheetId) -> impl Iterator<Item = CellRange> + '_ {
        let index = self.sheet_index(sheet);
        index
            .into_iter()
            .flat_map(|index| self.engine.filled(index))
    }

    /// How many array formulas do not have all the cells they fill to
    /// themselves, because something else was put into some of them.
    pub fn broken_arrays(&self) -> usize {
        self.engine.broken
    }
}

impl Tx<'_> {
    /// Enters a formula into a range as Ctrl+Shift+Enter does: it fills the
    /// range whatever it gives. What the other cells held goes. A range
    /// that takes in only part of another such array is refused, and so is
    /// one with merged cells in it, as in Excel.
    pub fn set_array_formula(
        &mut self,
        sheet: SheetId,
        range: CellRange,
        text: &str,
    ) -> Result<(), EditError> {
        let expr = parse(text).map_err(|error| EditError::InvalidFormula(error.to_string()))?;
        let there = self.workbook().sheet(sheet);
        let there = there.ok_or(EditError::SheetNotFound(sheet))?;
        if cuts_an_array(there, range) {
            return Err(EditError::Invalid("不能只更改数组的一部分。"));
        }
        if there
            .props
            .merges
            .iter()
            .any(|merge| merge.intersects(&range))
        {
            return Err(EditError::Invalid(NOT_IN_MERGES));
        }
        let style = there.cell(range.start).map(|cell| cell.style);
        self.clear_contents(sheet, range)?;
        let cached = if self.workbook().works_out(&expr) {
            Value::Empty
        } else {
            Value::Error(CellError::Name)
        };
        let content = CellContent::Formula {
            text: expr.to_text(),
            cached,
            fills: Some(Extent::of(range)),
        };
        let style = style.unwrap_or_default();
        self.set_cell(sheet, range.start, Cell { content, style })
    }
}

/// The cells that the array formulas of a sheet were entered into.
pub(crate) fn of(sheet: &Sheet) -> impl Iterator<Item = CellRange> + '_ {
    let formulas = sheet.cells.formula_cells();
    formulas.filter_map(|(at, cell)| cell.fills()?.from(at))
}

/// Whether some of the cells an array formula fills are in a range, and
/// some are not.
fn cuts_an_array(sheet: &Sheet, range: CellRange) -> bool {
    of(sheet).any(|array| {
        array.intersects(&range) && !(range.contains(array.start) && range.contains(array.end))
    })
}
