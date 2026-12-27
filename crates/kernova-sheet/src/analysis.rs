//! Live cross-tabs are ordinary dynamic arrays. There is no separate pivot
//! cache to go stale or to discard on export. The formula remains editable.
use crate::{CellRange, CellRef, EditError, SheetId, Tx, Value, Workbook, column_name};
use kernova_theme::Color;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Clone, Copy, Debug)]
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
        let name = source.name().replace('\'', "''");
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
        let formula = pivot.formula(self.workbook())?;
        let output = self.add_sheet(None, None)?;
        self.set_formula(output, CellRef::new(0, 0), &formula)?;
        Ok(output)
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
