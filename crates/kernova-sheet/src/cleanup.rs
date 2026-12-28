//! Plain-data operations. Plan the whole edit first, so a blocked split
//! cannot overwrite the adjacent column even if a caller handles the error.
use crate::{CellContent, CellRange, CellRef, EditError, SheetId, Tx, Value};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug)]
pub enum Cleanup {
    Trim,
    Numbers,
    Split(char),
    /// Keep the first occurrence of each row, preserving the header.
    Distinct,
}
fn number(s: &str) -> Option<f64> {
    let s = s.trim();
    let digits = s.trim_start_matches(['+', '-']);
    // Preserve identifiers, account numbers and text that would lose precision.
    if (digits.starts_with('0') && digits.as_bytes().get(1).is_some_and(u8::is_ascii_digit))
        || digits.bytes().filter(u8::is_ascii_digit).count() > 15
    {
        return None;
    }
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}
impl Tx<'_> {
    pub fn cleanup(
        &mut self,
        id: SheetId,
        area: CellRange,
        op: Cleanup,
    ) -> Result<usize, EditError> {
        if !area.start.is_valid()
            || !area.end.is_valid()
            || area.start.row > area.end.row
            || area.start.col > area.end.col
        {
            return Err(EditError::Invalid("请检查选区。"));
        }
        let book = self.workbook();
        let sh = book
            .sheet(id)
            .ok_or(EditError::Invalid("工作表已不存在。"))?;
        let blocked = |range: CellRange| {
            sh.props().merges.iter().any(|r| r.intersects(&range))
                || book.spills(id).any(|r| r.intersects(&range))
        };
        if blocked(area) {
            return Err(EditError::Invalid("选区包含合并单元格或数组公式。"));
        }
        let mut edits = vec![];
        if matches!(op, Cleanup::Distinct) {
            if area.len() > 1_000_000 || area.rows() < 2 {
                return Err(EditError::Invalid(
                    "请选择含标题和数据的区域，最多一百万个单元格。",
                ));
            }
            if sh.cells_in(area).any(|(_, c)| c.formula_text().is_some()) {
                return Err(EditError::Invalid("去重前请将选区中的公式粘贴为值。"));
            }
            let mut seen = HashSet::new();
            let mut dst = area.start.row + 1;
            for row in area.start.row + 1..=area.end.row {
                let vals = (area.start.col..=area.end.col)
                    .map(|col| book.value(id, CellRef::new(row, col)))
                    .collect::<Vec<_>>();
                let key = vals
                    .iter()
                    .map(|v| match v {
                        Value::Number(n) => (0, n.to_string()),
                        Value::Text(s) => (1, s.clone()),
                        Value::Empty => (2, String::new()),
                        Value::Bool(b) => (3, b.to_string()),
                        Value::Error(e) => (4, e.as_str().into()),
                    })
                    .collect::<Vec<_>>();
                if !seen.insert(key) {
                    continue;
                }
                if row != dst {
                    for (col, v) in (area.start.col..).zip(vals) {
                        edits.push((CellRef::new(dst, col), v));
                    }
                }
                dst += 1;
            }
            for row in dst..=area.end.row {
                for col in area.start.col..=area.end.col {
                    edits.push((CellRef::new(row, col), Value::Empty));
                }
            }
        } else {
            if matches!(op, Cleanup::Split(_)) && area.cols() != 1 {
                return Err(EditError::Invalid("请只选择需要分列的一列。"));
            }
            for (at, c) in sh.cells_in(area) {
                let CellContent::Value(Value::Text(s)) = &c.content else {
                    continue;
                };
                match op {
                    Cleanup::Trim if s.trim() != s => {
                        edits.push((at, Value::Text(s.trim().into())))
                    }
                    Cleanup::Numbers => {
                        if let Some(n) = number(s) {
                            edits.push((at, Value::Number(n)));
                        }
                    }
                    Cleanup::Split(delim) if s.contains(delim) => {
                        for (i, part) in s.split(delim).enumerate() {
                            let dest = at
                                .offset(0, i as i64)
                                .ok_or(EditError::Invalid("分列结果超过工作表的边界。"))?;
                            if i != 0
                                && (blocked(CellRange::cell(dest))
                                    || sh.cell(dest).is_some_and(|c| {
                                        !matches!(c.content, CellContent::Value(Value::Empty))
                                    }))
                            {
                                return Err(EditError::Invalid(
                                    "右侧已有内容或合并区域，无法分列。",
                                ));
                            }
                            edits.push((dest, Value::Text(part.into())));
                        }
                    }
                    _ => {}
                }
                if edits.len() > 1_000_000 {
                    return Err(EditError::Invalid(
                        "请分批处理，每次最多更改一百万个单元格。",
                    ));
                }
            }
        }
        if edits.iter().any(|(at, _)| {
            sh.props()
                .tables
                .iter()
                .any(|t| t.range.contains(*at) && t.range.start.row == at.row)
        }) {
            return Err(EditError::Invalid("请跳过表格的标题行。"));
        }
        let count = edits.len();
        for (at, v) in edits {
            self.set_value(id, at, v)?;
        }
        Ok(count)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Origin, Workbook};
    #[test]
    fn clean_literal_values_atomically_and_undo() {
        let mut b = Workbook::new();
        let id = b.active();
        let at = |s: &str| s.parse::<CellRef>().unwrap();
        b.edit(Origin::User, |tx| {
            for (addr, s) in [
                ("A1", "标题"),
                ("A2", " 4 "),
                ("A3", "4"),
                ("A4", "003"),
                ("A5", "1234567890123456"),
                ("C1", "=1+2,01"),
                ("C2", "x,y"),
                ("D2", "保留"),
            ] {
                tx.set_value(id, at(addr), Value::Text(s.into()))?;
            }
            Ok(())
        })
        .unwrap();
        let clean = |b: &mut Workbook, a: &str, op| {
            b.edit(Origin::User, |tx| tx.cleanup(id, a.parse().unwrap(), op))
        };
        clean(&mut b, "A1:A5", Cleanup::Trim).unwrap();
        clean(&mut b, "A1:A5", Cleanup::Numbers).unwrap();
        let (_, edit) = clean(&mut b, "A1:A5", Cleanup::Distinct).unwrap();
        assert_eq!(b.value(id, at("A2")), Value::Number(4.));
        assert_eq!(b.value(id, at("A3")), Value::Text("003".into()));
        assert_eq!(
            b.value(id, at("A4")),
            Value::Text("1234567890123456".into())
        );
        b.apply(&edit.inverted()).unwrap();
        assert_eq!(b.value(id, at("A3")), Value::Number(4.));
        assert!(clean(&mut b, "C1:C2", Cleanup::Split(',')).is_err());
        assert_eq!(b.value(id, at("C1")), Value::Text("=1+2,01".into()));
        clean(&mut b, "C1:C1", Cleanup::Split(',')).unwrap();
        assert_eq!(b.value(id, at("C1")), Value::Text("=1+2".into()));
        assert_eq!(b.value(id, at("D1")), Value::Text("01".into()));
    }
}
