use crate::{Edit, Index, Kind, Language, analyze, pointer, quote, unquote};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::fmt::Write;
use std::ops::Range;

/// Change only whitespace between tokens. Comments, duplicate names, escapes
/// and numeric spellings survive formatting and compaction.
pub fn format_json(s: &str, lang: Language, compact: bool, trailing: bool) -> Result<String> {
    ensure!(
        matches!(lang, Language::Json | Language::Jsonc),
        "请选择单个 JSON 或 JSONC 值"
    );
    let index = analyze(lang, s, trailing);
    ensure!(!index.blocked, "请先修复语法错误");
    let bytes = s.as_bytes();
    let mut out = String::new();
    let mut depth = 0usize;
    let mut i = 0;
    let mut newline = false;
    let mut previous = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if matches!(b, b']' | b'}') {
            depth = depth.saturating_sub(1);
            newline = !compact && !matches!(previous, b'[' | b'{') || out.ends_with('\n')
        }
        if newline {
            if !out.ends_with('\n') {
                out.push('\n')
            }
            if !compact {
                out.push_str(&"  ".repeat(depth))
            }
            newline = false;
        }
        let start = i;
        i += 1;
        match b {
            b'{' | b'[' => {
                depth += 1;
                newline = !compact
            }
            b',' => newline = !compact,
            b'"' => {
                while i < bytes.len() {
                    let c = bytes[i];
                    i += 1;
                    if c == b'\\' {
                        i += 1
                    } else if c == b'"' {
                        break;
                    }
                }
            }
            b'/' if bytes.get(i) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1
                }
                newline = true
            }
            b'/' => {
                i += 1;
                while i + 1 < bytes.len() && &bytes[i..i + 2] != b"*/" {
                    i += 1
                }
                i += 2;
                newline = !compact
            }
            _ => {}
        }
        out.push_str(s.get(start..i).context("注释或字符串不完整")?);
        if b == b':' && !compact {
            out.push(' ')
        }
        previous = b;
    }
    if s.ends_with('\n') {
        out.push('\n')
    }
    ensure!(
        !analyze(lang, &out, trailing).blocked,
        "格式化未通过复核，已保留原文"
    );
    Ok(out)
}

#[derive(Clone, Copy)]
pub enum Operation {
    Add,
    Delete,
    Up,
    Down,
}
impl Index {
    pub fn change(
        &self,
        source: &str,
        id: usize,
        op: Operation,
        field: &str,
        raw: &str,
    ) -> Result<Vec<Edit>> {
        ensure!(
            !self.blocked && !self.comments,
            "请在完整的 JSON 上操作，有注释的区间请直接编辑"
        );
        let e = &self.entries[id];
        match op {
            Operation::Add => {
                ensure!(matches!(e.kind, Kind::Map | Kind::List), "请选择对象或数组");
                serde_json::from_str::<serde::de::IgnoredAny>(raw)?;
                let mut value = if self.children(id).next().is_some() {
                    ",".to_string()
                } else {
                    String::new()
                };
                if e.kind == Kind::Map {
                    ensure!(
                        !self.children(id).any(|(_, c)| c.key == field),
                        "这个字段已存在"
                    );
                    write!(value, "{}: ", quote(field))?;
                }
                value.push_str(raw);
                let p = e.value.end - 1;
                Ok(vec![(p..p, value)])
            }
            _ => {
                let parent = e.parent.context("不能移除根节点")?;
                let siblings: Vec<_> = self.children(parent).map(|(_, e)| e.span.clone()).collect();
                let i = siblings
                    .iter()
                    .position(|r| r == &e.span)
                    .context("找不到相邻项")?;
                if matches!(op, Operation::Delete) {
                    let r = if i + 1 < siblings.len() {
                        e.span.start..siblings[i + 1].start
                    } else if i > 0 {
                        siblings[i - 1].end..e.span.end
                    } else {
                        e.span.clone()
                    };
                    return Ok(vec![(r, String::new())]);
                }
                ensure!(self.entries[parent].kind == Kind::List, "只支持移动数组项");
                let j = if matches!(op, Operation::Up) {
                    i.checked_sub(1).context("已经是第一项")?
                } else {
                    i + 1
                };
                let other = siblings.get(j).context("已经是最后一项")?.clone();
                Ok(vec![
                    (other.clone(), source[e.span.clone()].into()),
                    (e.span.clone(), source[other].into()),
                ])
            }
        }
    }

    /// Emit a copy from the restricted JSON data model. Alias graphs,
    /// implicit keys and tagged/block scalars cannot be serialized this way.
    pub fn convert(&self, s: &str, yaml: bool) -> Result<String> {
        ensure!(
            !self.blocked && !self.ambiguous && !self.entries.is_empty(),
            "存在重复键、复杂键或语法错误，无法无损确定值"
        );
        ensure!(
            self.entries.iter().filter(|e| e.parent.is_none()).count() == 1,
            "请先选择单个文档"
        );
        let mut out = String::new();
        self.emit(s, 0, yaml, 0, &mut out)?;
        if yaml {
            out.push('\n')
        } else {
            out = format_json(&out, Language::Json, false, false)?
        }
        Ok(out)
    }
    fn emit(&self, s: &str, id: usize, yaml: bool, indent: usize, out: &mut String) -> Result<()> {
        let e = &self.entries[id];
        let raw = &s[e.value.clone()];
        ensure!(!e.protected, "{} 包含共享锚点、标签或多行标量", e.path);
        match e.kind {
            Kind::Map | Kind::List => {
                let obj = e.kind == Kind::Map;
                let mut children = self.children(id).peekable();
                let flow = !yaml || children.peek().is_none();
                if flow {
                    out.push(if obj { '{' } else { '[' })
                }
                for (i, (n, child)) in children.enumerate() {
                    if yaml {
                        if i > 0 || indent > 0 {
                            out.push('\n')
                        }
                        out.push_str(&"  ".repeat(indent));
                        if !obj {
                            out.push('-')
                        }
                    } else if i > 0 {
                        out.push(',')
                    }
                    if obj {
                        write!(out, "{}:", quote(&child.key))?
                    }
                    if yaml && (child.kind.scalar() || self.children(n).next().is_none()) {
                        out.push(' ')
                    }
                    self.emit(s, n, yaml, indent + 1, out)?;
                }
                if flow {
                    out.push(if obj { '}' } else { ']' })
                }
            }
            Kind::String => out.push_str(&quote(&unquote(raw)?)),
            Kind::Null => out.push_str("null"),
            Kind::Bool => out.push_str(&raw.to_ascii_lowercase()),
            Kind::Number => {
                serde_json::from_str::<serde::de::IgnoredAny>(raw)
                    .context("非 JSON 数字，请先手动转换")?;
                out.push_str(raw)
            }
            _ => bail!("{} 包含别名或不支持的结构", e.path),
        }
        Ok(())
    }
    pub fn validate(&mut self, s: &str, schema: &Value) -> Result<()> {
        if self.blocked {
            return Ok(());
        }
        let value: Value = serde_json::from_str(&self.convert(s, false)?)?;
        let validator = jsonschema::validator_for(schema)?;
        for err in validator.iter_errors(&value).take(200) {
            let path = err.instance_path().to_string();
            let at = self.find(&path).map_or(0, |i| self.entries[i].value.start);
            self.issue(at, format!("Schema 校验失败 {path}　{err}"), true)
        }
        for (i, e) in self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.kind == Kind::Map)
        {
            let mut sub = schema;
            for name in e.path.split('/').skip(1) {
                sub = sub
                    .pointer(&format!("/properties/{name}"))
                    .or_else(|| sub.get("items"))
                    .unwrap_or(&Value::Null);
                if let Some(reference) = sub
                    .get("$ref")
                    .and_then(Value::as_str)
                    .and_then(|r| r.strip_prefix('#'))
                {
                    sub = schema.pointer(reference).unwrap_or(&Value::Null)
                }
            }
            if let Some(map) = sub.get("properties").and_then(Value::as_object) {
                for (name, prop) in map {
                    if self.hints.len() >= 500 {
                        return Ok(());
                    }
                    if !self.children(i).any(|(_, child)| child.key == *name) {
                        let ty = prop.get("type").and_then(Value::as_str).unwrap_or("");
                        self.hints
                            .push((format!("{}/{}", e.path, pointer(name)), ty.to_string()))
                    }
                }
            }
        }
        Ok(())
    }
}
pub fn preview(before: &str, after: &str) -> String {
    similar::TextDiff::configure()
        .timeout(std::time::Duration::from_millis(150))
        .diff_lines(before, after)
        .unified_diff()
        .context_radius(2)
        .to_string()
        .chars()
        .take(16000)
        .collect()
}
pub fn apply(src: &str, mut edits: Vec<(Range<usize>, String)>) -> Result<String> {
    edits.sort_by_key(|e| e.0.start);
    let mut out = String::new();
    let mut pos = 0;
    for (r, v) in edits {
        ensure!(src.get(r.clone()).is_some(), "无效范围");
        out.push_str(src.get(pos..r.start).context("修改区间重叠")?);
        out.push_str(&v);
        pos = r.end;
    }
    out.push_str(&src[pos..]);
    Ok(out)
}

impl Index {
    /// Suggest one key without reserializing a mapping. Block YAML is
    /// inserted before the first key at its exact indentation. Validate the
    /// resulting path, since a sequence marker can make that unsafe.
    pub fn complete_key(
        &self,
        src: &str,
        lang: Language,
        id: usize,
        key: &str,
        literal: &str,
    ) -> Result<Edit> {
        let object = self.entries.get(id).context("对象已失效")?;
        ensure!(
            object.kind == Kind::Map && !self.blocked && !self.ambiguous && !object.protected,
            "该映射需要手工确认"
        );
        ensure!(
            !self.children(id).any(|(_, child)| child.key == key),
            "字段已存在"
        );
        let start = object.value.start;
        let name = quote(key);
        let edit = if src[start..].starts_with('{') {
            let pos = start + 1;
            let comma = if self.children(id).next().is_some() {
                ", "
            } else {
                ""
            };
            (pos..pos, format!("{name}: {literal}{comma}"))
        } else {
            ensure!(lang == Language::Yaml, "请选择映射");
            let line = src[..start].rsplit('\n').next().unwrap_or("");
            ensure!(line.trim().is_empty(), "请在原文中补全这一行内映射");
            (start..start, format!("{name}: {literal}\n{line}"))
        };
        let candidate = apply(src, vec![edit.clone()])?;
        let check = analyze(lang, &candidate, true);
        ensure!(
            !check.blocked
                && check.entries.len() == self.entries.len() + 1
                && check
                    .find(&format!("{}/{}", object.path, pointer(key)))
                    .is_ok(),
            "补全会改变原有结构"
        );
        Ok(edit)
    }
}
