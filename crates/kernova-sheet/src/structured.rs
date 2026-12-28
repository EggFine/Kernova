//! Keep structured references verbatim in cells and files. Expand them
//! into ordinary ranges only for compilation and dependency tracking.
use crate::{CellRange, CellRef, EditError, Sheet, SheetId, SheetSetting, Tx, formula};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    pub name: String,
    pub range: CellRange,
    pub columns: Vec<String>,
    #[serde(default)]
    pub totals: bool,
}
impl Table {
    pub fn valid(&self) -> bool {
        self.range.start.is_valid()
            && self.range.end.is_valid()
            && self.range.start.row < self.range.end.row
            && self.range.start.col <= self.range.end.col
            && self.range.cols() as usize == self.columns.len()
            && self.range.rows() > 1 + u32::from(self.totals)
            && crate::workbook::is_valid_name(&self.name)
            && self
                .columns
                .iter()
                .all(|s| !s.trim().is_empty() && s.chars().count() <= 255)
            && self
                .columns
                .iter()
                .map(|c| c.to_lowercase())
                .collect::<std::collections::HashSet<_>>()
                .len()
                == self.columns.len()
    }
    fn resolve(&self, name: &str, spec: &str, here: CellRef, same: bool) -> Option<String> {
        let mut body = spec.strip_prefix('@').unwrap_or(spec);
        let mut range = self.range;
        let mut row = spec.starts_with('@');
        let mut qualifier = "";
        if body.starts_with('#') {
            qualifier = body;
            body = "";
        } else if body.starts_with("[#") {
            let (which, rest) = body.strip_prefix('[')?.split_once(']')?;
            qualifier = which;
            body = rest.trim_start().strip_prefix(',').unwrap_or(rest).trim();
        }
        let start = range.start.row + 1;
        let end = range.end.row - u32::from(self.totals);
        match qualifier.to_ascii_lowercase().as_str() {
            "" | "#data" | "#数据" => {
                range.start.row = start;
                range.end.row = end;
            }
            "#headers" | "#标题" => range.end.row = range.start.row,
            "#totals" | "#汇总" if self.totals => range.start.row = range.end.row,
            "#all" | "#全部" => {}
            "#this row" | "#此行" => row = true,
            _ => return None,
        }
        if row {
            if !same || !(start..=end).contains(&here.row) {
                return None;
            }
            range.start.row = here.row;
            range.end.row = here.row;
        }
        if !body.is_empty() {
            let col = |s: &str| {
                let key = s.trim_matches(['[', ']']).to_lowercase();
                self.columns
                    .iter()
                    .position(|c| c.to_lowercase() == key)
                    .map(|i| i as u32 + self.range.start.col)
            };
            let (a, b) = body.split_once("]:[").unwrap_or((body, body));
            range.start.col = col(a)?;
            range.end.col = col(b)?;
            if range.start.col > range.end.col {
                return None;
            }
        }
        let text = formula::fixed(name, range);
        if !row {
            return Some(text);
        }
        let (prefix, refs) = text.rsplit_once('!')?;
        let refs: Vec<_> = refs
            .split(':')
            .map(|r| format!("{}{}", r.rsplit_once('$').map_or(r, |v| v.0), here.row + 1))
            .collect();
        Some(format!("{prefix}!{}", refs.join(":")))
    }
}

#[derive(Debug)]
pub(crate) struct Index(Vec<(usize, String, Table)>);
impl Index {
    pub fn new(sheets: &[Sheet]) -> Self {
        Self(
            sheets
                .iter()
                .enumerate()
                .flat_map(|(i, s)| {
                    s.props()
                        .tables
                        .iter()
                        .filter(|t| t.valid())
                        .map(move |t| (i, s.name().into(), t.clone()))
                })
                .collect(),
        )
    }
    pub fn expand(&self, formula: &str, sheet: usize, at: CellRef) -> Option<String> {
        if formula.len() > 65536 {
            return None;
        }
        let mut out = String::new();
        let mut quote = None;
        let mut chars = formula.char_indices();
        let mut start = 0;
        while let Some((i, ch)) = chars.next() {
            if let Some(q) = quote {
                if ch == q {
                    quote = None;
                }
                continue;
            }
            if matches!(ch, '\'' | '"') {
                quote = Some(ch);
                continue;
            }
            if ch != '[' {
                continue;
            }
            let mut end = None;
            let mut level = 1;
            for (j, c) in chars.by_ref() {
                if c == '[' {
                    level += 1;
                }
                if level > 2 {
                    return None;
                }
                if c == ']' {
                    level -= 1;
                    if level == 0 {
                        end = Some(j);
                        break;
                    }
                }
            }
            let j = end?;
            let prefix = &formula[start..i];
            let key = prefix
                .trim_end_matches(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '\\'));
            let target = prefix[key.len()..].to_lowercase();
            let found = self.0.iter().find(|(s, _, t)| {
                if target.is_empty() {
                    *s == sheet && t.range.contains(at)
                } else {
                    t.name.to_lowercase() == target
                }
            });
            let spec = &formula[i + 1..j];
            if target.is_empty()
                && crate::workbook::is_valid_name(spec)
                && (found.is_none()
                    || key
                        .to_ascii_uppercase()
                        .rsplit_once("LAMBDA(")
                        .is_some_and(|(_, args)| {
                            !args.contains(['(', ')'])
                                && formula[j + 1..].trim_start().starts_with(',')
                        }))
            {
                // A parameter declaration can share a formula with a table.
                continue;
            }
            let (s, name, table) = found?;
            out.push_str(key);
            out.push_str(&table.resolve(name, &formula[i + 1..j], at, *s == sheet)?);
            if out.len() > 131072 {
                return None;
            }
            start = j + 1;
        }
        out.push_str(&formula[start..]);
        Some(out)
    }
}
impl Tx<'_> {
    pub fn create_table(
        &mut self,
        sheet: SheetId,
        range: CellRange,
        name: &str,
    ) -> Result<(), EditError> {
        let book = self.workbook();
        let name = name.trim();
        let current = book
            .sheet(sheet)
            .ok_or(EditError::Invalid("工作表已不存在。"))?;
        let mut tables = current.props().tables.clone();
        if !range.start.is_valid()
            || !range.end.is_valid()
            || tables.iter().any(|t| t.range.intersects(&range))
        {
            return Err(EditError::Invalid("表格区域无效或与已有表格重叠。"));
        }
        if book
            .sheets()
            .iter()
            .flat_map(|s| &s.props().tables)
            .any(|t| t.name.to_lowercase() == name.to_lowercase())
            || book.defined_name(name).is_some()
        {
            return Err(EditError::Invalid("这个名称已被使用。"));
        }
        let columns = (range.start.col..=range.end.col)
            .map(|col| book.display(sheet, CellRef::new(range.start.row, col)))
            .collect();
        let table = Table {
            name: name.to_owned(),
            range,
            columns,
            totals: false,
        };
        if !table.valid() {
            return Err(EditError::Invalid(
                "请检查表名并选择含有唯一非空表头和数据的区域。",
            ));
        }
        tables.push(table);
        self.set(sheet, SheetSetting::Tables(tables))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Origin, Value, Workbook};
    #[test]
    fn structured_dependencies_follow_updates_without_rewriting_the_cell() {
        let mut b = Workbook::new();
        let sheet = b.active();
        let at = |s: &str| s.parse::<CellRef>().unwrap();
        b.edit(Origin::User, |tx| {
            for (a, v) in [
                ("A1", "单价"),
                ("B1", "件数"),
                ("C1", "总价"),
                ("A2", "3"),
                ("B2", "2"),
                ("A3", "7"),
                ("B3", "4"),
            ] {
                tx.set_input(sheet, at(a), v)?;
            }
            tx.create_table(sheet, "A1:C3".parse().unwrap(), "销售")?;
            for a in ["C2", "C3"] {
                tx.set_input(sheet, at(a), "=[@单价]*销售[@件数]")?;
            }
            tx.set_formula(sheet, at("D1"), "SUM(销售[总价])")?;
            tx.set_formula(sheet, at("D2"), "SUM(销售[[单价]:[件数]])")?;
            tx.set_formula(sheet, at("D3"), r#"销售[[#Headers],[件数]]&"[kg]""#)
        })
        .unwrap();
        assert_eq!(b.value(sheet, at("D1")), Value::Number(34.));
        assert_eq!(b.value(sheet, at("D2")), Value::Number(16.));
        assert_eq!(b.value(sheet, at("D3")), Value::Text("件数[kg]".into()));
        b.edit(Origin::User, |tx| tx.set_input(sheet, at("A3"), "9"))
            .unwrap();
        assert_eq!(b.value(sheet, at("D1")), Value::Number(42.));
        assert_eq!(
            b.sheet(sheet)
                .unwrap()
                .cell(at("D1"))
                .unwrap()
                .formula_text(),
            Some("SUM(销售[总价])")
        );
    }
    #[test]
    fn optional_parameters_and_tables_can_share_a_formula() {
        let mut b = Workbook::new();
        let id = b.active();
        b.edit(Origin::User, |tx| {
            tx.set_input(id, CellRef::new(0, 0), "数量")?;
            tx.set_input(id, CellRef::new(1, 0), "12")?;
            tx.create_table(id, "A1:A2".parse().unwrap(), "订单")?;
            tx.set_input(
                id,
                CellRef::new(0, 1),
                "=LAMBDA(x,[y],IF(ISOMITTED(y),x+SUM(订单[数量]),y))(4)",
            )
        })
        .unwrap();
        assert_eq!(b.value(id, CellRef::new(0, 1)), Value::Number(16.));
    }
}
