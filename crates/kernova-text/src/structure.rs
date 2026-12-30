//! Range-based indexes, never used as a serialization format for saves.
use crate::Language;
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::{HashMap, HashSet},
    ops::{ControlFlow, Range},
    time::{Duration, Instant},
};
use tree_sitter::{Node, ParseOptions, Parser};
pub type Edit = (Range<usize>, String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Map,
    List,
    String,
    Number,
    Bool,
    Null,
    Anchor,
    Alias,
    Opaque,
    Symbol,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Map => "对象",
            Self::List => "数组",
            Self::String => "字符串",
            Self::Number => "数字",
            Self::Bool => "布尔值",
            Self::Null => "空值",
            Self::Anchor => "锚点",
            Self::Alias => "别名",
            Self::Opaque => "原文",
            Self::Symbol => "符号",
        }
    }
    pub fn scalar(self) -> bool {
        matches!(self, Self::String | Self::Number | Self::Bool | Self::Null)
    }
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub key: String,
    pub path: String,
    pub span: Range<usize>,
    pub value: Range<usize>,
    pub line: usize,
    pub parent: Option<usize>,
    pub kind: Kind,
    pub target: Option<Range<usize>>,
    pub protected: bool,
    /// Whether the single-line field can show the complete decoded scalar.
    /// Values that do not fit are still navigable and can be copied.
    pub inline: bool,
}
#[derive(Clone, Debug)]
pub struct Issue {
    pub at: usize,
    pub message: String,
    pub error: bool,
}
#[derive(Default, Debug)]
pub struct Index {
    pub entries: Vec<Entry>,
    pub issues: Vec<Issue>,
    pub hints: Vec<(String, String)>,
    pub blocked: bool,
    pub comments: bool,
    pub ambiguous: bool,
}
impl Index {
    pub fn issue(&mut self, at: usize, message: impl Into<String>, error: bool) {
        if self.issues.len() < 1000 {
            self.issues.push(Issue {
                at,
                message: message.into(),
                error,
            })
        }
    }
    pub fn current(&self, at: usize) -> Option<usize> {
        // Entries are in source order. Walk upwards from the nearest
        // preceding token instead of scanning the whole tree on every caret move.
        let mut i = self
            .entries
            .partition_point(|e| e.span.start <= at)
            .checked_sub(1)?;
        loop {
            let e = &self.entries[i];
            if at <= e.span.end {
                return Some(i);
            }
            i = e.parent?;
        }
    }
    pub fn find(&self, pointer: &str) -> Result<usize> {
        let mut candidates = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.path == pointer);
        let (id, _) = candidates.next().context("没有这个路径")?;
        ensure!(
            candidates.next().is_none(),
            "路径重复，请在大纲中选择具体位置"
        );
        Ok(id)
    }
    pub fn children(&self, id: usize) -> impl Iterator<Item = (usize, &Entry)> {
        self.entries
            .iter()
            .enumerate()
            .skip(id + 1)
            .take_while(move |(_, e)| e.span.start < self.entries[id].value.end)
            .filter(move |(_, e)| e.parent == Some(id))
    }
    pub fn edit(&self, src: &str, lang: Language, id: usize, new: &str) -> Result<Edit> {
        ensure!(!self.blocked, "语法尚未完整，请先修复问题");
        let e = self.entries.get(id).context("索引已变化")?;
        ensure!(e.inline, "此片段请直接在原文中编辑");
        let raw = src.get(e.value.clone()).context("索引已变化")?;
        if unquote(raw)? == new {
            // Preserve the spelling of an unchanged escape such as "\u0041".
            return Ok((e.value.clone(), raw.to_owned()));
        }
        let quoted = raw.starts_with(['"', '\'']);
        let (mut r, mut v) = (e.value.clone(), new.to_owned());
        if e.kind == Kind::String {
            if quoted {
                r.start += 1;
                r.end -= 1;
                v = if raw.starts_with('\'') {
                    new.replace('\'', "''")
                } else {
                    let q = quote(new);
                    q[1..q.len() - 1].to_string()
                }
            } else {
                ensure!(!new.contains(['\n', '\r']), "多行文本请直接编辑原文");
                if !plain_string(new) {
                    v = quote(new)
                }
            }
        } else {
            ensure!(
                !new.contains(char::is_whitespace) && !new.is_empty(),
                "请输入一个同类型的值"
            );
        }
        let mut changed = src.to_string();
        changed.replace_range(r.clone(), &v);
        let new_index = analyze(lang, &changed, true);
        ensure!(
            !new_index.blocked
                && new_index.entries.len() == self.entries.len()
                && new_index.entries.get(id).is_some_and(|x| x.kind == e.kind
                    && x.path == e.path
                    && x.value.start == e.value.start
                    && x.value.len() + r.len() == e.value.len() + v.len()),
            "类型或结构会改变，请直接编辑源码"
        );
        Ok((r, v))
    }
}
pub fn quote(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}
fn plain_string(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | ' '))
        && !s.starts_with(['-', '.'])
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && !matches!(
            s.to_ascii_lowercase().as_str(),
            "null" | "true" | "false" | "on" | "off" | "yes" | "no"
        )
}
pub fn unquote(s: &str) -> Result<String> {
    if s.starts_with('"') {
        return Ok(serde_json::from_str(s)?);
    }
    if s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2 {
        return Ok(s[1..s.len() - 1].replace("''", "'"));
    }
    Ok(s.to_string())
}
pub fn pointer(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}
pub fn analyze(lang: Language, src: &str, trailing: bool) -> Index {
    let mut out = Index::default();
    if src.len() > 16 * 1024 * 1024 || src.split('\n').any(|l| l.len() > crate::MAX_LINE) {
        out.blocked = true;
        out.issue(0, "内容或单行过长，结构分析暂停", false);
        return out;
    }
    if !lang.structured() {
        return crate::symbols::index(lang, src);
    }
    let mut parser = Parser::new();
    let yaml = lang == Language::Yaml;
    let grammar = if yaml {
        tree_sitter_yaml::LANGUAGE
    } else {
        tree_sitter_json::LANGUAGE
    };
    parser.set_language(&grammar.into()).unwrap();
    let mut b = Builder {
        src,
        yaml,
        out: &mut out,
        base: 0,
        row: 0,
        anchors: HashMap::new(),
        deadline: Instant::now() + Duration::from_secs(4),
        remaining: 120_000,
        path_budget: 32 * 1024 * 1024,
    };
    let result = if lang == Language::Jsonl {
        let mut result = Ok(());
        for (n, line) in src.split_inclusive('\n').enumerate() {
            b.row = n;
            if !line.trim().is_empty() {
                let base = b.base;
                let errors = b.out.issues.len();
                if let Err(e) = b.document(&mut parser, line, &format!("/{n}")) {
                    result = Err(e);
                    break;
                }
                if b.out.issues.len() > errors && b.out.issues[errors..].iter().any(|d| d.error) {
                    b.out
                        .issue(base, format!("第 {} 行无法作为 JSON 读取", n + 1), true)
                }
                b.out.blocked = false;
            }
            b.base += line.len();
        }
        result
    } else if lang == Language::Jsonc {
        match mask(src, trailing) {
            Ok(masked) => {
                b.out.comments = masked != src;
                b.document(&mut parser, &masked, "")
            }
            Err(e) => {
                b.out.blocked = true;
                b.out.issue(0, e.to_string(), true);
                Ok(())
            }
        }
    } else {
        b.document(&mut parser, src, "")
    };
    if let Err(error) = result {
        out.blocked = true;
        out.entries.clear();
        out.issue(0, error.to_string(), true);
    }
    out.issues.sort_by_key(|p| p.at);
    out
}
pub(crate) fn mask(src: &str, trailing: bool) -> Result<String> {
    let mut v = src.as_bytes().to_vec();
    let mut i = 0;
    let mut comma = None;
    while i < v.len() {
        match v[i] {
            b'"' => {
                comma = None;
                i += 1;
                while i < v.len() && v[i] != b'"' {
                    if v[i] == b'\\' {
                        i += 1
                    }
                    i += 1
                }
            }
            b'/' if v.get(i + 1) == Some(&b'/') => {
                while i < v.len() && v[i] != b'\n' {
                    v[i] = b' ';
                    i += 1
                }
                continue;
            }
            b'/' if v.get(i + 1) == Some(&b'*') => {
                let j = i;
                i += 2;
                while i + 1 < v.len() && &v[i..i + 2] != b"*/" {
                    i += 1
                }
                ensure!(i + 1 < v.len(), "块注释缺少结束符");
                for b in &mut v[j..i + 2] {
                    if *b != b'\n' {
                        *b = b' '
                    }
                }
                i += 2;
                continue;
            }
            b',' => {
                // Only a separator following a value can be a trailing comma.
                comma = v[..i]
                    .iter()
                    .rev()
                    .copied()
                    .find(|c| !c.is_ascii_whitespace())
                    .filter(|c| !matches!(c, b'{' | b'[' | b',' | b':'))
                    .map(|_| i);
            }
            b'}' | b']' if trailing => {
                if let Some(j) = comma.take() {
                    v[j] = b' '
                }
            }
            b if !b.is_ascii_whitespace() => comma = None,
            _ => {}
        }
        i += 1;
    }
    Ok(String::from_utf8(v)?)
}
struct Builder<'a> {
    src: &'a str,
    yaml: bool,
    out: &'a mut Index,
    base: usize,
    row: usize,
    anchors: HashMap<String, Range<usize>>,
    deadline: Instant,
    remaining: usize,
    path_budget: usize,
}
impl Builder<'_> {
    fn document(&mut self, p: &mut Parser, s: &str, path: &str) -> Result<()> {
        if self.yaml && s.contains("%YAML 1.1") {
            self.out
                .issue(0, "版本声明为 1.1，类型提示按 YAML 1.2 解释", false)
        }
        if !self.yaml
            && let Err(e) = serde_json::from_str::<serde::de::IgnoredAny>(s)
        {
            let pos = s
                .split_inclusive('\n')
                .take(e.line().saturating_sub(1))
                .map(str::len)
                .sum::<usize>()
                + e.column().saturating_sub(1);
            let at = s.floor_char_boundary(pos.min(s.len()));
            self.out.issue(self.base + at, e.to_string(), true);
            self.out.blocked = true;
            return Ok(());
        }
        // The bundled JSON grammar only accepts a minus in the exponent.
        // Serde has checked the spelling. Preserve byte offsets in the syntax-only copy.
        let patched = (!self.yaml && (s.contains("e+") || s.contains("E+")))
            .then(|| s.replace("e+", "e-").replace("E+", "E-"));
        let s = patched.as_deref().unwrap_or(s);
        let deadline = self.deadline;
        let mut budget = |_: &tree_sitter::ParseState| {
            if Instant::now() > deadline {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let tree = p
            .parse_with_options(
                &mut |i, _| &s.as_bytes()[i..],
                None,
                Some(ParseOptions::new().progress_callback(&mut budget)),
            )
            .context("分析超时，保留源码编辑")?;
        let root = tree.root_node();
        if root.has_error() {
            let mut n = root;
            while let Some(child) = (0..n.child_count())
                .filter_map(|i| n.child(i))
                .find(|c| c.has_error())
            {
                n = child
            }
            self.out.issue(
                self.base + n.start_byte(),
                if self.yaml {
                    "YAML 语法不完整，请检查缩进和引号"
                } else {
                    "JSON 语法错误"
                },
                true,
            );
            self.out.blocked = true;
            return Ok(());
        }
        let docs: Vec<_> = children(root)
            .filter(|n| !self.yaml || n.kind() == "document")
            .collect();
        for (i, doc) in docs.iter().enumerate() {
            self.anchors.clear();
            let (n, key, ptr) = if self.yaml {
                let Some(n) =
                    children(*doc).find(|x| matches!(x.kind(), "block_node" | "flow_node"))
                else {
                    continue;
                };
                (
                    n,
                    format!("文档 {}", i + 1),
                    if docs.len() > 1 {
                        format!("/@{}", i + 1)
                    } else {
                        String::new()
                    },
                )
            } else {
                (
                    *doc,
                    if path.is_empty() {
                        "根".to_owned()
                    } else {
                        format!("第 {} 行", self.row + 1)
                    },
                    path.to_owned(),
                )
            };
            self.walk(n, (key, ptr), None, None, false, 0)?;
        }
        Ok(())
    }
    fn range(&self, n: Node) -> Range<usize> {
        self.base + n.start_byte()..self.base + n.end_byte()
    }
    fn walk(
        &mut self,
        mut n: Node,
        key_path: (String, String),
        parent: Option<usize>,
        span: Option<Range<usize>>,
        mut protected: bool,
        depth: usize,
    ) -> Result<()> {
        ensure!(
            depth < 72 && self.remaining > 0 && Instant::now() < self.deadline,
            "嵌套或节点超出预算，已暂停结构编辑"
        );
        self.remaining -= 1;
        let (key, path) = key_path;
        ensure!(
            path.len() < 4096 && path.len() + key.len() <= self.path_budget,
            "路径过长或累计路径超出预算"
        );
        self.path_budget -= path.len() + key.len();
        let span = span.unwrap_or_else(|| self.range(n));
        while matches!(
            n.kind(),
            "block_node" | "flow_node" | "block_sequence_item" | "plain_scalar"
        ) {
            let mut next = None;
            for child in children(n) {
                match child.kind() {
                    "anchor" | "tag" => {
                        let r = self.range(child);
                        protected = true;
                        if child.kind() == "anchor" {
                            self.anchors.insert(self.src[r.clone()][1..].into(), r);
                        }
                    }
                    _ => next = Some(child),
                }
            }
            if let Some(c) = next { n = c } else { break }
        }
        let value = self.range(n);
        let raw = &self.src[value.clone()];
        let mut target = None;
        let kind = match n.kind() {
            "object" | "block_mapping" | "flow_mapping" => Kind::Map,
            "array" | "block_sequence" | "flow_sequence" => Kind::List,
            "string" | "string_scalar" | "single_quote_scalar" | "double_quote_scalar" => {
                Kind::String
            }
            "number" | "integer_scalar" | "float_scalar" => Kind::Number,
            "true" | "false" | "boolean_scalar" => Kind::Bool,
            "null" | "null_scalar" => Kind::Null,
            "alias" => {
                target = self.anchors.get(&raw[1..]).cloned();
                if target.is_none() {
                    self.out.issue(value.start, format!("未知别名 {raw}"), true)
                }
                Kind::Alias
            }
            _ => Kind::Opaque,
        };
        if self.yaml {
            if kind.scalar() && (raw.contains('\n') || raw.len() > 65536) {
                protected = true
            }
            if key == "<<" {
                self.out.issue(
                    value.start,
                    format!(
                        "合并来源 {}，请定位源锚点",
                        raw.chars().take(80).collect::<String>()
                    ),
                    false,
                );
                protected = true
            }
            if matches!(raw, "on" | "off" | "yes" | "no") {
                self.out.issue(
                    value.start,
                    "YAML 1.2 字符串，旧解析器可能视为布尔值",
                    false,
                )
            }
        }
        let inline = kind.scalar()
            && !protected
            && raw.len() <= 65536
            && (!raw.starts_with('"')
                || !raw.contains('\\')
                || unquote(raw).is_ok_and(|v| !v.contains(['\r', '\n', '\0'])));
        let id = self.out.entries.len();
        self.out.entries.push(Entry {
            inline,
            key,
            path: path.clone(),
            span,
            value: value.clone(),
            line: self.row + n.start_position().row + 1,
            parent,
            kind,
            target,
            protected,
        });
        if kind == Kind::Map || kind == Kind::List {
            let mut seen = HashMap::new();
            let mut warned = HashSet::new();
            for (i, c) in children(n).enumerate() {
                let (key, v) = if kind == Kind::Map {
                    let Some(k) = c.child_by_field_name("key") else {
                        self.out.ambiguous = true;
                        continue;
                    };
                    let r = self.range(k);
                    if r.len() > 4096 {
                        bail!("键名过长")
                    }
                    let spelling = &self.src[r.clone()];
                    let decoded = unquote(spelling);
                    if decoded.is_err()
                        || (self.yaml && (!yaml_string_key(k) || spelling.contains('\n')))
                    {
                        // JSON has only string keys. Never turn a typed or unsupported
                        // YAML key into a different key by quoting its source spelling.
                        self.out.ambiguous = true;
                        self.out.issue(
                            r.start,
                            "键名无法安全映射为 JSON 字符串，已暂停转换与 Schema 校验",
                            false,
                        );
                    }
                    let key = decoded.unwrap_or_else(|_| spelling.into());
                    if let Some(&at) = seen.get(&key) {
                        if warned.insert(at) {
                            self.out.issue(at, format!("重复键 {key}"), true)
                        }
                        self.out.issue(r.start, format!("重复键 {key}"), true);
                        self.out.ambiguous = true;
                    } else {
                        seen.insert(key.clone(), r.start);
                    }
                    let Some(v) = c.child_by_field_name("value") else {
                        self.out.ambiguous = true;
                        continue;
                    };
                    if self.yaml
                        && (k.kind() != "flow_node"
                            || self.src[r].starts_with(['[', '{', '?', '!', '&', '*']))
                    {
                        self.out.ambiguous = true;
                        continue;
                    }
                    (key, v)
                } else {
                    (i.to_string(), c)
                };
                let ptr = format!("{path}/{}", pointer(&key));
                self.walk(
                    v,
                    (key, ptr),
                    Some(id),
                    Some(self.range(c)),
                    protected,
                    depth + 1,
                )?;
            }
        }
        Ok(())
    }
}
fn yaml_string_key(mut n: Node<'_>) -> bool {
    while matches!(n.kind(), "flow_node" | "plain_scalar") {
        let mut parts = children(n);
        let Some(child) = parts.next() else {
            return false;
        };
        if parts.next().is_some() {
            return false;
        }
        n = child;
    }
    matches!(
        n.kind(),
        "string_scalar" | "single_quote_scalar" | "double_quote_scalar"
    )
}
fn children(n: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    let mut cursor = n.walk();
    let mut more = cursor.goto_first_child();
    std::iter::from_fn(move || {
        while more {
            let c = cursor.node();
            more = cursor.goto_next_sibling();
            if c.is_named() && c.kind() != "comment" {
                return Some(c);
            }
        }
        None
    })
}
