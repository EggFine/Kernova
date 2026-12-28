//! Pivot definitions and the live dynamic arrays used to calculate them.
//! The file writer creates Excel caches from the current source values.
use crate::{CellRange, CellRef, EditError, SheetId, Tx, Value, Workbook, column_name};
use kernova_theme::Color;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aggregate {
    Sum,
    Count,
    Average,
    Min,
    Max,
}
impl Aggregate {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sum => "SUM",
            Self::Count => "COUNTA",
            Self::Average => "AVERAGE",
            Self::Min => "MIN",
            Self::Max => "MAX",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pivot {
    pub source: SheetId,
    pub area: CellRange,
    /// Absolute column indices in the source sheet.
    pub row: u32,
    pub column: Option<u32>,
    pub value: u32,
    pub aggregate: Aggregate,
}
impl Pivot {
    pub fn formula(&self, workbook: &Workbook) -> Result<String, EditError> {
        let source = workbook
            .sheet(self.source)
            .ok_or(EditError::Invalid("找不到源工作表。"))?;
        self.formula_for(source.name())
    }
    pub fn formula_for(&self, source_name: &str) -> Result<String, EditError> {
        let name = source_name.replace('\'', "''");
        let area = self.area;
        let column = |index| {
            if !(area.start.col..=area.end.col).contains(&index) || area.rows() < 2 {
                return Err(EditError::Invalid(
                    "请选取包含标题和数据的区域，并填写区域内的列。",
                ));
            }
            let c = column_name(index);
            Ok(format!(
                "'{name}'!${c}${}:${c}${}",
                area.start.row + 1,
                area.end.row + 1
            ))
        };
        let row = column(self.row)?;
        let values = column(self.value)?;
        let aggregate = self.aggregate.name();
        // 3 means that the input includes column labels and outputs them.
        Ok(if let Some(index) = self.column {
            format!("PIVOTBY({row},{},{values},{aggregate},3)", column(index)?)
        } else {
            format!("GROUPBY({row},{values},{aggregate},3)")
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Comparison {
    Greater,
    Less,
    Equal,
    AtLeast,
    AtMost,
}
impl Comparison {
    pub const ALL: [Self; 5] = [
        Self::Greater,
        Self::Less,
        Self::Equal,
        Self::AtLeast,
        Self::AtMost,
    ];
    pub fn operator(self) -> &'static str {
        match self {
            Self::Greater => "greaterThan",
            Self::Less => "lessThan",
            Self::Equal => "equal",
            Self::AtLeast => "greaterThanOrEqual",
            Self::AtMost => "lessThanOrEqual",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Highlight {
    pub range: CellRange,
    pub comparison: Comparison,
    pub threshold: f64,
    pub rgb: u32,
}
impl Highlight {
    pub fn matches(self, at: CellRef, value: &Value) -> bool {
        let &Value::Number(n) = value else {
            return false;
        };
        self.range.contains(at)
            && match self.comparison {
                Comparison::Greater => n > self.threshold,
                Comparison::Less => n < self.threshold,
                Comparison::Equal => n == self.threshold,
                Comparison::AtLeast => n >= self.threshold,
                Comparison::AtMost => n <= self.threshold,
            }
    }
    pub fn color(self) -> Color {
        Color::rgb(
            (self.rgb >> 16) as u8,
            (self.rgb >> 8) as u8,
            self.rgb as u8,
        )
    }
}
impl Workbook {
    pub fn highlight(&self, sheet: SheetId, at: CellRef, value: &Value) -> Option<Color> {
        self.sheet(sheet)?
            .props()
            .highlights
            .iter()
            .find(|r| r.matches(at, value))
            .map(|r| r.color())
    }
}

impl Tx<'_> {
    pub fn pivot(&mut self, pivot: Pivot) -> Result<SheetId, EditError> {
        let output = self.add_sheet(None, None)?;
        self.place_pivot(output, pivot)?;
        Ok(output)
    }
    /// Attach an imported pivot to its original sheet, at an empty A1.
    pub fn place_pivot(&mut self, output: SheetId, pivot: Pivot) -> Result<(), EditError> {
        let formula = pivot.formula(self.workbook())?;
        let at = CellRef::new(0, 0);
        if pivot.source == output
            || self
                .workbook()
                .sheet(output)
                .and_then(|s| s.cell(at))
                .is_some_and(|c| !matches!(c.content, crate::CellContent::Value(Value::Empty)))
        {
            return Err(EditError::Invalid("目标必须是另一张表的空白区域。"));
        }
        self.set_formula(output, at, &formula)?;
        self.set(output, crate::settings::SheetSetting::Pivot(Some(pivot)))
    }
    pub fn update_pivot(&mut self, output: SheetId, pivot: Pivot) -> Result<(), EditError> {
        let formula = pivot.formula(self.workbook())?;
        let Some(sheet) = self.workbook().sheet(output) else {
            return Err(EditError::Invalid("找不到汇总表。"));
        };
        if pivot.source == output
            || sheet.props().pivot.is_none()
            || sheet
                .cell(CellRef::new(0, 0))
                .and_then(|c| c.formula_text())
                .is_none()
        {
            return Err(EditError::Invalid("当前工作表没有可更新的数据透视表。"));
        }
        self.set_formula(output, CellRef::new(0, 0), &formula)?;
        self.set(output, crate::settings::SheetSetting::Pivot(Some(pivot)))
    }
    pub fn highlights(&mut self, sheet: SheetId, rules: Vec<Highlight>) -> Result<(), EditError> {
        if rules
            .iter()
            .any(|r| !r.threshold.is_finite() || r.rgb > 0xffffff)
        {
            return Err(EditError::Invalid("条件格式的数字或颜色无效。"));
        }
        self.set(sheet, crate::settings::SheetSetting::Highlights(rules))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Origin;
    #[test]
    fn pivot_and_highlight_follow_values_and_undo() {
        let mut book = Workbook::new();
        let sheet = book.active();
        let range: CellRange = "A1:C4".parse().unwrap();
        let (pivot, _) = book
            .edit(Origin::User, |tx| {
                for (row, line) in [
                    ["地区", "产品", "销售额"],
                    ["南", "甲", "100"],
                    ["南", "乙", "50"],
                    ["南", "甲", "20"],
                ]
                .into_iter()
                .enumerate()
                {
                    for (col, text) in line.into_iter().enumerate() {
                        tx.set_input(sheet, CellRef::new(row as u32, col as u32), text)?;
                    }
                }
                tx.highlights(
                    sheet,
                    vec![Highlight {
                        range,
                        comparison: Comparison::AtLeast,
                        threshold: 80.,
                        rgb: 0x82bd9a,
                    }],
                )?;
                tx.pivot(Pivot {
                    source: sheet,
                    area: range,
                    row: 0,
                    column: Some(1),
                    value: 2,
                    aggregate: Aggregate::Sum,
                })
            })
            .unwrap();
        let at = CellRef::new(1, 2);
        let has = |book: &Workbook, n: f64| {
            (0..6).any(|row| {
                (0..5).any(|col| book.value(pivot, CellRef::new(row, col)) == Value::Number(n))
            })
        };
        assert!(
            has(&book, 120.),
            "{:?}",
            book.value(pivot, CellRef::new(0, 0))
        );
        let (_, edit) = book
            .edit(Origin::User, |tx| tx.set_input(sheet, at, "30"))
            .unwrap();
        assert!(has(&book, 50.) && !has(&book, 120.));
        assert_eq!(book.highlight(sheet, at, &book.value(sheet, at)), None);
        book.apply(&edit.inverted()).unwrap();
        assert!(book.highlight(sheet, at, &book.value(sheet, at)).is_some());
        assert!(has(&book, 120.));
    }
}

/// Numeric display rules. The underlying value, clipboard and formulas
/// never contain the visual representation of the cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Visual {
    Bar(u32),
    Scale { low: u32, high: u32 },
    Arrows,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisualRule {
    pub range: CellRange,
    pub visual: Visual,
}

impl VisualRule {
    pub fn limits(self, book: &Workbook, sheet: SheetId) -> Option<(f64, f64)> {
        let sheet = book.sheet(sheet)?;
        // Include dynamic array results that have no separate stored cell.
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        let mut include = |v: &Value| {
            if let Value::Number(n) = v
                && n.is_finite()
            {
                min = min.min(*n);
                max = max.max(*n);
            }
        };
        for (_, cell) in sheet.cells_in(self.range) {
            include(cell.computed());
        }
        for spill in book.spills(sheet.id()) {
            if spill.intersects(&self.range) {
                for row in spill.start.row.max(self.range.start.row)
                    ..=spill.end.row.min(self.range.end.row)
                {
                    for col in spill.start.col.max(self.range.start.col)
                        ..=spill.end.col.min(self.range.end.col)
                    {
                        include(&book.value(sheet.id(), CellRef::new(row, col)));
                    }
                }
            }
        }
        (min <= max).then_some((min, max))
    }
    pub fn shade(self, ratio: f32) -> Option<u32> {
        let Visual::Scale { low, high } = self.visual else {
            return None;
        };
        let channel = |s: u32| {
            let v = |rgb: u32| ((rgb >> s) & 255) as f32;
            ((v(low) + (v(high) - v(low)) * ratio.clamp(0., 1.)).round() as u32) << s
        };
        Some(channel(16) | channel(8) | channel(0))
    }
}

impl Tx<'_> {
    pub fn visuals(&mut self, sheet: SheetId, rules: Vec<VisualRule>) -> Result<(), EditError> {
        if rules.iter().any(|r| {
            !r.range.start.is_valid()
                || !r.range.end.is_valid()
                || match r.visual {
                    Visual::Bar(rgb) => rgb > 0xffffff,
                    Visual::Scale { low, high } => low > 0xffffff || high > 0xffffff,
                    Visual::Arrows => false,
                }
        }) {
            return Err(EditError::Invalid("请检查格式范围与颜色。"));
        }
        self.set(sheet, crate::settings::SheetSetting::Visuals(rules))
    }
}
