use crate::{Edit, Language};
use anyhow::{Result, ensure};
use std::{collections::HashSet, ops::Range};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Duplicate,
    Up,
    Down,
    RemoveEmpty,
    Sort,
    Unique,
    Upper,
    Lower,
    Trim,
    Spaces,
    Tabs,
    Comment,
}
impl Action {
    pub const ALL: &[(Self, &str)] = &[
        (Self::Duplicate, "复制当前行到下方"),
        (Self::Up, "行上移"),
        (Self::Down, "行下移"),
        (Self::RemoveEmpty, "删除空白行"),
        (Self::Sort, "按行排序"),
        (Self::Unique, "按行去重"),
        (Self::Upper, "转大写"),
        (Self::Lower, "转小写"),
        (Self::Trim, "清除行尾空白"),
        (Self::Spaces, "缩进转空格"),
        (Self::Tabs, "缩进转 Tab"),
        (Self::Comment, "切换注释"),
    ];
    pub fn edits(
        self,
        s: &str,
        selections: Vec<Range<usize>>,
        lang: Language,
        tab: usize,
    ) -> Result<Vec<Edit>> {
        let mut edits = Vec::new();
        for sel in selections {
            ensure!(s.get(sel.clone()).is_some(), "无效选区");
            let mut r = match self {
                Self::Upper | Self::Lower if !sel.is_empty() => sel,
                Self::Duplicate | Self::Up | Self::Down | Self::Comment => whole_lines(s, sel),
                _ if sel.is_empty() => 0..s.len(),
                _ => whole_lines(s, sel),
            };
            let old = &s[r.clone()];
            let tab = tab.max(1);
            let new = match self {
                Self::Duplicate => format!("{old}\n{old}"),
                Self::Up if r.start > 0 => {
                    let prev_end = r.start - 1;
                    r.start = line_start(s, prev_end);
                    format!("{old}\n{}", &s[r.start..prev_end])
                }
                Self::Down if r.end < s.len() => {
                    let start = r.end + 1;
                    r.end = line_end(s, start);
                    format!("{}\n{old}", &s[start..r.end])
                }
                Self::Up | Self::Down => continue,
                Self::Upper => old.to_uppercase(),
                Self::Lower => old.to_lowercase(),
                _ => {
                    let trailing = old.ends_with('\n');
                    let mut rows: Vec<_> = old
                        .strip_suffix('\n')
                        .unwrap_or(old)
                        .split('\n')
                        .map(str::to_string)
                        .collect();
                    match self {
                        Self::Sort => rows.sort(),
                        Self::Unique => {
                            let mut seen = HashSet::new();
                            rows.retain(|l| seen.insert(l.clone()))
                        }
                        Self::RemoveEmpty => rows.retain(|l| !l.trim().is_empty()),
                        Self::Trim => {
                            for l in &mut rows {
                                l.truncate(l.trim_end().len())
                            }
                        }
                        Self::Tabs | Self::Spaces => {
                            for l in &mut rows {
                                let end = l.len() - l.trim_start_matches([' ', '\t']).len();
                                let n = visual(&l[..end], tab);
                                let prefix = if self == Self::Tabs {
                                    "\t".repeat(n / tab) + &" ".repeat(n % tab)
                                } else {
                                    " ".repeat(n)
                                };
                                l.replace_range(..end, &prefix);
                            }
                        }
                        Self::Comment => {
                            let (open, close) = match lang {
                                Language::Sql => ("-- ", ""),
                                Language::Rust | Language::Js | Language::Ts | Language::Jsonc => {
                                    ("// ", "")
                                }
                                Language::Html
                                | Language::Svg
                                | Language::Xml
                                | Language::Markdown => ("<!-- ", " -->"),
                                Language::Css => ("/* ", " */"),
                                Language::Ini => ("; ", ""),
                                _ => ("# ", ""),
                            };
                            let remove = rows
                                .iter()
                                .all(|l| l.trim_start().starts_with(open) && l.ends_with(close));
                            for l in &mut rows {
                                let start = l.len() - l.trim_start().len();
                                if remove {
                                    l.truncate(l.len() - close.len());
                                    l.replace_range(start..start + open.len(), "")
                                } else {
                                    l.insert_str(start, open);
                                    l.push_str(close)
                                }
                            }
                        }
                        _ => unreachable!(),
                    }
                    let mut v = rows.join("\n");
                    if trailing && !rows.is_empty() {
                        v.push('\n')
                    }
                    v
                }
            };
            if s[r.clone()] != new {
                edits.push((r, new))
            }
        }
        edits.sort_by_key(|e| e.0.start);
        edits.dedup();
        ensure!(
            edits
                .windows(2)
                .all(|pair| pair[0].0.end <= pair[1].0.start),
            "选区有重叠"
        );
        Ok(edits)
    }
}
fn line_start(s: &str, p: usize) -> usize {
    s[..p].rfind('\n').map_or(0, |i| i + 1)
}
fn line_end(s: &str, p: usize) -> usize {
    p + s[p..].find('\n').unwrap_or(s.len() - p)
}
pub fn whole_lines(s: &str, sel: Range<usize>) -> Range<usize> {
    line_start(s, sel.start)..if !sel.is_empty() && s[..sel.end].ends_with('\n') {
        sel.end - 1
    } else {
        line_end(s, sel.end)
    }
}
fn next(col: usize, grapheme: &str, tab: usize) -> usize {
    if grapheme == "\t" {
        col + tab - col % tab
    } else {
        col + grapheme.width()
    }
}
fn visual(s: &str, tab: usize) -> usize {
    s.graphemes(true).fold(0, |col, c| next(col, c, tab))
}
fn offset(s: &str, target: usize, tab: usize) -> usize {
    let mut col = 0;
    for (i, g) in s.grapheme_indices(true) {
        let end = next(col, g, tab);
        if end > target {
            return i;
        }
        col = end;
    }
    s.len()
}
pub fn rectangle(s: &str, r: Range<usize>, tab: usize) -> Vec<Range<usize>> {
    let tab = tab.max(1);
    let (start, end) = (line_start(s, r.start), line_start(s, r.end));
    let (a, b) = (visual(&s[start..r.start], tab), visual(&s[end..r.end], tab));
    let mut line = start;
    let mut out = Vec::new();
    while line <= end && out.len() < 10000 {
        let stop = line_end(s, line);
        let row = &s[line..stop];
        out.push(line + offset(row, a.min(b), tab)..line + offset(row, a.max(b), tab));
        line = stop + 1;
    }
    out
}
pub fn delta(old: &str, new: &str) -> Edit {
    let start = old.floor_char_boundary(
        old.bytes()
            .zip(new.bytes())
            .take_while(|(a, b)| a == b)
            .count(),
    );
    let suffix = old[start..]
        .bytes()
        .rev()
        .zip(new[start..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = old.len() - old.ceil_char_boundary(old.len() - suffix);
    (
        start..old.len() - suffix,
        new[start..new.len() - suffix].to_string(),
    )
}

pub fn merge(base: &str, ours: &str, theirs: &str) -> Result<String> {
    if ours == base || ours == theirs {
        return Ok(theirs.into());
    }
    if theirs == base {
        return Ok(ours.into());
    }
    let a = delta(base, ours);
    let b = delta(base, theirs);
    ensure!(
        a.0.start != b.0.start && (a.0.end <= b.0.start || b.0.end <= a.0.start),
        "更改重叠"
    );
    crate::apply(base, vec![a, b])
}

/// Keep marks on surviving lines. Never transfer a deleted mark to its neighbour.
pub fn relocate_rows(
    before: &str,
    after: &str,
    rows: &std::collections::BTreeSet<usize>,
) -> std::collections::BTreeSet<usize> {
    let old: Vec<_> = before.split('\n').collect();
    let new: Vec<_> = after.split('\n').collect();
    let diff = similar::TextDiff::configure()
        .timeout(std::time::Duration::from_millis(150))
        .diff_slices(&old, &new);
    let mut result = std::collections::BTreeSet::new();
    for op in diff.ops() {
        let (a, b) = (op.old_range(), op.new_range());
        if a.len() == b.len() {
            for &row in rows.range(a.clone()) {
                result.insert(row - a.start + b.start);
            }
        }
    }
    result
}
