//! The workbook: its sheets, shared styles and active sheet.

use crate::error::InvalidWorkbook;
use crate::formula::eval::recalculate;
use crate::sheet::{MAX_COLUMN_WIDTH, MAX_ROW_HEIGHT, is_valid_sheet_name, same_sheet_name};
use crate::{Cell, CellRange, CellRef, CellStyle, Sheet, SheetId, SheetProps, StyleId, Value};
use kernova_document::Metadata;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// A Kernova workbook.
///
/// Read it through the accessors and change it through
/// [`Workbook::edit`](crate::Workbook::edit). It always has at least one
/// sheet, at least one of them visible; sheet ids and names (ignoring
/// case) are unique, and style 0 is the default style. Formula values are
/// recalculated after every edit.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "WorkbookData")]
pub struct Workbook {
    pub(crate) meta: Metadata,
    pub(crate) sheets: Vec<Sheet>,
    pub(crate) styles: Vec<CellStyle>,
    pub(crate) active: SheetId,
    #[serde(skip)]
    pub(crate) next_sheet_id: u64,
}

impl PartialEq for Workbook {
    fn eq(&self, other: &Self) -> bool {
        self.meta == other.meta
            && self.sheets == other.sheets
            && self.styles == other.styles
            && self.active == other.active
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

    /// A cell's value, its formula's value for a formula.
    pub fn value(&self, sheet: SheetId, at: CellRef) -> Value {
        self.sheet(sheet)
            .and_then(|s| s.cell(at))
            .map_or(Value::Empty, |cell| cell.computed().clone())
    }

    /// A cell's value as its number format shows it.
    pub fn display(&self, sheet: SheetId, at: CellRef) -> String {
        let Some(cell) = self.sheet(sheet).and_then(|s| s.cell(at)) else {
            return String::new();
        };
        crate::format::format_value(cell.computed(), self.style(cell.style).format_code())
    }

    /// Recalculates every formula. Edits do this themselves.
    pub(crate) fn recalculate(&mut self) {
        recalculate(&mut self.sheets);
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
}

/// Builds a workbook from parts that may be wrong, as an importer reads
/// them, repairing what the model does not allow.
#[derive(Clone, Debug, Default)]
pub struct WorkbookBuilder {
    meta: Metadata,
    styles: Vec<CellStyle>,
    sheets: Vec<(SheetProps, BTreeMap<CellRef, Cell>)>,
    active: usize,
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

    /// Adds a style, or finds the same one already added.
    pub fn style(&mut self, style: CellStyle) -> StyleId {
        let style = style.repaired();
        if let Some(index) = self.styles.iter().position(|s| *s == style) {
            return StyleId(index as u32);
        }
        self.styles.push(style);
        StyleId(self.styles.len() as u32 - 1)
    }

    /// Adds a sheet and returns its place.
    pub fn sheet(&mut self, props: SheetProps, cells: BTreeMap<CellRef, Cell>) -> usize {
        self.sheets.push((props, cells));
        self.sheets.len() - 1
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
            parts.push((SheetProps::default(), BTreeMap::new()));
        }
        for (index, (mut props, cells)) in parts.into_iter().enumerate() {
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
                .into_iter()
                .filter(|(at, _)| at.is_valid())
                .map(|(at, mut cell)| {
                    if cell.style.0 >= style_count {
                        cell.style = StyleId::DEFAULT;
                    }
                    (at, cell)
                })
                .filter(|(_, cell)| !cell.is_blank())
                .collect();
            sheets.push(Sheet {
                id: SheetId(index as u64 + 1),
                props,
                cells,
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
            next_sheet_id: sheets.len() as u64 + 1,
            sheets,
            styles: self.styles,
            active,
        };
        workbook.recalculate();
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
    props.merges = merges;
    if props
        .frozen
        .is_some_and(|at| !at.is_valid() || at == CellRef::new(0, 0))
    {
        props.frozen = None;
    }
}

/// What Kernova's JSON holds, checked before it becomes a workbook.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkbookData {
    #[serde(default)]
    meta: Metadata,
    sheets: Vec<Sheet>,
    #[serde(default)]
    styles: Vec<CellStyle>,
    active: Option<SheetId>,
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
        if !styles[0].is_default() {
            return bad("第一个样式必须是默认样式".into());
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
        let mut workbook = Workbook {
            meta: data.meta,
            sheets: data.sheets,
            styles,
            active,
            next_sheet_id,
        };
        workbook.recalculate();
        Ok(workbook)
    }
}
