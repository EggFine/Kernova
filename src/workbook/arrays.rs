//! Array formulas entered with Ctrl+Shift+Enter, `{=…}`: one formula for
//! all the cells selected, which can only be changed as a whole.

use super::WorkbookWindow;
use super::grid::{SheetGrid, to_cell_range, to_ref};
use super::lines::Axis;
use gpui_kit::*;
use kernova_sheet::{CellRange, CellRef, EditError, SheetId, Tx};
use neo_ui::Toast;
use neo_ui::grid::{CellCommit, CommitMove, DataGrid};

actions!(kernova_workbook, [EnterArray]);

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "ctrl-shift-enter",
        EnterArray,
        Some(super::CONTEXT),
    )]);
}

pub(super) const PART_OF_ARRAY: &str = "不能只更改数组公式的一部分。请选中它占的所有单元格再改，或者用 Ctrl+Shift+Enter 重新输入公式。";

/// The formula in `{=…}`.
fn in_braces(text: &str) -> Option<&str> {
    text.trim().strip_prefix("{=")?.strip_suffix('}')
}

/// Whether some of the cells of an array are in a range, and some are not.
fn cuts(range: CellRange, array: CellRange) -> bool {
    array.intersects(&range) && !(range.contains(array.start) && range.contains(array.end))
}

impl SheetGrid {
    /// An array formula as the formula bar shows it, for each of the cells
    /// it fills.
    pub(super) fn array_formula(&self, at: CellRef) -> Option<String> {
        let array = self.workbook.array_at(self.sheet, at)?;
        let from = self.current_sheet().cell(array.start)?;
        Some(format!("{{={}}}", from.formula_text()?))
    }

    /// Says no to a change of these cells where they are only a part of an
    /// array formula's.
    pub(super) fn keeps_arrays(
        &self,
        sheet: SheetId,
        ranges: &[CellRange],
    ) -> Result<(), EditError> {
        let mut arrays = self.workbook.arrays(sheet);
        if arrays.any(|array| ranges.iter().any(|range| cuts(*range, array))) {
            return Err(EditError::Invalid(PART_OF_ARRAY));
        }
        Ok(())
    }

    /// As [`edit`](SheetGrid::edit), of one range, which `f` gives.
    pub(super) fn edit_range(
        &mut self,
        f: impl FnOnce(&mut Tx<'_>) -> Result<CellRange, EditError>,
    ) -> Result<CellRange, EditError> {
        let arrays: Vec<CellRange> = self.workbook.arrays(self.sheet).collect();
        self.edit(|tx| {
            let range = f(tx)?;
            if arrays.iter().any(|array| cuts(range, *array)) {
                return Err(EditError::Invalid(PART_OF_ARRAY));
            }
            Ok(range)
        })
    }

    /// Says no to sorting cells that an array formula fills.
    pub(super) fn sorts(&self, range: CellRange) -> Result<(), EditError> {
        let mut arrays = self.workbook.arrays(self.sheet);
        if arrays.any(|array| array.intersects(&range)) {
            return Err(EditError::Invalid(
                "要排序的区域里有数组公式，数组公式的单元格不能分开移动。",
            ));
        }
        Ok(())
    }

    /// Says no to rows or columns put in between those of an array formula.
    pub(super) fn parts_arrays(&self, axis: Axis, before: u32) -> Result<(), EditError> {
        let mut arrays = self.workbook.arrays(self.sheet);
        let parts = |array: CellRange| match axis {
            Axis::Rows => array.start.row < before && before <= array.end.row,
            Axis::Columns => array.start.col < before && before <= array.end.col,
        };
        if arrays.any(parts) {
            return Err(EditError::Invalid(PART_OF_ARRAY));
        }
        Ok(())
    }

    /// Takes what was typed as an array formula, where it is one: `None` if
    /// it is to be taken as anything else.
    pub(super) fn commit_array(&mut self, commit: &CellCommit) -> Option<Result<(), SharedString>> {
        let at = to_ref(commit.cell);
        let there = self.workbook.array_at(self.sheet, at);
        let entering = self.entering.take();
        if commit.to_selection {
            return None;
        }
        let typed = &*commit.text;
        if entering.is_none()
            && self
                .array_formula(at)
                .is_some_and(|formula| formula == typed)
        {
            return Some(Ok(()));
        }
        let inner = in_braces(typed).filter(|_| there.is_some() || entering.is_some());
        let formula = inner.or_else(|| {
            let formula = typed.strip_prefix('=')?;
            (entering.is_some() && !formula.trim().is_empty()).then_some(formula)
        });
        let range = match (entering, there) {
            // One cell of an array stands for all of them.
            (Some(range), Some(there)) if range.len() == 1 => there,
            (Some(range), _) => range,
            (None, Some(there)) => there,
            (None, None) => return None,
        };
        let sheet = self.sheet;
        let result = match formula {
            Some(formula) => self.edit(|tx| tx.set_array_formula(sheet, range, formula)),
            None if there.is_some_and(|there| there.len() > 1) => {
                return Some(Err(PART_OF_ARRAY.into()));
            }
            None => return None,
        };
        Some(result.map_err(|error| error.to_string().into()))
    }
}

impl WorkbookWindow {
    /// Enters what is being typed as an array formula into the cells
    /// selected.
    pub(super) fn enter_array(
        &mut self,
        _: &EnterArray,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let problem = self.grid.update(cx, |grid: &mut DataGrid<SheetGrid>, cx| {
            if !grid.edit().read(cx).is_editing() {
                return None;
            }
            let range = to_cell_range(grid.selection().last());
            grid.delegate_mut().entering = Some(range);
            grid.commit_edit(CommitMove::Stay, window, cx).err()
        });
        if let Some(problem) = problem {
            self.notify(Toast::error(problem), window, cx);
        }
    }
}
