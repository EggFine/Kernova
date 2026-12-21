//! Undoable edits: [`Workbook::edit`], its [`Tx`] and the [`Step`]s it
//! records.

use crate::formula::eval::evaluable;
use crate::formula::refs::{
    Axis, Shift, delete_sheet_in_formula, offset_formula, rename_in_formula, shift_formula,
};
use crate::formula::{Expr, parse};
use crate::input::{Input, parse_input};
use crate::sheet::{MAX_COLUMN_WIDTH, MAX_ROW_HEIGHT, is_valid_sheet_name, same_sheet_name};
use crate::{
    Cell, CellContent, CellError, CellRange, CellRef, CellStyle, EditError, MAX_COLS, MAX_ROWS,
    Sheet, SheetId, SheetProps, StyleId, Value, Workbook,
};
use kernova_document::{Color, Metadata, Origin};
use std::collections::BTreeMap;

/// Ranges with more cells than this are styled or cleared only where cells
/// already exist, so a whole column does not become a million cells.
const MAX_DENSE: u64 = 1_000_000;

/// One reversible change. Each step records the state it replaces, so
/// [`Step::inverted`] undoes it exactly. Formula values are not steps:
/// the workbook recalculates them after every edit, undo and redo.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Sets (`new` is `Some`) or removes a cell.
    SetCell {
        sheet: SheetId,
        at: CellRef,
        old: Option<Cell>,
        new: Option<Cell>,
    },
    /// Replaces a whole sheet with a new version of itself, for changes
    /// that move many cells, such as inserting rows.
    ReplaceSheet {
        old: Box<Sheet>,
        new: Box<Sheet>,
    },
    /// Replaces `removed`, the sheets starting at `index`, with `inserted`.
    ReplaceSheets {
        index: usize,
        removed: Vec<Sheet>,
        inserted: Vec<Sheet>,
    },
    SetSheetProps {
        sheet: SheetId,
        old: Box<SheetProps>,
        new: Box<SheetProps>,
    },
    /// Adds a style at the end of the style list.
    AddStyle {
        id: StyleId,
        style: Box<CellStyle>,
    },
    /// Removes the last style.
    RemoveStyle {
        id: StyleId,
        style: Box<CellStyle>,
    },
    SetActive {
        old: SheetId,
        new: SheetId,
    },
    SetMeta {
        old: Box<Metadata>,
        new: Box<Metadata>,
    },
}

impl Step {
    pub fn inverted(&self) -> Step {
        match self {
            Step::SetCell {
                sheet,
                at,
                old,
                new,
            } => Step::SetCell {
                sheet: *sheet,
                at: *at,
                old: new.clone(),
                new: old.clone(),
            },
            Step::ReplaceSheet { old, new } => Step::ReplaceSheet {
                old: new.clone(),
                new: old.clone(),
            },
            Step::ReplaceSheets {
                index,
                removed,
                inserted,
            } => Step::ReplaceSheets {
                index: *index,
                removed: inserted.clone(),
                inserted: removed.clone(),
            },
            Step::SetSheetProps { sheet, old, new } => Step::SetSheetProps {
                sheet: *sheet,
                old: new.clone(),
                new: old.clone(),
            },
            Step::AddStyle { id, style } => Step::RemoveStyle {
                id: *id,
                style: style.clone(),
            },
            Step::RemoveStyle { id, style } => Step::AddStyle {
                id: *id,
                style: style.clone(),
            },
            Step::SetActive { old, new } => Step::SetActive {
                old: *new,
                new: *old,
            },
            Step::SetMeta { old, new } => Step::SetMeta {
                old: new.clone(),
                new: old.clone(),
            },
        }
    }
}

/// The steps of one edit, applied together and undone together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transaction {
    pub origin: Origin,
    pub steps: Vec<Step>,
}

impl Transaction {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The transaction that undoes this one.
    pub fn inverted(&self) -> Transaction {
        Transaction {
            origin: self.origin,
            steps: self.steps.iter().rev().map(Step::inverted).collect(),
        }
    }
}

/// Whether two cells hold the same input and style, whatever values their
/// formulas last gave.
fn same_input(a: &Option<Cell>, b: &Option<Cell>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.style == b.style
                && match (&a.content, &b.content) {
                    (
                        CellContent::Formula { text: x, .. },
                        CellContent::Formula { text: y, .. },
                    ) => x == y,
                    (x, y) => x == y,
                }
        }
        _ => false,
    }
}

impl Workbook {
    /// Makes an edit. The closure changes the workbook through [`Tx`]; if
    /// it returns an error, every change it made is rolled back. Formulas
    /// are recalculated once the edit is made.
    ///
    /// Returns the closure's result and the transaction to record in
    /// [`History`](crate::History).
    pub fn edit<T>(
        &mut self,
        origin: Origin,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<(T, Transaction), EditError> {
        let mut tx = Tx {
            wb: self,
            steps: Vec::new(),
        };
        match f(&mut tx) {
            Ok(value) => {
                let steps = tx.steps;
                if !steps.is_empty() {
                    self.recalculate();
                }
                Ok((value, Transaction { origin, steps }))
            }
            Err(error) => {
                let steps = std::mem::take(&mut tx.steps);
                self.rollback(&steps);
                Err(error)
            }
        }
    }

    /// Applies a recorded transaction, such as an undo. If a step does not
    /// match the workbook, nothing is changed.
    pub fn apply(&mut self, transaction: &Transaction) -> Result<(), EditError> {
        for (applied, step) in transaction.steps.iter().enumerate() {
            if let Err(error) = self.apply_step(step) {
                self.rollback(&transaction.steps[..applied]);
                return Err(error);
            }
        }
        if !transaction.steps.is_empty() {
            self.recalculate();
        }
        Ok(())
    }

    fn rollback(&mut self, applied: &[Step]) {
        for step in applied.iter().rev() {
            self.apply_step(&step.inverted())
                .expect("the inverse of an applied step applies");
        }
    }

    fn apply_step(&mut self, step: &Step) -> Result<(), EditError> {
        match step {
            Step::SetCell {
                sheet,
                at,
                old,
                new,
            } => {
                let index = self
                    .index_of(*sheet)
                    .ok_or(EditError::SheetNotFound(*sheet))?;
                let cells = &mut self.sheets[index].cells;
                if !same_input(&cells.get(at).cloned(), old) {
                    return Err(EditError::Mismatch);
                }
                match new {
                    Some(cell) => cells.insert(*at, cell.clone()),
                    None => cells.remove(at),
                };
            }
            Step::ReplaceSheet { old, new } => {
                if old.id != new.id {
                    return Err(EditError::Mismatch);
                }
                let index = self
                    .index_of(old.id)
                    .ok_or(EditError::SheetNotFound(old.id))?;
                self.sheets[index] = (**new).clone();
            }
            Step::ReplaceSheets {
                index,
                removed,
                inserted,
            } => {
                let end = index + removed.len();
                if end > self.sheets.len()
                    || self.sheets[*index..end]
                        .iter()
                        .zip(removed)
                        .any(|(a, b)| a.id != b.id)
                    || self.sheets.len() - removed.len() + inserted.len() == 0
                {
                    return Err(EditError::Mismatch);
                }
                self.sheets.splice(*index..end, inserted.iter().cloned());
                if let Some(max) = inserted.iter().map(|s| s.id.0).max() {
                    self.next_sheet_id = self.next_sheet_id.max(max + 1);
                }
            }
            Step::SetSheetProps { sheet, old, new } => {
                let index = self
                    .index_of(*sheet)
                    .ok_or(EditError::SheetNotFound(*sheet))?;
                if self.sheets[index].props != **old {
                    return Err(EditError::Mismatch);
                }
                self.sheets[index].props = (**new).clone();
            }
            Step::AddStyle { id, style } => {
                if id.0 as usize != self.styles.len() {
                    return Err(EditError::Mismatch);
                }
                self.styles.push((**style).clone());
            }
            Step::RemoveStyle { id, style } => {
                if id.0 == 0
                    || id.0 as usize + 1 != self.styles.len()
                    || self.styles.last() != Some(style)
                {
                    return Err(EditError::Mismatch);
                }
                self.styles.pop();
            }
            Step::SetActive { old, new } => {
                if self.active != *old || self.index_of(*new).is_none() {
                    return Err(EditError::Mismatch);
                }
                self.active = *new;
            }
            Step::SetMeta { old, new } => {
                if self.meta != **old {
                    return Err(EditError::Mismatch);
                }
                self.meta = (**new).clone();
            }
        }
        Ok(())
    }
}

/// Changes a workbook within [`Workbook::edit`], recording each step.
pub struct Tx<'a> {
    wb: &'a mut Workbook,
    steps: Vec<Step>,
}

impl Tx<'_> {
    /// The workbook as the edit has left it so far. Formula values are
    /// those from before the edit.
    pub fn workbook(&self) -> &Workbook {
        self.wb
    }

    fn push(&mut self, step: Step) -> Result<(), EditError> {
        self.wb.apply_step(&step)?;
        self.steps.push(step);
        Ok(())
    }

    fn index(&self, sheet: SheetId) -> Result<usize, EditError> {
        self.wb
            .index_of(sheet)
            .ok_or(EditError::SheetNotFound(sheet))
    }

    fn sheet(&self, sheet: SheetId) -> Result<&Sheet, EditError> {
        Ok(&self.wb.sheets[self.index(sheet)?])
    }

    fn check(at: CellRef) -> Result<(), EditError> {
        if at.is_valid() {
            Ok(())
        } else {
            Err(EditError::OutOfRange(at))
        }
    }

    fn check_range(range: CellRange) -> Result<(), EditError> {
        Tx::check(range.start)?;
        Tx::check(range.end)?;
        if range.start.row > range.end.row || range.start.col > range.end.col {
            return Err(EditError::Invalid("区域的起点必须在终点的左上方。"));
        }
        Ok(())
    }

    /// Sets a cell as it is, content and style. A blank cell with the
    /// default style is removed.
    pub fn set_cell(&mut self, sheet: SheetId, at: CellRef, cell: Cell) -> Result<(), EditError> {
        Tx::check(at)?;
        if cell.style.0 as usize >= self.wb.styles.len() {
            return Err(EditError::UnknownStyle(cell.style));
        }
        let old = self.sheet(sheet)?.cells.get(&at).cloned();
        let new = (!cell.is_blank()).then_some(cell);
        if old == new {
            return Ok(());
        }
        self.push(Step::SetCell {
            sheet,
            at,
            old,
            new,
        })
    }

    fn style_of(&self, sheet: SheetId, at: CellRef) -> Result<StyleId, EditError> {
        Ok(self
            .sheet(sheet)?
            .cells
            .get(&at)
            .map_or(StyleId::DEFAULT, |c| c.style))
    }

    /// Sets a cell from what a person typed, as Excel reads it: a formula
    /// after `=`, a number (setting a percent, thousands or date format
    /// when the cell has none), a logical value, an error, text after a
    /// leading `'`, or text. Empty text clears the content.
    pub fn set_input(&mut self, sheet: SheetId, at: CellRef, text: &str) -> Result<(), EditError> {
        match parse_input(text) {
            Input::Formula(formula) => self.set_formula(sheet, at, &formula),
            Input::Value(value) => self.set_value(sheet, at, value),
            Input::Formatted(value, code) => {
                let style_id = self.style_of(sheet, at)?;
                let style = self.wb.style(style_id).clone();
                let style = if style.number_format.is_none() {
                    self.add_style(style.with_format(code))?
                } else {
                    style_id
                };
                self.set_cell(
                    sheet,
                    at,
                    Cell {
                        content: CellContent::Value(value),
                        style,
                    },
                )
            }
        }
    }

    /// Sets a cell's value, keeping its style.
    pub fn set_value(
        &mut self,
        sheet: SheetId,
        at: CellRef,
        value: Value,
    ) -> Result<(), EditError> {
        if let Value::Number(n) = value
            && !n.is_finite()
        {
            return Err(EditError::Invalid("数值必须是有限的数。"));
        }
        if matches!(&value, Value::Text(t) if t.chars().count() > 32_767) {
            return Err(EditError::Invalid("一个单元格最多容纳 32767 个字符。"));
        }
        let style = self.style_of(sheet, at)?;
        self.set_cell(
            sheet,
            at,
            Cell {
                content: CellContent::Value(value),
                style,
            },
        )
    }

    /// Sets a cell's formula, given with or without its `=`, keeping its
    /// style. The formula is kept in Kernova's own spelling (function names
    /// in upper case, no spaces). A formula that is not valid is refused;
    /// one with a function Kernova does not know gives `#NAME?`.
    pub fn set_formula(
        &mut self,
        sheet: SheetId,
        at: CellRef,
        text: &str,
    ) -> Result<(), EditError> {
        let expr = parse(text).map_err(|error| EditError::InvalidFormula(error.to_string()))?;
        let cached = if expr.is_supported() {
            Value::Empty
        } else {
            Value::Error(CellError::Name)
        };
        let style = self.style_of(sheet, at)?;
        self.set_cell(
            sheet,
            at,
            Cell {
                content: CellContent::Formula {
                    text: expr.to_text(),
                    cached,
                },
                style,
            },
        )
    }

    /// Adds a style to the workbook, or finds the same one, and returns
    /// its id.
    pub fn add_style(&mut self, style: CellStyle) -> Result<StyleId, EditError> {
        let style = style.repaired();
        if let Some(index) = self.wb.styles.iter().position(|s| *s == style) {
            return Ok(StyleId(index as u32));
        }
        let id = StyleId(self.wb.styles.len() as u32);
        self.push(Step::AddStyle {
            id,
            style: Box::new(style),
        })?;
        Ok(id)
    }

    /// Places of a range to change: every cell, or for a very large range
    /// only the cells that exist.
    fn places(&self, sheet: SheetId, range: CellRange) -> Result<Vec<CellRef>, EditError> {
        Tx::check_range(range)?;
        let data = self.sheet(sheet)?;
        Ok(if range.len() > MAX_DENSE {
            data.cells
                .keys()
                .copied()
                .filter(|at| range.contains(*at))
                .collect()
        } else {
            range.iter().collect()
        })
    }

    /// Gives every cell of a range a style. In a range of more than a
    /// million cells, only cells that exist are styled.
    pub fn set_style(
        &mut self,
        sheet: SheetId,
        range: CellRange,
        style: CellStyle,
    ) -> Result<(), EditError> {
        let id = self.add_style(style)?;
        for at in self.places(sheet, range)? {
            let mut cell = self
                .sheet(sheet)?
                .cells
                .get(&at)
                .cloned()
                .unwrap_or_default();
            cell.style = id;
            self.set_cell(sheet, at, cell)?;
        }
        Ok(())
    }

    /// Changes the style of every cell of a range, such as making it bold.
    pub fn update_style(
        &mut self,
        sheet: SheetId,
        range: CellRange,
        f: impl Fn(&mut CellStyle),
    ) -> Result<(), EditError> {
        for at in self.places(sheet, range)? {
            let mut cell = self
                .sheet(sheet)?
                .cells
                .get(&at)
                .cloned()
                .unwrap_or_default();
            let mut style = self.wb.style(cell.style).clone();
            f(&mut style);
            cell.style = self.add_style(style)?;
            self.set_cell(sheet, at, cell)?;
        }
        Ok(())
    }

    /// Removes the cells of a range, content and style.
    pub fn clear(&mut self, sheet: SheetId, range: CellRange) -> Result<(), EditError> {
        Tx::check_range(range)?;
        let places: Vec<CellRef> = self
            .sheet(sheet)?
            .cells
            .keys()
            .copied()
            .filter(|at| range.contains(*at))
            .collect();
        for at in places {
            self.set_cell(sheet, at, Cell::default())?;
        }
        Ok(())
    }

    /// Clears the content of a range's cells, keeping their styles.
    pub fn clear_contents(&mut self, sheet: SheetId, range: CellRange) -> Result<(), EditError> {
        Tx::check_range(range)?;
        let places: Vec<(CellRef, StyleId)> = self
            .sheet(sheet)?
            .cells
            .iter()
            .filter(|(at, _)| range.contains(**at))
            .map(|(at, cell)| (*at, cell.style))
            .collect();
        for (at, style) in places {
            self.set_cell(
                sheet,
                at,
                Cell {
                    content: CellContent::default(),
                    style,
                },
            )?;
        }
        Ok(())
    }

    pub fn insert_rows(&mut self, sheet: SheetId, at: u32, count: u32) -> Result<(), EditError> {
        self.shift(sheet, Axis::Rows, at, i64::from(count))
    }

    pub fn delete_rows(&mut self, sheet: SheetId, at: u32, count: u32) -> Result<(), EditError> {
        self.shift(sheet, Axis::Rows, at, -i64::from(count))
    }

    pub fn insert_columns(&mut self, sheet: SheetId, at: u32, count: u32) -> Result<(), EditError> {
        self.shift(sheet, Axis::Cols, at, i64::from(count))
    }

    pub fn delete_columns(&mut self, sheet: SheetId, at: u32, count: u32) -> Result<(), EditError> {
        self.shift(sheet, Axis::Cols, at, -i64::from(count))
    }

    /// Inserts or deletes rows or columns, moving cells, merges, sizes and
    /// every formula's references, on every sheet. References into deleted
    /// cells become `#REF!`.
    fn shift(&mut self, sheet: SheetId, axis: Axis, at: u32, count: i64) -> Result<(), EditError> {
        let index = self.index(sheet)?;
        let max = if axis == Axis::Rows {
            MAX_ROWS
        } else {
            MAX_COLS
        };
        if count == 0 {
            return Ok(());
        }
        if at >= max
            || (count < 0 && i64::from(at) - count > i64::from(max))
            || count.abs() > i64::from(max)
        {
            return Err(EditError::Invalid("要插入或删除的行列超出了工作表的范围。"));
        }
        let name = self.wb.sheets[index].name().to_owned();
        let shift = Shift {
            sheet: &name,
            axis,
            at,
            count,
        };
        let coord = |at: &CellRef| if axis == Axis::Rows { at.row } else { at.col };
        if count > 0
            && self.wb.sheets[index].cells.iter().any(|(place, cell)| {
                !cell.is_blank() && i64::from(coord(place)) + count >= i64::from(max)
            })
        {
            return Err(EditError::Invalid(
                "插入后会有单元格被推出工作表的边界，请先清除最后几行或几列。",
            ));
        }
        let mut replacements = Vec::new();
        for (j, old) in self.wb.sheets.iter().enumerate() {
            let mut new = old.clone();
            let mut changed = false;
            if j == index {
                changed = true;
                new.cells = old
                    .cells
                    .iter()
                    .filter_map(|(place, cell)| {
                        let moved = shift.one(coord(place))?;
                        let place = if axis == Axis::Rows {
                            CellRef::new(moved, place.col)
                        } else {
                            CellRef::new(place.row, moved)
                        };
                        Some((place, cell.clone()))
                    })
                    .collect();
                let sizes = if axis == Axis::Rows {
                    &mut new.props.rows
                } else {
                    &mut new.props.columns
                };
                *sizes = sizes
                    .iter()
                    .filter_map(|(i, size)| Some((shift.one(*i)?, *size)))
                    .collect::<BTreeMap<_, _>>();
                new.props.merges = new
                    .props
                    .merges
                    .iter()
                    .filter_map(|merge| {
                        let (lo, hi) = if axis == Axis::Rows {
                            (merge.start.row, merge.end.row)
                        } else {
                            (merge.start.col, merge.end.col)
                        };
                        let (lo, hi) = shift.pair(lo, hi)?;
                        let range = if axis == Axis::Rows {
                            CellRange::new(
                                CellRef::new(lo, merge.start.col),
                                CellRef::new(hi, merge.end.col),
                            )
                        } else {
                            CellRange::new(
                                CellRef::new(merge.start.row, lo),
                                CellRef::new(merge.end.row, hi),
                            )
                        };
                        (range.len() > 1).then_some(range)
                    })
                    .collect();
            }
            let own = new.props.name.clone();
            for cell in new.cells.values_mut() {
                if let CellContent::Formula { text, .. } = &mut cell.content
                    && let Some(adjusted) = shift_formula(text, &own, &shift)
                {
                    *text = adjusted;
                    changed = true;
                }
            }
            if changed && new != *old {
                replacements.push((Box::new(old.clone()), Box::new(new)));
            }
        }
        for (old, new) in replacements {
            self.push(Step::ReplaceSheet { old, new })?;
        }
        Ok(())
    }

    /// Adds a sheet, named `Sheet<n>` if `name` is `None`, at `index` or at
    /// the end, and returns its id.
    pub fn add_sheet(
        &mut self,
        name: Option<&str>,
        index: Option<usize>,
    ) -> Result<SheetId, EditError> {
        let name = match name {
            Some(name) => {
                self.check_name(name, None)?;
                name.to_owned()
            }
            None => self.wb.free_name(),
        };
        let index = index.unwrap_or(self.wb.sheets.len());
        if index > self.wb.sheets.len() {
            return Err(EditError::InvalidIndex(index));
        }
        let id = SheetId(self.wb.next_sheet_id);
        let sheet = Sheet {
            id,
            props: SheetProps {
                name,
                ..SheetProps::default()
            },
            cells: BTreeMap::new(),
        };
        self.push(Step::ReplaceSheets {
            index,
            removed: Vec::new(),
            inserted: vec![sheet],
        })?;
        Ok(id)
    }

    fn check_name(&self, name: &str, except: Option<SheetId>) -> Result<(), EditError> {
        if !is_valid_sheet_name(name) {
            return Err(EditError::InvalidSheetName(name.to_owned()));
        }
        if self
            .wb
            .sheets
            .iter()
            .any(|s| Some(s.id) != except && same_sheet_name(s.name(), name))
        {
            return Err(EditError::DuplicateSheetName(name.to_owned()));
        }
        Ok(())
    }

    fn update_props(
        &mut self,
        sheet: SheetId,
        f: impl FnOnce(&mut SheetProps) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let old = self.sheet(sheet)?.props.clone();
        let mut new = old.clone();
        f(&mut new)?;
        if new == old {
            return Ok(());
        }
        self.push(Step::SetSheetProps {
            sheet,
            old: Box::new(old),
            new: Box::new(new),
        })
    }

    /// Renames a sheet, rewriting the references to it in every formula.
    pub fn rename_sheet(&mut self, sheet: SheetId, name: &str) -> Result<(), EditError> {
        self.check_name(name, Some(sheet))?;
        let old_name = self.sheet(sheet)?.name().to_owned();
        if old_name == name {
            return Ok(());
        }
        self.update_props(sheet, |props| {
            props.name = name.to_owned();
            Ok(())
        })?;
        self.rewrite_formulas(|text| rename_in_formula(text, &old_name, name))
    }

    fn rewrite_formulas(&mut self, f: impl Fn(&str) -> Option<String>) -> Result<(), EditError> {
        let mut changes = Vec::new();
        for sheet in &self.wb.sheets {
            for (at, cell) in &sheet.cells {
                if let CellContent::Formula { text, cached } = &cell.content
                    && let Some(new_text) = f(text)
                {
                    let mut new = cell.clone();
                    new.content = CellContent::Formula {
                        text: new_text,
                        cached: cached.clone(),
                    };
                    changes.push((sheet.id, *at, new));
                }
            }
        }
        for (sheet, at, cell) in changes {
            self.set_cell(sheet, at, cell)?;
        }
        Ok(())
    }

    /// Deletes a sheet. References to it in other sheets' formulas become
    /// `#REF!`. The last sheet, or the last visible one, cannot be deleted.
    pub fn delete_sheet(&mut self, sheet: SheetId) -> Result<(), EditError> {
        let index = self.index(sheet)?;
        if self.wb.sheets.len() == 1 {
            return Err(EditError::LastSheet);
        }
        let target = &self.wb.sheets[index];
        if !target.props.hidden && self.wb.sheets.iter().filter(|s| !s.props.hidden).count() == 1 {
            return Err(EditError::LastVisibleSheet);
        }
        let name = target.name().to_owned();
        if self.wb.active == sheet {
            let next = self
                .wb
                .sheets
                .iter()
                .enumerate()
                .filter(|(i, s)| *i != index && !s.props.hidden)
                .min_by_key(|(i, _)| i.abs_diff(index))
                .map(|(_, s)| s.id)
                .expect("a visible sheet remains");
            self.set_active(next)?;
        }
        self.rewrite_formulas(|text| delete_sheet_in_formula(text, &name))?;
        let index = self.index(sheet)?;
        let removed = vec![self.wb.sheets[index].clone()];
        self.push(Step::ReplaceSheets {
            index,
            removed,
            inserted: Vec::new(),
        })
    }

    /// Moves a sheet to `index` among the sheets.
    pub fn move_sheet(&mut self, sheet: SheetId, index: usize) -> Result<(), EditError> {
        let from = self.index(sheet)?;
        if index >= self.wb.sheets.len() {
            return Err(EditError::InvalidIndex(index));
        }
        if from == index {
            return Ok(());
        }
        let moved = self.wb.sheets[from].clone();
        self.push(Step::ReplaceSheets {
            index: from,
            removed: vec![moved.clone()],
            inserted: Vec::new(),
        })?;
        self.push(Step::ReplaceSheets {
            index,
            removed: Vec::new(),
            inserted: vec![moved],
        })
    }

    pub fn set_sheet_hidden(&mut self, sheet: SheetId, hidden: bool) -> Result<(), EditError> {
        if hidden {
            let visible = self
                .wb
                .sheets
                .iter()
                .filter(|s| !s.props.hidden && s.id != sheet)
                .count();
            if visible == 0 {
                return Err(EditError::LastVisibleSheet);
            }
        }
        self.update_props(sheet, |props| {
            props.hidden = hidden;
            Ok(())
        })?;
        if hidden && self.wb.active == sheet {
            let next = self
                .wb
                .sheets
                .iter()
                .find(|s| !s.props.hidden)
                .map(|s| s.id)
                .expect("a visible sheet remains");
            self.set_active(next)?;
        }
        Ok(())
    }

    pub fn set_tab_color(&mut self, sheet: SheetId, color: Option<Color>) -> Result<(), EditError> {
        self.update_props(sheet, |props| {
            props.tab_color = color;
            Ok(())
        })
    }

    /// Merges a range. Merges it overlaps are undone first, and only the
    /// top left cell keeps its content, as in Excel.
    pub fn merge(&mut self, sheet: SheetId, range: CellRange) -> Result<(), EditError> {
        Tx::check_range(range)?;
        if range.len() < 2 {
            return Err(EditError::Invalid("合并区域至少要有两个单元格。"));
        }
        if range.len() > MAX_DENSE {
            return Err(EditError::Invalid("合并区域太大。"));
        }
        let others: Vec<(CellRef, StyleId)> = self
            .sheet(sheet)?
            .cells
            .iter()
            .filter(|(at, cell)| {
                range.contains(**at)
                    && **at != range.start
                    && !matches!(cell.content, CellContent::Value(Value::Empty))
            })
            .map(|(at, cell)| (*at, cell.style))
            .collect();
        for (at, style) in others {
            self.set_cell(
                sheet,
                at,
                Cell {
                    content: CellContent::default(),
                    style,
                },
            )?;
        }
        self.update_props(sheet, |props| {
            props.merges.retain(|m| !m.intersects(&range));
            props.merges.push(range);
            Ok(())
        })
    }

    /// Undoes the merges that overlap a range.
    pub fn unmerge(&mut self, sheet: SheetId, range: CellRange) -> Result<(), EditError> {
        Tx::check_range(range)?;
        self.update_props(sheet, |props| {
            props.merges.retain(|m| !m.intersects(&range));
            Ok(())
        })
    }

    /// Sets a column's width in characters, or the default for `None`.
    pub fn set_column_width(
        &mut self,
        sheet: SheetId,
        col: u32,
        width: Option<f64>,
    ) -> Result<(), EditError> {
        if col >= MAX_COLS {
            return Err(EditError::InvalidIndex(col as usize));
        }
        if width.is_some_and(|w| !w.is_finite() || !(0.0..=MAX_COLUMN_WIDTH).contains(&w)) {
            return Err(EditError::Invalid("列宽须在 0 到 255 个字符之间。"));
        }
        self.update_props(sheet, |props| {
            match width {
                Some(w) => props.columns.insert(col, w),
                None => props.columns.remove(&col),
            };
            Ok(())
        })
    }

    /// Sets a row's height in points, or the default for `None`.
    pub fn set_row_height(
        &mut self,
        sheet: SheetId,
        row: u32,
        height: Option<f64>,
    ) -> Result<(), EditError> {
        if row >= MAX_ROWS {
            return Err(EditError::InvalidIndex(row as usize));
        }
        if height.is_some_and(|h| !h.is_finite() || !(0.0..=MAX_ROW_HEIGHT).contains(&h)) {
            return Err(EditError::Invalid("行高须在 0 到 409 磅之间。"));
        }
        self.update_props(sheet, |props| {
            match height {
                Some(h) => props.rows.insert(row, h),
                None => props.rows.remove(&row),
            };
            Ok(())
        })
    }

    /// Freezes the rows above and the columns left of `at`; `None` or `A1`
    /// unfreezes.
    pub fn freeze(&mut self, sheet: SheetId, at: Option<CellRef>) -> Result<(), EditError> {
        if let Some(at) = at {
            Tx::check(at)?;
        }
        let at = at.filter(|at| *at != CellRef::new(0, 0));
        self.update_props(sheet, |props| {
            props.frozen = at;
            Ok(())
        })
    }

    /// Copies a cell to another place, its formula's relative references
    /// moving with it.
    fn copied(cell: Option<Cell>, rows: i64, cols: i64) -> Cell {
        let Some(mut cell) = cell else {
            return Cell::default();
        };
        if let CellContent::Formula { text, .. } = &mut cell.content
            && let Ok(mut expr) = parse(text)
            && offset_formula(&mut expr, rows, cols)
        {
            *text = expr.to_text();
        }
        cell
    }

    /// Copies a range to another place, top left at `to`, possibly on
    /// another sheet: content, styles and merges, with relative references
    /// moved as Excel's paste does. Empty cells overwrite.
    pub fn copy_range(
        &mut self,
        from_sheet: SheetId,
        from: CellRange,
        to_sheet: SheetId,
        to: CellRef,
    ) -> Result<(), EditError> {
        Tx::check_range(from)?;
        if from.len() > MAX_DENSE {
            return Err(EditError::Invalid("要复制的区域太大。"));
        }
        let end = CellRef::new(to.row + from.rows() - 1, to.col + from.cols() - 1);
        Tx::check(to)?;
        Tx::check(end)?;
        let rows = i64::from(to.row) - i64::from(from.start.row);
        let cols = i64::from(to.col) - i64::from(from.start.col);
        let source = self.sheet(from_sheet)?;
        let cells: Vec<(CellRef, Option<Cell>)> = from
            .iter()
            .map(|at| (at, source.cells.get(&at).cloned()))
            .collect();
        let merges: Vec<CellRange> = source
            .props
            .merges
            .iter()
            .copied()
            .filter(|m| from.contains(m.start) && from.contains(m.end))
            .collect();
        self.sheet(to_sheet)?;
        for (at, cell) in cells {
            let target = at.offset(rows, cols).ok_or(EditError::OutOfRange(at))?;
            self.set_cell(to_sheet, target, Tx::copied(cell, rows, cols))?;
        }
        let dest = CellRange::new(to, end);
        self.update_props(to_sheet, |props| {
            props.merges.retain(|m| !m.intersects(&dest));
            for merge in merges {
                let start = merge
                    .start
                    .offset(rows, cols)
                    .expect("inside the destination");
                let end = merge
                    .end
                    .offset(rows, cols)
                    .expect("inside the destination");
                props.merges.push(CellRange::new(start, end));
            }
            Ok(())
        })
    }

    /// Fills `to` with copies of `from`, repeated across and down as
    /// Excel's fill handle does, relative references moving with each copy.
    pub fn fill(
        &mut self,
        sheet: SheetId,
        from: CellRange,
        to: CellRange,
    ) -> Result<(), EditError> {
        Tx::check_range(from)?;
        Tx::check_range(to)?;
        if to.len() > MAX_DENSE {
            return Err(EditError::Invalid("要填充的区域太大。"));
        }
        let source = self.sheet(sheet)?;
        let originals: BTreeMap<CellRef, Option<Cell>> = from
            .iter()
            .map(|at| (at, source.cells.get(&at).cloned()))
            .collect();
        for target in to.iter() {
            let row = from.start.row + (target.row.wrapping_sub(to.start.row) % from.rows());
            let col = from.start.col + (target.col.wrapping_sub(to.start.col) % from.cols());
            let origin = CellRef::new(row, col);
            if origin == target {
                continue;
            }
            let rows = i64::from(target.row) - i64::from(origin.row);
            let cols = i64::from(target.col) - i64::from(origin.col);
            let cell = Tx::copied(originals.get(&origin).cloned().flatten(), rows, cols);
            self.set_cell(sheet, target, cell)?;
        }
        Ok(())
    }

    pub fn set_active(&mut self, sheet: SheetId) -> Result<(), EditError> {
        self.index(sheet)?;
        if self.wb.active == sheet {
            return Ok(());
        }
        let old = self.wb.active;
        self.push(Step::SetActive { old, new: sheet })
    }

    pub fn set_meta(&mut self, meta: Metadata) -> Result<(), EditError> {
        if self.wb.meta == meta {
            return Ok(());
        }
        let old = Box::new(self.wb.meta.clone());
        self.push(Step::SetMeta {
            old,
            new: Box::new(meta),
        })
    }
}

/// Whether formula text is one Kernova evaluates (parses, and uses only
/// functions it knows).
pub fn is_evaluable(text: &str) -> bool {
    evaluable(text).is_some()
}

/// A formula in Kernova's spelling, or `None` if it does not parse.
pub fn normalize_formula(text: &str) -> Option<String> {
    parse(text).ok().map(|expr: Expr| expr.to_text())
}
