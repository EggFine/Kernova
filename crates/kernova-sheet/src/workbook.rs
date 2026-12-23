//! The workbook: its sheets, shared styles and active sheet.

use crate::calc::spill::Spills;
use crate::calc::{Calculation, Engine, Kept, KeptSpill, Parts};
use crate::changes::Changes;
use crate::error::InvalidWorkbook;
use crate::format::Dates;
use crate::formula::{Expr, FileArray, FileFormula, Names};
use crate::objects::Objects;
use crate::sheet::{
    MAX_COLUMN_WIDTH, MAX_ROW_HEIGHT, MOST_SHEET_NAME, is_valid_sheet_name, same_sheet_name,
};
use crate::trail::Trail;
use crate::{
    Cell, CellContent, CellRange, CellRef, CellStyle, Cells, Change, Object, ObjectId, Sheet,
    SheetId, SheetProps, StyleId, Value,
};
use kernova_document::{ImageData, ImageId, Metadata, SourceFile};
use kernova_theme::Theme;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// A Kernova workbook.
///
/// Read it through the accessors and change it through
/// [`Workbook::edit`](crate::Workbook::edit). It always has at least one
/// sheet, at least one of them visible; sheet ids and names (ignoring
/// case) are unique, and style 0 is the one cells have that name no other.
/// Formula values are
/// recalculated after every edit.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "WorkbookData")]
pub struct Workbook {
    pub(crate) meta: Metadata,
    #[serde(skip_serializing_if = "Theme::is_default")]
    pub(crate) theme: Theme,
    pub(crate) sheets: Vec<Sheet>,
    pub(crate) styles: Vec<CellStyle>,
    pub(crate) active: SheetId,
    /// 定义的名称, by the name in upper case.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) names: BTreeMap<String, DefinedName>,
    #[serde(default, skip_serializing_if = "Calculation::is_default")]
    pub(crate) calculation: Calculation,
    /// The pictures objects show.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) images: BTreeMap<ImageId, ImageData>,
    #[serde(skip)]
    pub(crate) next_sheet_id: u64,
    #[serde(skip)]
    pub(crate) next_object_id: u64,
    /// The file the workbook came from, and how its cells have moved since.
    #[serde(skip)]
    pub(crate) source: Option<SourceFile>,
    #[serde(skip)]
    pub(crate) trail: Trail,
    /// What the formulas are calculated with, and what they spill.
    #[serde(
        rename = "results",
        skip_serializing_if = "Engine::is_found_again",
        serialize_with = "Engine::write_results"
    )]
    pub(crate) engine: Engine,
}

/// A name the workbook defines, as Excel's 定义名称: what it refers to is
/// formula text, without the `=`, its references naming their sheets:
/// `销售!$B$2:$B$5`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefinedName {
    pub name: String,
    pub refers_to: String,
}

/// Whether Excel takes `name` for a defined name: a letter, `_` or `\`
/// first, then letters, digits, `_`, `.` or `\`, at most 255 characters,
/// and nothing that reads as a cell (`A1`, `R1C1`) or as `TRUE` or
/// `FALSE`.
pub fn is_valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if name.chars().count() > 255
        || !(first.is_alphabetic() || first == '_' || first == '\\')
        || !chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '\\'))
    {
        return false;
    }
    let upper = name.to_uppercase();
    if matches!(upper.as_str(), "R" | "C" | "TRUE" | "FALSE") {
        return false;
    }
    if name.parse::<CellRef>().is_ok() {
        return false;
    }
    // R1C1, R2, C3.
    let rc = |text: &str| {
        let text = text.strip_prefix('R').map_or(text, |rest| {
            rest.trim_start_matches(|c: char| c.is_ascii_digit())
        });
        let text = text.strip_prefix('C').map_or(text, |rest| {
            rest.trim_start_matches(|c: char| c.is_ascii_digit())
        });
        text.is_empty()
    };
    !(upper.starts_with(['R', 'C']) && rc(&upper))
}

impl PartialEq for Workbook {
    fn eq(&self, other: &Self) -> bool {
        self.meta == other.meta
            && self.theme == other.theme
            && self.sheets == other.sheets
            && self.styles == other.styles
            && self.active == other.active
            && self.names == other.names
            && self.calculation == other.calculation
            && self.images == other.images
    }
}

impl Default for Workbook {
    fn default() -> Self {
        Workbook::new()
    }
}

impl Workbook {
    /// A workbook with one empty sheet, `Sheet1`.
    pub fn new() -> Self {
        let mut builder = WorkbookBuilder::new();
        builder.sheet(
            SheetProps {
                name: "Sheet1".into(),
                ..SheetProps::default()
            },
            BTreeMap::new(),
        );
        builder.build()
    }

    pub fn builder() -> WorkbookBuilder {
        WorkbookBuilder::new()
    }

    pub fn meta(&self) -> &Metadata {
        &self.meta
    }

    pub fn sheets(&self) -> &[Sheet] {
        &self.sheets
    }

    /// The Excel file the workbook came from, if any, for saving into it.
    pub fn source(&self) -> Option<&SourceFile> {
        self.source.as_ref()
    }

    /// Says which Excel file holds the workbook as it is now, or that none
    /// does. Its cells are followed from here on.
    pub fn set_source(&mut self, source: Option<SourceFile>) {
        self.source = source;
        self.trail = Trail::default();
    }

    /// Says which Excel file the workbook was before the edits in `trail`,
    /// as [`Workbook::source`] and [`Workbook::trail`] had them. Gives
    /// `false`, and sets nothing, for a trail that no edits can have left.
    pub fn restore_source(&mut self, source: SourceFile, trail: Vec<Change>) -> bool {
        if !trail.iter().all(Change::is_possible) {
            return false;
        }
        self.source = Some(source);
        self.trail = trail.into();
        true
    }

    /// The edits that moved cells since the workbook was as its source has
    /// it, first to last. An undo takes them back.
    pub fn trail(&self) -> &[Change] {
        self.trail.changes()
    }

    /// Sets which cell format of its source each style started as, by the
    /// style's id, once the source is another file than the one it was
    /// read from.
    pub fn set_file_formats(&mut self, formats: impl Fn(StyleId) -> Option<u32>) {
        for (index, style) in self.styles.iter_mut().enumerate().skip(1) {
            style.file_format = formats(StyleId(index as u32));
        }
    }

    /// The same for one cell, whose format in the source is not the one
    /// that its style started as.
    pub fn set_cell_format(&mut self, sheet: SheetId, at: CellRef, format: u32) {
        let Some(owner) = self
            .sheets
            .iter_mut()
            .find(|known| known.id == sheet)
            .filter(|sheet| sheet.cell(at).is_some())
        else {
            return;
        };
        let id = owner.cell(at).map_or(StyleId::DEFAULT, |cell| cell.style);
        let mut style = self.styles[id.0 as usize].clone();
        style.file_format = Some(format);
        let known = self.styles.iter().position(|known| *known == style);
        let id = StyleId(known.unwrap_or(self.styles.len()) as u32);
        owner.cells.update(&at, |cell| cell.style = id);
        if known.is_none() {
            self.styles.push(style);
        }
    }

    pub fn sheet(&self, id: SheetId) -> Option<&Sheet> {
        self.sheets.iter().find(|sheet| sheet.id == id)
    }

    /// The sheet with a name, ignoring case.
    pub fn sheet_by_name(&self, name: &str) -> Option<&Sheet> {
        self.sheets
            .iter()
            .find(|sheet| same_sheet_name(sheet.name(), name))
    }

    pub fn sheet_index(&self, id: SheetId) -> Option<usize> {
        self.sheets.iter().position(|sheet| sheet.id == id)
    }

    /// The sheet shown when the workbook opens.
    pub fn active(&self) -> SheetId {
        self.active
    }

    /// The shared styles; cells name them by [`StyleId`].
    pub fn styles(&self) -> &[CellStyle] {
        &self.styles
    }

    /// A style, or the default style for an id the workbook does not have.
    pub fn style(&self, id: StyleId) -> &CellStyle {
        self.styles.get(id.0 as usize).unwrap_or(&self.styles[0])
    }

    /// The style a cell has.
    pub fn cell_style(&self, sheet: SheetId, at: CellRef) -> &CellStyle {
        let id = self
            .sheet(sheet)
            .and_then(|s| s.cell(at))
            .map_or(StyleId::DEFAULT, |cell| cell.style);
        self.style(id)
    }

    /// What a cell shows: its value, its formula's value for a formula, or
    /// what a formula has spilled over it.
    pub fn value(&self, sheet: SheetId, at: CellRef) -> Value {
        let Some(index) = self.sheet_index(sheet) else {
            return Value::Empty;
        };
        match self.sheets[index].cell(at).map(Cell::computed) {
            None | Some(Value::Empty) => self
                .engine
                .spills()
                .over(index, at)
                .map_or(Value::Empty, |spill| spill.value(at)),
            Some(value) => value.clone(),
        }
    }

    /// A cell's value as its number format shows it.
    pub fn display(&self, sheet: SheetId, at: CellRef) -> String {
        let value = self.value(sheet, at);
        if value.is_empty() {
            return String::new();
        }
        let _dates = self.dates();
        crate::format::format_value(&value, self.cell_style(sheet, at).format_code())
    }

    /// What editing a cell starts from: its formula with its `=`, or
    /// [what gives its value](crate::typed_text) typed there again.
    pub fn typed(&self, sheet: SheetId, at: CellRef) -> String {
        let _dates = self.dates();
        match self.sheet(sheet).and_then(|sheet| sheet.cell(at)) {
            Some(cell) => match &cell.content {
                CellContent::Formula { text, .. } => format!("={text}"),
                CellContent::Value(value) => {
                    crate::typed_text(value, self.style(cell.style).format_code())
                }
            },
            None => String::new(),
        }
    }

    /// The range a formula has spilled its values over that a cell is part
    /// of, if it is; the formula is in the range's first cell.
    pub fn spill_at(&self, sheet: SheetId, at: CellRef) -> Option<CellRange> {
        let index = self.sheet_index(sheet)?;
        Some(self.engine.spills().over(index, at)?.range)
    }

    /// The ranges the formulas of a sheet have spilled over.
    pub fn spills(&self, sheet: SheetId) -> impl Iterator<Item = CellRange> + '_ {
        self.sheet_index(sheet)
            .into_iter()
            .flat_map(|index| self.engine.spills().on(index))
            .map(|(_, spill)| spill.range)
    }

    /// Everything a sheet shows, row by row: the cells that hold something,
    /// with the values of their formulas, and what formulas have spilled.
    pub fn filled(&self, sheet: SheetId) -> impl Iterator<Item = (CellRef, Cow<'_, Value>)> + '_ {
        let end = CellRef::new(crate::MAX_ROWS - 1, crate::MAX_COLS - 1);
        self.filled_in(sheet, CellRange::new(CellRef::new(0, 0), end))
    }

    /// As [`filled`](Workbook::filled), of a range.
    pub fn filled_in(
        &self,
        sheet: SheetId,
        range: CellRange,
    ) -> impl Iterator<Item = (CellRef, Cow<'_, Value>)> + '_ {
        let index = self.sheet_index(sheet);
        let cells = index
            .into_iter()
            .flat_map(move |index| self.sheets[index].cells.range(range))
            .map(|(at, cell)| (at, cell.computed()))
            .filter(|(_, value)| !value.is_empty())
            .map(|(at, value)| (at, Cow::Borrowed(value)));
        let mut spilled: Vec<(CellRef, Cow<'_, Value>)> = index
            .into_iter()
            .flat_map(|index| self.engine.spills().on(index))
            .flat_map(|(from, spill)| {
                let cells = spill.range.shared(range).into_iter();
                let cells = cells.flat_map(|part| part.iter());
                cells
                    .filter(move |at| *at != from)
                    .map(|at| (at, Cow::Owned(spill.value(at))))
            })
            .collect();
        spilled.sort_unstable_by_key(|(at, _)| *at);
        let (mut cells, mut spilled) = (cells.peekable(), spilled.into_iter().peekable());
        std::iter::from_fn(move || match (cells.peek(), spilled.peek()) {
            (Some((a, _)), Some((b, _))) if b < a => spilled.next(),
            (Some(_), _) => cells.next(),
            (None, _) => spilled.next(),
        })
    }

    /// The smallest range with everything on a sheet in it, merged cells and
    /// what formulas have spilled included.
    pub fn used_range(&self, sheet: SheetId) -> Option<CellRange> {
        let cells = self.sheet(sheet)?.used_range();
        cells
            .into_iter()
            .chain(self.spills(sheet))
            .reduce(CellRange::around)
    }

    /// Recalculates every formula, as Ctrl+Alt+F9 does in Excel. Edits
    /// recalculate what depends on them by themselves.
    pub fn recalculate(&mut self) {
        self.with_engine(Engine::recalculate);
    }

    /// Recalculates what depends on what an edit did.
    pub(crate) fn recalculate_after(&mut self, changes: Changes) {
        if !changes.is_empty() {
            self.with_engine(|engine, parts| engine.update(parts, &changes));
        }
        #[cfg(test)]
        crate::changes::LAST.set(changes);
    }

    fn parts(&mut self) -> Parts<'_> {
        Parts {
            sheets: &mut self.sheets,
            names: &self.names,
            styles: &self.styles,
            options: self.calculation,
        }
    }

    fn with_engine<T>(&mut self, f: impl FnOnce(&mut Engine, &mut Parts) -> T) -> T {
        let _dates = self.dates();
        let mut engine = std::mem::take(&mut self.engine);
        let result = f(&mut engine, &mut self.parts());
        self.engine = engine;
        result
    }

    /// 计算选项: when formulas are calculated and what becomes of those in
    /// circles.
    pub fn calculation(&self) -> Calculation {
        self.calculation
    }

    /// Until what it gives is dropped, dates on this thread are those of
    /// this workbook, which may count its days from 1904. The workbook sees
    /// to it itself: this is for what formats or reads values without it.
    pub fn dates(&self) -> Dates {
        Dates::from_1904(self.calculation.from_1904)
    }

    /// Changes 计算选项. As in Excel this is no edit and is not undone.
    pub fn set_calculation(&mut self, options: Calculation) {
        let (before, now) = (self.calculation, options.sound());
        self.calculation = now;
        self.engine.by_hand = now.manual;
        let circles = (before.iterate, before.iterations, before.least_change)
            != (now.iterate, now.iterations, now.least_change);
        // Every date is another day now.
        let dates = before.from_1904 != now.from_1904;
        if dates || !now.manual && (self.engine.stale || circles) {
            self.recalculate();
        }
    }

    /// Whether something waits to be calculated, as it may with 手动.
    pub fn is_stale(&self) -> bool {
        self.engine.stale
    }

    /// 开始计算 (F9): calculates what waits, and what gives something else
    /// each time.
    pub fn calculate(&mut self) {
        if self.engine.stale {
            self.recalculate();
        } else {
            self.with_engine(Engine::refresh);
        }
    }

    /// 计算工作表 (Shift+F9): calculates the formulas of one sheet from what
    /// the other sheets last gave.
    pub fn calculate_sheet(&mut self, sheet: SheetId) {
        if let Some(index) = self.sheet_index(sheet) {
            self.with_engine(|engine, parts| engine.recalculate_sheet(parts, index));
        }
    }

    /// 循环引用: the first formula that goes round in a circle, if one does.
    pub fn circle(&self) -> Option<(SheetId, CellRef)> {
        let (sheet, at) = self.engine.circle()?;
        Some((self.sheets.get(sheet)?.id, at))
    }

    /// The formulas that may give something else each time they are
    /// calculated: those that tell the time or draw lots, those that go
    /// round in circles, and what depends on either.
    pub fn wavering(&self) -> BTreeSet<(SheetId, CellRef)> {
        let mut book = self.clone();
        let found = book.with_engine(Engine::wavering);
        let found = found.into_iter();
        found
            .filter_map(|(sheet, at)| Some((self.sheets.get(sheet)?.id, at)))
            .collect()
    }

    /// Has formulas take one of the values they give, and tells which: all
    /// that spill or would and are not in `several`.
    fn take_one_value_each(
        &mut self,
        several: &BTreeSet<(usize, CellRef)>,
    ) -> Vec<(usize, CellRef)> {
        let mut found = Vec::new();
        loop {
            let spills = self.engine.spills().all();
            let new: Vec<(usize, CellRef)> = spills
                .filter(|(sheet, at)| {
                    let cell = self.sheets[*sheet].cell(*at);
                    cell.is_some_and(|cell| cell.fills().is_none())
                        && !several.contains(&(*sheet, *at))
                })
                .collect();
            if new.is_empty() {
                return found;
            }
            self.take_one_value(&new);
            let mut changes = Changes::default();
            let cells = new.iter().map(|(sheet, at)| (self.sheets[*sheet].id, *at));
            changes.cells.extend(cells);
            self.recalculate_after(changes);
            found.extend(new);
        }
    }

    fn take_one_value(&mut self, cells: &[(usize, CellRef)]) {
        for (sheet, at) in cells {
            self.sheets[*sheet].cells.update(at, |cell| {
                if let CellContent::Formula { text, .. } = &mut cell.content {
                    *text = crate::formula::one_value(text);
                }
            });
        }
    }

    /// Shows what the formulas gave when they were last calculated.
    fn adopt(&mut self, kept: Kept) {
        self.with_engine(|engine, parts| engine.adopt(parts, kept));
    }

    /// Whether Kernova can read everything in a formula: every function, and
    /// what the names in it refer to. One that uses the column of a table,
    /// by itself or through a name, keeps the value the file has for it.
    pub(crate) fn works_out(&self, formula: &Expr) -> bool {
        let mut seen = BTreeSet::new();
        let mut waiting = vec![formula.clone()];
        while let Some(formula) = waiting.pop() {
            if !formula.is_supported() {
                return false;
            }
            let mut names = Vec::new();
            formula.visit_names(&mut |name| names.push(name.to_uppercase()));
            for name in names {
                let Some(defined) = self.names.get(&name) else {
                    continue;
                };
                if seen.insert(name) {
                    match crate::formula::parse(&defined.refers_to) {
                        Ok(formula) => waiting.push(formula),
                        Err(_) => return false,
                    }
                }
            }
        }
        true
    }

    /// What a formula gives as if it stood in a cell, without putting it
    /// there: its values row by row, or `None` if Kernova cannot read or
    /// evaluate it. Formulas in cells keep the values they have.
    pub fn evaluate(&self, sheet: SheetId, at: CellRef, formula: &str) -> Option<Vec<Vec<Value>>> {
        let index = self.sheet_index(sheet)?;
        let _dates = self.dates();
        crate::formula::eval::evaluate(
            &self.sheets,
            &self.names,
            &self.styles,
            self.engine.shared_spills(),
            (index, at),
            formula,
        )
    }

    /// The formula of a cell as an Excel file has to hold it.
    pub fn file_formula(&self, sheet: SheetId, at: CellRef) -> Option<FileFormula> {
        let index = self.sheet_index(sheet)?;
        let cell = self.sheets[index].cell(at)?;
        let text = cell.formula_text()?;
        let (text, spills) = match cell.fills() {
            None => crate::formula::to_file(text, &self.names),
            Some(_) => (crate::formula::file_text(text), true),
        };
        let all = self.engine.spills();
        let spill = all.get(index, at);
        let range = spill.map_or(CellRange::cell(at), |spill| spill.range);
        // One that gives several values is one that may, whatever it looks
        // like: Excel would take only the first of them.
        let (text, spills) = match cell.fills() {
            None if !spills && (spill.is_some() || all.is_blocked(index, at)) => {
                (crate::formula::file_text(cell.formula_text()?), true)
            }
            _ => (text, spills),
        };
        // One Kernova cannot calculate stays as it is.
        let kept = cell.fills().filter(|_| !crate::is_evaluable(&text));
        let fixed = self.engine.fills(index, at).or(kept);
        let fixed = fixed.and_then(|extent| extent.from(at));
        let array = match fixed {
            Some(range) => Some(FileArray {
                range,
                dynamic: false,
            }),
            None => spills.then_some(FileArray {
                range,
                dynamic: true,
            }),
        };
        Some(FileFormula { text, array })
    }

    /// Whether nothing two sheets show of what their formulas have spilled
    /// is different.
    pub fn spills_alike(&self, sheet: SheetId, other: &Workbook, there: SheetId) -> bool {
        let (Some(i), Some(j)) = (self.sheet_index(sheet), other.sheet_index(there)) else {
            return false;
        };
        let (ours, theirs) = (self.engine.spills(), other.engine.spills());
        ours.on(i).eq(theirs.on(j))
    }

    /// The formulas on two sheets of which one has not spilled what the
    /// other has.
    pub fn spilled_otherwise(
        &self,
        sheet: SheetId,
        other: &Workbook,
        there: SheetId,
    ) -> Vec<CellRef> {
        let (Some(i), Some(j)) = (self.sheet_index(sheet), other.sheet_index(there)) else {
            return Vec::new();
        };
        let (ours, theirs) = (self.engine.spills(), other.engine.spills());
        let missing = |a: &Spills, i: usize, b: &Spills, j: usize| -> Vec<CellRef> {
            let there = a.on(i).filter(|(at, spill)| b.get(j, *at) != Some(spill));
            there.map(|(at, _)| at).collect()
        };
        let mut found = missing(ours, i, theirs, j);
        found.extend(missing(theirs, j, ours, i));
        found.sort_unstable();
        found.dedup();
        found
    }

    /// The names the workbook defines, by name.
    pub fn names(&self) -> impl Iterator<Item = &DefinedName> {
        self.names.values()
    }

    /// The same, by the name in upper case.
    pub fn defined_names(&self) -> &Names {
        &self.names
    }

    /// A defined name, in any case.
    pub fn defined_name(&self, name: &str) -> Option<&DefinedName> {
        self.names.get(&name.to_uppercase())
    }

    /// The sheet and cells a defined name refers to, where it refers to
    /// one range.
    pub fn name_range(&self, name: &str) -> Option<(SheetId, CellRange)> {
        let defined = self.defined_name(name)?;
        let crate::formula::Expr::Ref(reference) =
            crate::formula::parse(&defined.refers_to).ok()?
        else {
            return None;
        };
        let sheet = reference.sheet.as_deref()?;
        let id = self
            .sheets
            .iter()
            .find(|s| crate::sheet::same_sheet_name(s.name(), sheet))?
            .id;
        let (r0, c0, r1, c1) = reference.area.bounds();
        Some((
            id,
            CellRange::new(CellRef::new(r0, c0), CellRef::new(r1, c1)),
        ))
    }

    pub(crate) fn index_of(&self, id: SheetId) -> Option<usize> {
        self.sheet_index(id)
    }

    /// The first free `Sheet<n>` name.
    pub(crate) fn free_name(&self) -> String {
        (1..)
            .map(|n| format!("Sheet{n}"))
            .find(|name| self.sheet_by_name(name).is_none())
            .expect("some name is free")
    }

    /// What a copy of the sheet `name` is called: `销售 (2)`, and a copy of
    /// that `销售 (3)`.
    pub(crate) fn copy_name(&self, name: &str) -> String {
        let of = name
            .strip_suffix(')')
            .and_then(|name| name.rsplit_once(" ("))
            .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            .map_or(name, |(of, _)| of);
        (2..)
            .map(|n| {
                let end = format!(" ({n})");
                let room = MOST_SHEET_NAME - end.len();
                of.chars().take(room).collect::<String>() + &end
            })
            .find(|name| self.sheet_by_name(name).is_none())
            .expect("some name is free")
    }
}

/// Builds a workbook from parts that may be wrong, as an importer reads
/// them, repairing what the model does not allow.
#[derive(Clone, Debug, Default)]
pub struct WorkbookBuilder {
    meta: Metadata,
    theme: Theme,
    styles: Vec<CellStyle>,
    sheets: Vec<(SheetProps, Cells, Vec<Object>)>,
    active: usize,
    names: BTreeMap<String, DefinedName>,
    calculation: Calculation,
    images: BTreeMap<ImageId, ImageData>,
    /// Which formulas may give several values, by the places of their
    /// sheets; any may unless this is said.
    several: Option<BTreeSet<(usize, CellRef)>>,
    /// What formulas had spilled, by the places of their sheets, where
    /// their values are to be kept.
    results: Option<Vec<(usize, CellRange, Vec<Value>)>>,
}

impl WorkbookBuilder {
    pub fn new() -> Self {
        WorkbookBuilder {
            styles: vec![CellStyle::default()],
            ..WorkbookBuilder::default()
        }
    }

    pub fn meta(&mut self, meta: Metadata) -> &mut Self {
        self.meta = meta;
        self
    }

    /// Sets the theme, which styles can follow.
    pub fn theme(&mut self, theme: Theme) -> &mut Self {
        self.theme = theme;
        self
    }

    /// Sets when formulas are calculated and what becomes of circles.
    pub fn calculation(&mut self, options: Calculation) -> &mut Self {
        self.calculation = options.sound();
        self
    }

    /// Says which formulas of a sheet added may give several values. Every
    /// other in the workbook takes one then, as an ordinary formula of an
    /// Excel file does.
    pub fn several(&mut self, sheet: usize, cells: impl IntoIterator<Item = CellRef>) -> &mut Self {
        let several = self.several.get_or_insert_default();
        several.extend(cells.into_iter().map(|at| (sheet, at)));
        self
    }

    /// Says what formulas of a sheet added had put in the cells around
    /// them: the range each fills, and its values row by row. Where the
    /// workbook is calculated by hand it shows these and the values its
    /// cells have, until someone has it calculated.
    pub fn results(
        &mut self,
        sheet: usize,
        spilled: impl IntoIterator<Item = (CellRange, Vec<Value>)>,
    ) -> &mut Self {
        let results = self.results.get_or_insert_default();
        let spilled = spilled.into_iter();
        results.extend(spilled.map(|(range, values)| (sheet, range, values)));
        self
    }

    /// The names defined so far, by the name in upper case.
    pub fn names(&self) -> &Names {
        &self.names
    }

    /// Defines a name, as a file has it; one Excel would refuse is left
    /// out, and says so.
    pub fn name(&mut self, name: &str, refers_to: &str) -> bool {
        if !is_valid_name(name) {
            return false;
        }
        let refers_to = refers_to.strip_prefix('=').unwrap_or(refers_to).trim();
        self.names.insert(
            name.to_uppercase(),
            DefinedName {
                name: name.to_owned(),
                refers_to: refers_to.to_owned(),
            },
        );
        true
    }

    /// Sets the style of cells that have no other: a file's usual font, and
    /// how it aligns.
    pub fn usual_style(&mut self, style: CellStyle) -> &mut Self {
        self.styles[0] = style.repaired();
        self
    }

    /// Adds a style, or finds the same one already added.
    pub fn style(&mut self, style: CellStyle) -> StyleId {
        let style = style.repaired();
        // One for each format of the file is on its own by definition.
        let shared = style.file_format.is_none();
        if shared && let Some(index) = self.styles.iter().position(|s| *s == style) {
            return StyleId(index as u32);
        }
        self.styles.push(style);
        StyleId(self.styles.len() as u32 - 1)
    }

    /// Adds a sheet and returns its place.
    pub fn sheet(
        &mut self,
        props: SheetProps,
        cells: impl IntoIterator<Item = (CellRef, Cell)>,
    ) -> usize {
        self.sheets
            .push((props, cells.into_iter().collect(), Vec::new()));
        self.sheets.len() - 1
    }

    /// Keeps a picture for objects to show, each once, and gives its id.
    pub fn image(&mut self, image: ImageData) -> ImageId {
        let mut there = self.images.iter();
        if let Some((id, _)) = there.find(|(_, there)| **there == image) {
            return *id;
        }
        let id = ImageId(self.images.len() as u64 + 1);
        self.images.insert(id, image);
        id
    }

    /// Puts an object over the cells of a sheet added so far, by its place,
    /// in front of those it has.
    pub fn object(&mut self, sheet: usize, object: Object) -> &mut Self {
        if let Some((_, _, objects)) = self.sheets.get_mut(sheet) {
            objects.push(object);
        }
        self
    }

    /// Which sheet is active, by place.
    pub fn active(&mut self, index: usize) -> &mut Self {
        self.active = index;
        self
    }

    /// The number format of a style added so far.
    pub fn style_code(&self, id: StyleId) -> Option<String> {
        self.styles
            .get(id.0 as usize)
            .and_then(|s| s.number_format.clone())
    }

    pub fn sheet_count(&self) -> usize {
        self.sheets.len()
    }

    /// The workbook, with names made valid and unique, merges that overlap
    /// dropped, sizes clamped and formulas calculated.
    pub fn build(self) -> Workbook {
        let style_count = self.styles.len() as u32;
        let mut sheets: Vec<Sheet> = Vec::new();
        let mut parts = self.sheets;
        if parts.is_empty() {
            parts.push((SheetProps::default(), Cells::default(), Vec::new()));
        }
        let mut ids = (1..).map(ObjectId);
        for (index, (mut props, cells, objects)) in parts.into_iter().enumerate() {
            let mut name = sanitize_name(&props.name);
            if name.is_empty() {
                name = format!("Sheet{}", index + 1);
            }
            let base = name.clone();
            let mut n = 2;
            while sheets.iter().any(|s| same_sheet_name(s.name(), &name)) {
                let suffix = format!(" ({n})");
                let keep = 31 - suffix.chars().count();
                name = base.chars().take(keep).collect::<String>() + &suffix;
                n += 1;
            }
            props.name = name;
            repair_props(&mut props);
            let cells = cells
                .iter()
                .filter(|(at, _)| at.is_valid())
                .map(|(at, cell)| {
                    let mut cell = cell.clone();
                    if cell.style.0 >= style_count {
                        cell.style = StyleId::DEFAULT;
                    }
                    (at, cell)
                })
                .filter(|(_, cell)| !cell.is_blank())
                .collect();
            let objects = ids.by_ref().zip(objects).zip(0..);
            let objects = objects.map(|((id, object), layer)| {
                let object = Object {
                    id,
                    layer,
                    ..object
                };
                (id, object)
            });
            sheets.push(Sheet {
                id: SheetId(index as u64 + 1),
                props,
                cells,
                objects: Objects(objects.collect()),
            });
        }
        if sheets.iter().all(|s| s.props.hidden) {
            sheets[0].props.hidden = false;
        }
        let active = sheets
            .get(self.active)
            .filter(|s| !s.props.hidden)
            .or_else(|| sheets.iter().find(|s| !s.props.hidden))
            .map(|s| s.id)
            .unwrap_or(sheets[0].id);
        let mut workbook = Workbook {
            meta: self.meta,
            theme: self.theme,
            images: self.images,
            next_sheet_id: sheets.len() as u64 + 1,
            next_object_id: 1,
            sheets,
            styles: self.styles,
            active,
            names: self.names,
            calculation: self.calculation,
            source: None,
            trail: Trail::default(),
            engine: Engine::default(),
        };
        workbook.engine.by_hand = workbook.calculation.manual;
        workbook.repair_objects();
        workbook.resolve_colors();
        let Some(results) = self.results.filter(|_| workbook.calculation.manual) else {
            workbook.recalculate();
            if let Some(several) = &self.several {
                workbook.take_one_value_each(several);
            }
            return workbook;
        };
        if let Some(several) = &self.several {
            // Which they are only shows once they are calculated.
            let mut trial = workbook.clone();
            trial.calculation.manual = false;
            trial.recalculate();
            let found = trial.take_one_value_each(several);
            workbook.take_one_value(&found);
        }
        let spilled = results.into_iter().map(|(sheet, range, values)| KeptSpill {
            sheet: SheetId(sheet as u64 + 1),
            range,
            values,
        });
        workbook.adopt(Kept {
            // Whether anything waited, the file does not say.
            stale: true,
            spilled: spilled.collect(),
        });
        workbook
    }
}

/// A name with the characters Excel refuses removed, at most 31
/// characters long.
fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !matches!(c, ':' | '\\' | '/' | '?' | '*' | '[' | ']') && !c.is_control())
        .collect();
    let cleaned = cleaned.trim_matches('\'');
    cleaned
        .chars()
        .take(31)
        .collect::<String>()
        .trim_end_matches('\'')
        .to_owned()
}

fn repair_props(props: &mut SheetProps) {
    props
        .columns
        .retain(|col, width| *col < crate::MAX_COLS && width.is_finite() && *width >= 0.0);
    for width in props.columns.values_mut() {
        *width = width.min(MAX_COLUMN_WIDTH);
    }
    props
        .rows
        .retain(|row, height| *row < crate::MAX_ROWS && height.is_finite() && *height >= 0.0);
    for height in props.rows.values_mut() {
        *height = height.min(MAX_ROW_HEIGHT);
    }
    let mut merges: Vec<CellRange> = Vec::new();
    for merge in std::mem::take(&mut props.merges) {
        if merge.is_valid() && merge.len() > 1 && !merges.iter().any(|m| m.intersects(&merge)) {
            merges.push(merge);
        }
    }
    // Always in this order, which is how edits keep them.
    merges.sort_unstable();
    props.merges = merges;
    if props
        .frozen
        .is_some_and(|at| !at.is_valid() || at == CellRef::new(0, 0))
    {
        props.frozen = None;
    }
    props.comments.retain(|_, comment| comment.on.is_valid());
    props.notes.retain(|at, _| at.is_valid());
}

/// What Kernova's JSON holds, checked before it becomes a workbook.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkbookData {
    #[serde(default)]
    meta: Metadata,
    #[serde(default)]
    theme: Theme,
    sheets: Vec<Sheet>,
    #[serde(default)]
    styles: Vec<CellStyle>,
    active: Option<SheetId>,
    #[serde(default)]
    names: BTreeMap<String, DefinedName>,
    #[serde(default)]
    calculation: Calculation,
    #[serde(default)]
    images: BTreeMap<ImageId, ImageData>,
    #[serde(default)]
    results: Option<Kept>,
}

impl TryFrom<WorkbookData> for Workbook {
    type Error = InvalidWorkbook;

    fn try_from(data: WorkbookData) -> Result<Self, Self::Error> {
        let bad = |message: String| Err(InvalidWorkbook(message));
        if data.sheets.is_empty() {
            return bad("工作簿中没有工作表".into());
        }
        let mut styles = data.styles;
        if styles.is_empty() {
            styles.push(CellStyle::default());
        }
        let mut ids = HashSet::new();
        for (i, sheet) in data.sheets.iter().enumerate() {
            if !ids.insert(sheet.id) {
                return bad(format!("工作表 {} 重复", sheet.id));
            }
            if !is_valid_sheet_name(sheet.name()) {
                return bad(format!("工作表名称“{}”无效", sheet.name()));
            }
            if data.sheets[..i]
                .iter()
                .any(|s| same_sheet_name(s.name(), sheet.name()))
            {
                return bad(format!("工作表名称“{}”重复", sheet.name()));
            }
            for (at, cell) in &sheet.cells {
                if !at.is_valid() || cell.style.0 as usize >= styles.len() {
                    return bad(format!("工作表“{}”的单元格 {at} 无效", sheet.name()));
                }
            }
            let commented = sheet.props.comments.values().map(|comment| &comment.on);
            if let Some(at) = (commented.chain(sheet.props.notes.keys())).find(|at| !at.is_valid())
            {
                return bad(format!(
                    "工作表“{}”的批注所在的单元格 {at} 无效",
                    sheet.name()
                ));
            }
            let merges = &sheet.props.merges;
            for (j, merge) in merges.iter().enumerate() {
                if !merge.is_valid() || merges[..j].iter().any(|m| m.intersects(merge)) {
                    return bad(format!("工作表“{}”的合并区域 {merge} 无效", sheet.name()));
                }
            }
        }
        if data.sheets.iter().all(|s| s.props.hidden) {
            return bad("工作簿中没有可见的工作表".into());
        }
        let active = data.active.unwrap_or(data.sheets[0].id);
        if !ids.contains(&active) {
            return bad(format!("活动工作表 {active} 不存在"));
        }
        let next_sheet_id = data.sheets.iter().map(|s| s.id.0).max().unwrap_or(0) + 1;
        let names = data
            .names
            .into_values()
            .filter(|defined| is_valid_name(&defined.name))
            .map(|defined| (defined.name.to_uppercase(), defined))
            .collect();
        let mut workbook = Workbook {
            meta: data.meta,
            theme: data.theme,
            sheets: data.sheets,
            styles,
            active,
            names,
            calculation: data.calculation.sound(),
            images: data.images,
            next_sheet_id,
            next_object_id: 1,
            source: None,
            trail: Trail::default(),
            engine: Engine::default(),
        };
        workbook.engine.by_hand = workbook.calculation.manual;
        workbook.repair_objects();
        workbook.resolve_colors();
        match data.results.filter(|_| workbook.calculation.manual) {
            Some(results) => workbook.adopt(results),
            None => workbook.recalculate(),
        }
        Ok(workbook)
    }
}
