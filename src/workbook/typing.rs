//! What typing into cells does beyond them, as Excel's 扩展数据区域格式及公式
//! has it: a row typed under a table looks like the rows before it, and gets
//! their formulas once what those read is there.

use kernova_sheet::{CellContent, CellRange, CellRef, EditError, Input, SheetId, Tx, Value};
use kernova_sheet::{Workbook, parse_input};
use serde::{Deserialize, Serialize};

/// The most cells filled at once that this is done for.
const MOST: usize = 10_000;

/// What the user chose for typing in sheets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TypingPrefs {
    /// Whether a table goes on in what is typed next to it.
    pub tables_go_on: bool,
}

impl Default for TypingPrefs {
    fn default() -> Self {
        TypingPrefs { tables_go_on: true }
    }
}

/// Fills cells with what was typed.
pub(super) fn fill(
    tx: &mut Tx<'_>,
    sheet: SheetId,
    cells: &[CellRef],
    text: &str,
    prefs: &TypingPrefs,
) -> Result<(), EditError> {
    let goes_on = prefs.tables_go_on && !text.is_empty() && cells.len() <= MOST;
    if !goes_on {
        return cells
            .iter()
            .try_for_each(|at| tx.set_input(sheet, *at, text));
    }
    let new: Vec<CellRef> = cells
        .iter()
        .copied()
        .filter(|at| is_empty(tx.workbook(), sheet, *at))
        .collect();
    let input = parse_input(text);
    look_on(tx, sheet, cells.iter().map(|at| (*at, input.clone())))?;
    for at in cells {
        tx.set_input(sheet, *at, text)?;
    }
    let formulas = tx.workbook().formulas_beside(sheet, &new);
    let inputs = formulas
        .iter()
        .map(|(at, formula)| (*at, Input::Formula(formula.clone())));
    look_on(tx, sheet, inputs)?;
    formulas
        .iter()
        .try_for_each(|(at, formula)| tx.set_input(sheet, *at, &format!("={formula}")))
}

fn is_empty(workbook: &Workbook, sheet: SheetId, at: CellRef) -> bool {
    let cell = workbook.sheet(sheet).and_then(|sheet| sheet.cell(at));
    cell.is_none_or(|cell| cell.content == CellContent::Value(Value::Empty))
}

/// Gives cells about to be filled the look of the table beside them. That
/// comes before what is typed, which brings a number format only to a cell
/// that has none, and is read by the one there.
fn look_on(
    tx: &mut Tx<'_>,
    sheet: SheetId,
    inputs: impl Iterator<Item = (CellRef, Input)>,
) -> Result<(), EditError> {
    for (at, look) in tx.workbook().looks_typed(sheet, inputs) {
        tx.set_style(sheet, CellRange::cell(at), look)?;
    }
    Ok(())
}
