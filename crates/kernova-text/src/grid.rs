use crate::{Edit, Kind, Language, analyze, unquote};
use anyhow::{Context, Result, ensure};
use std::{collections::HashMap, ops::Range};

#[derive(Clone, Debug)]
pub struct Cell {
    pub text: String,
    pub span: Range<usize>,
    quoted: bool,
}
#[derive(Debug)]
pub struct Grid {
    pub rows: Vec<Vec<Cell>>,
    pub keys: Vec<String>,
    pub separator: Option<char>,
    pub width: usize,
}
pub fn quote_cell(s: &str, sep: char, quoted: bool) -> String {
    if quoted || s.contains([sep, '\n', '\r', '"']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.into()
    }
}
impl Grid {
    pub fn parse(s: &str, lang: Language, separator: char) -> Result<Self> {
        if matches!(lang, Language::Json | Language::Jsonl) {
            return Self::json(s, lang);
        }
        ensure!(matches!(separator, '\t' | ',' | ';' | '|'), "分隔符无效");
        let mut rows = vec![];
        let mut row = vec![];
        let mut i = 0;
        let b = s.as_bytes();
        let mut count = 0;
        loop {
            let start = i;
            let quoted = b.get(i) == Some(&b'"');
            let value = if quoted {
                i += 1;
                loop {
                    ensure!(i < b.len(), "引号未闭合");
                    if b[i] == b'"' {
                        if b.get(i + 1) != Some(&b'"') {
                            break;
                        }
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
                s[start + 1..i - 1].replace("\"\"", "\"")
            } else {
                while i < b.len() && b[i] != b'\n' && b[i] != separator as u8 {
                    ensure!(b[i] != b'"', "字段内引号需要转义");
                    i += 1
                }
                s[start..i].to_string()
            };
            count += 1;
            ensure!(
                count <= 250000 && row.len() < 16384,
                "超出网格容量，请使用原文模式"
            );
            row.push(Cell {
                text: value,
                span: start..i,
                quoted,
            });
            if i == b.len() || b[i] == b'\n' {
                rows.push(std::mem::take(&mut row));
                if i + 1 >= b.len() {
                    break;
                }
            } else {
                ensure!(b[i] == separator as u8, "引号后缺少分隔符")
            }
            i += 1;
        }
        Ok(Self {
            width: rows.iter().map(Vec::len).max().unwrap_or_default(),
            rows,
            keys: vec![],
            separator: Some(separator),
        })
    }
    fn json(s: &str, lang: Language) -> Result<Self> {
        let index = analyze(lang, s, false);
        ensure!(
            !index.blocked && !index.ambiguous && index.issues.is_empty(),
            "存在坏行或重复键，请先在原文修复"
        );
        let mut keys = vec![];
        let mut map = HashMap::new();
        let mut rows = vec![];
        if lang == Language::Json {
            ensure!(
                index.entries.first().is_some_and(|e| e.kind == Kind::List),
                "请选择 JSON 对象数组"
            )
        }
        for (i, e) in index.entries.iter().enumerate().filter(|(_, e)| {
            if lang == Language::Json {
                e.parent == Some(0)
            } else {
                e.parent.is_none()
            }
        }) {
            ensure!(e.kind == Kind::Map, "每条记录需要是对象");
            let mut row = Vec::new();
            for (_, child) in index.children(i) {
                ensure!(child.kind.scalar(), "嵌套对象请使用结构视图");
                let col = *map.entry(&child.key).or_insert_with(|| {
                    keys.push(child.key.clone());
                    keys.len() - 1
                });
                ensure!(
                    keys.len().saturating_mul(rows.len() + 1) <= 250000 && keys.len() < 16384,
                    "网格过大"
                );
                row.resize_with(row.len().max(col + 1), empty);
                row[col] = Cell {
                    text: unquote(&s[child.value.clone()])?,
                    span: child.value.clone(),
                    quoted: child.kind == Kind::String,
                };
            }
            rows.push(row);
        }
        ensure!(keys.len().saturating_mul(rows.len()) <= 250000, "网格过大");
        for row in &mut rows {
            row.resize_with(keys.len(), empty)
        }
        Ok(Self {
            width: keys.len(),
            rows,
            keys,
            separator: None,
        })
    }
    pub fn set(&self, s: &str, i: usize, j: usize, value: &str) -> Result<Edit> {
        let sep = self.separator.context("JSON 请通过属性面板修改")?;
        let cell = self
            .rows
            .get(i)
            .and_then(|r| r.get(j))
            .context("单元格无效")?;
        let v = quote_cell(value, sep, cell.quoted);
        let mut text = s.to_string();
        text.replace_range(cell.span.clone(), &v);
        let after = Self::parse(&text, Language::Csv, sep)?;
        ensure!(
            after.rows.len() == self.rows.len()
                && after.rows[i].len() == self.rows[i].len()
                && after.rows[i][j].text == value,
            "无法无损写回"
        );
        Ok((cell.span.clone(), v))
    }
    pub fn filter_parts(filter: &str) -> (Option<usize>, &str) {
        filter
            .split_once(':')
            .and_then(|(n, q)| Some((Some(n.parse::<usize>().ok()?.checked_sub(1)?), q)))
            .unwrap_or((None, filter))
    }

    /// The UI and export share the same predicate and original record indices.
    pub fn matching_rows<'a>(
        &'a self,
        filter: &'a str,
    ) -> impl Iterator<Item = (usize, &'a [Cell])> {
        let (col, q) = Self::filter_parts(filter);
        self.rows.iter().enumerate().filter_map(move |(i, row)| {
            let hit = match col {
                Some(j) => row.get(j).is_some_and(|c| c.text.contains(q)),
                None => q.is_empty() || row.iter().any(|c| c.text.contains(q)),
            };
            hit.then_some((i, row.as_slice()))
        })
    }
    /// Preserve field positions, including missing JSON properties and empty CSV cells.
    pub fn selected_records(
        &self,
        filter: &str,
        range: Range<usize>,
        len: usize,
    ) -> Vec<Vec<String>> {
        if range.is_empty() || range == (0..len) {
            return self.records(filter);
        }
        let hit = |c: &Cell| {
            if c.span.is_empty() {
                self.separator.is_some() && (range.start..=range.end).contains(&c.span.start)
            } else {
                c.span.start < range.end && c.span.end > range.start
            }
        };
        let mut out = Vec::new();
        if !self.keys.is_empty() {
            out.push(self.keys.clone())
        }
        let rows: Vec<_> = self
            .matching_rows(filter)
            .filter(|(_, r)| r.iter().any(&hit))
            .collect();
        let first = if self.separator.is_some() {
            rows.iter()
                .filter_map(|(_, r)| r.iter().position(&hit))
                .min()
                .unwrap_or(0)
        } else {
            0
        };
        for (_, r) in rows {
            let end = if self.separator.is_some() {
                r.iter().rposition(&hit).unwrap() + 1
            } else {
                r.len()
            };
            out.push(
                r[first..end]
                    .iter()
                    .map(|c| {
                        if hit(c) {
                            c.text.clone()
                        } else {
                            String::new()
                        }
                    })
                    .collect(),
            );
        }
        out
    }
    pub fn records(&self, filter: &str) -> Vec<Vec<String>> {
        let mut result = Vec::new();
        if !self.keys.is_empty() {
            result.push(self.keys.clone())
        }
        result.extend(
            self.matching_rows(filter)
                .map(|(_, row)| row.iter().map(|c| c.text.clone()).collect()),
        );
        result
    }
}
fn empty() -> Cell {
    Cell {
        text: String::new(),
        span: 0..0,
        quoted: false,
    }
}
