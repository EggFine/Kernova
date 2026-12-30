use crate::{
    Edit, Encoding, Language, MAX_EDIT, Original, apply, preview, raw_candidate, sensitive,
};
use anyhow::{Context, Result, bail, ensure};
use regex::{Regex, RegexBuilder};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Literal,
    Escape,
    Regex,
}
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Query {
    pub pattern: String,
    pub replacement: String,
    pub mode: Mode,
    pub case: bool,
    pub whole: bool,
    pub filter: String,
}
fn escaped(s: &str) -> Result<String> {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match it.next() {
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            Some('\\') => '\\',
            _ => bail!("仅支持 \\n、\\t、\\r 和 \\\\"),
        })
    }
    Ok(out.replace("\r\n", "\n").replace('\r', "\n"))
}
impl Query {
    pub fn compile(&self) -> Result<Regex> {
        ensure!(!self.pattern.is_empty(), "请输入要查找的内容");
        let mut s = match self.mode {
            Mode::Literal => regex::escape(&self.pattern),
            Mode::Escape => regex::escape(&escaped(&self.pattern)?),
            Mode::Regex => self.pattern.clone(),
        };
        if self.whole {
            s = format!(r"\b(?:{s})\b")
        }
        Ok(RegexBuilder::new(&s)
            .multi_line(true)
            .case_insensitive(!self.case)
            .size_limit(4 << 20)
            .build()?)
    }
    pub fn plan(&self, re: &Regex, s: &str) -> Result<Vec<Edit>> {
        let replacement = if self.mode == Mode::Escape {
            escaped(&self.replacement)?
        } else {
            self.replacement.clone()
        };
        let mut out = Vec::new();
        let mut size = 0;
        for c in re.captures_iter(s) {
            let mut v = String::new();
            if self.mode == Mode::Regex {
                c.expand(&replacement, &mut v)
            } else {
                v.clone_from(&replacement)
            }
            size += v.len();
            ensure!(
                size < 32 << 20 && out.len() < 100000,
                "替换规模过大，请缩小范围"
            );
            out.push((c.get(0).unwrap().range(), v))
        }
        Ok(out)
    }
}
#[derive(Clone, Debug)]
pub struct Proposal {
    pub path: PathBuf,
    pub before: String,
    pub after: String,
    pub diff: String,
    pub count: usize,
    pub enabled: bool,
    pub disk: Option<(Vec<u8>, Vec<u8>)>,
}
impl Proposal {
    pub fn new(
        path: PathBuf,
        s: String,
        edits: Vec<Edit>,
        disk: Option<(Vec<u8>, Original)>,
    ) -> Result<Self> {
        let after = apply(&s, edits.clone())?;
        let diff = preview(&s, &after);
        let bytes = if let Some((bytes, f)) = disk {
            let out = f.bytes(&after, f.encoding, None)?;
            let check = Original::read(&out, Some(f.encoding));
            ensure!(
                check.warning.is_none() && check.text == after,
                "写回后内容与预览不一致"
            );
            Some((bytes, out))
        } else {
            None
        };
        Ok(Self {
            path,
            before: s,
            after,
            diff,
            count: edits.len(),
            enabled: true,
            disk: bytes,
        })
    }
}
#[derive(Default, Debug)]
pub struct Batch {
    pub files: Vec<Proposal>,
    pub messages: Vec<String>,
}
fn rules(root: &Path, filter: &str) -> Result<ignore::overrides::Override> {
    let mut rules = ignore::overrides::OverrideBuilder::new(root);
    for g in filter.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        rules.add(g)?;
    }
    Ok(rules.build()?)
}
pub fn paths(root: &Path, filter: &str, cancel: &AtomicBool) -> Result<Vec<PathBuf>> {
    let mut walk = ignore::WalkBuilder::new(root);
    walk.require_git(false)
        .overrides(rules(root, filter)?)
        .follow_links(false)
        .filter_entry(|e| {
            !sensitive(e.path())
                && !matches!(
                    e.file_name().to_str(),
                    Some("node_modules" | "target" | ".git")
                )
        });
    let mut files = vec![];
    for e in walk.build() {
        ensure!(!cancel.load(Ordering::Relaxed), "已取消");
        let Ok(e) = e else { continue };
        if e.file_type().is_some_and(|t| t.is_file()) && !sensitive(e.path()) {
            files.push(e.into_path())
        }
        ensure!(files.len() <= 100_000, "项目过大，请缩小目录")
    }
    files.sort();
    Ok(files)
}
pub fn read_text(path: &Path) -> Result<(Vec<u8>, Original)> {
    ensure!(
        !sensitive(path) && !path.is_symlink() && path.metadata()?.len() <= MAX_EDIT,
        "敏感、符号链接或超大文件"
    );
    ensure!(
        raw_candidate(path) || Language::detect(path) == Language::Csv,
        "办公文件不进行文本替换"
    );
    let bytes = fs::read(path)?;
    let f = Original::read(&bytes, None);
    ensure!(f.warning.is_none(), "编码不确定，请先单独打开确认");
    Ok((bytes, f))
}
pub fn search(
    root: Option<&Path>,
    opened: &BTreeMap<PathBuf, String>,
    q: &Query,
    cancel: &AtomicBool,
) -> Result<Batch> {
    let Some(root) = root else {
        return search_opened(None, opened, q, cancel);
    };
    let re = q.compile()?;
    search_files(paths(root, &q.filter, cancel)?, opened, q, re, cancel)
}

/// Match folder-relative globs against a selected project even if only one
/// of its files is open. With no project, start at the common directory.
pub fn search_opened(
    project: Option<&Path>,
    opened: &BTreeMap<PathBuf, String>,
    q: &Query,
    cancel: &AtomicBool,
) -> Result<Batch> {
    let re = q.compile()?;
    let rules = rules(Path::new(""), &q.filter)?;
    let common = opened.keys().next().and_then(|path| {
        path.ancestors()
            .skip(1)
            .find(|dir| opened.keys().all(|p| p.starts_with(dir)))
    });
    let files = opened
        .keys()
        .filter(|path| {
            let relative = project
                .and_then(|root| path.strip_prefix(root).ok())
                .or_else(|| common.and_then(|dir| path.strip_prefix(dir).ok()))
                .unwrap_or(path);
            !rules.matched(relative, false).is_ignore()
                && !relative
                    .ancestors()
                    .skip(1)
                    .any(|dir| rules.matched(dir, true).is_ignore())
                && !relative.components().any(|c| {
                    matches!(
                        c.as_os_str().to_str(),
                        Some("node_modules" | "target" | ".git")
                    )
                })
        })
        .cloned()
        .collect();
    search_files(files, opened, q, re, cancel)
}

fn search_files(
    files: Vec<PathBuf>,
    opened: &BTreeMap<PathBuf, String>,
    q: &Query,
    re: Regex,
    cancel: &AtomicBool,
) -> Result<Batch> {
    let mut batch = Batch::default();
    let mut budget = 0;
    for path in files {
        ensure!(!cancel.load(Ordering::Relaxed), "已取消");
        if sensitive(&path) {
            continue;
        }
        let (s, raw) = if let Some(s) = opened.get(&path) {
            (s.clone(), None)
        } else {
            let Ok((b, f)) = read_text(&path) else {
                continue;
            };
            (f.text.clone(), Some((b, f)))
        };
        if !re.is_match(&s) {
            continue;
        }
        if batch.files.len() >= 1000 || budget + s.len() > 64 << 20 {
            batch
                .messages
                .push("预览达到容量限制，请缩小搜索范围".into());
            break;
        }
        budget += s.len();
        let result = q
            .plan(&re, &s)
            .and_then(|edits| Proposal::new(path.clone(), s, edits, raw));
        match result {
            Ok(mut p) => {
                if p.diff.is_empty() {
                    p.diff = p
                        .before
                        .lines()
                        .enumerate()
                        .filter(|(_, l)| re.is_match(l))
                        .take(8)
                        .map(|(i, l)| {
                            format!("{}  {}\n", i + 1, l.chars().take(180).collect::<String>())
                        })
                        .collect()
                }
                batch.files.push(p)
            }
            Err(e) => batch.messages.push(format!("{}　{e}", path.display())),
        }
    }
    Ok(batch)
}
#[derive(Clone, Debug)]
pub struct Hit {
    pub offset: u64,
    pub line: usize,
    pub text: String,
}
/// Keep one bounded fragment. Adjacent fragments of long physical lines
/// overlap for literal matches. CRLF is a single terminator, including
/// when the CR is the last byte in a read.
pub fn stream(path: &Path, q: &Query, enc: Encoding, cancel: &AtomicBool) -> Result<Vec<Hit>> {
    use std::borrow::Cow;
    const FRAGMENT: usize = 256 * 1024;
    let re = q.compile()?;
    let mut reader = BufReader::with_capacity(65536, fs::File::open(path)?);
    let mut hits = Vec::new();
    let mut offset = 0;
    let mut line = 1;
    let (cr, lf): (&[u8], &[u8]) = match enc {
        Encoding::Le => (b"\r\0", b"\n\0"),
        Encoding::Be => (b"\0\r", b"\0\n"),
        _ => (b"\r", b"\n"),
    };
    let mut row = Vec::new();
    let mut after_cr = false;
    let mut matched = false;
    loop {
        ensure!(!cancel.load(Ordering::Relaxed), "已取消");
        let b = reader.fill_buf()?;
        let eof = b.is_empty();
        if std::mem::take(&mut after_cr) && b.starts_with(lf) {
            reader.consume(lf.len());
            offset += lf.len() as u64;
            continue;
        }
        let stop = if lf.len() == 2 {
            b.as_chunks::<2>()
                .0
                .iter()
                .position(|w| w == lf || w == cr)
                .map(|i| i * 2 + 2)
        } else {
            b.iter()
                .position(|c| matches!(c, b'\n' | b'\r'))
                .map(|n| n + 1)
        };
        let n = stop.unwrap_or(b.len());
        after_cr = stop.is_some() && b[..n].ends_with(cr);
        row.extend_from_slice(&b[..n]);
        reader.consume(n);
        let continues = stop.is_none() && !eof;
        if continues && row.len() < FRAGMENT {
            continue;
        }
        let mut consumed = row.len();
        if !matched && !row.is_empty() {
            let mut cut = row.len();
            if continues {
                // Do not split a multi-byte code point between fragments.
                for bytes in 0..=3 {
                    if enc.valid_prefix(&row[..row.len() - bytes]) {
                        cut -= bytes;
                        break;
                    }
                }
            }
            let raw = &row[..cut];
            let s = match enc {
                Encoding::Utf8 | Encoding::Bom => String::from_utf8_lossy(raw),
                _ => Cow::Owned(Original::read(raw, Some(enc)).text),
            };
            if let Some(m) = re.find(&s) {
                let start = s.floor_char_boundary(m.start().saturating_sub(60));
                let at = if row.len() > crate::PAGE as usize && start > 0 {
                    enc.encode(&s[..start], false).map_or(0, |v| v.len()) as u64
                } else {
                    0
                };
                hits.push(Hit {
                    offset: offset + at,
                    line,
                    text: s[start..].chars().take(220).collect(),
                });
                matched = true;
            } else if continues {
                let keep = if q.mode == Mode::Regex {
                    0
                } else {
                    q.pattern.len().saturating_mul(3).min(8192)
                };
                let start = s.floor_char_boundary(s.len().saturating_sub(keep));
                let overlap = enc.encode(&s[start..], false).map_or(0, |v| v.len());
                consumed = cut.saturating_sub(overlap).max(1);
            }
        }
        offset += consumed as u64;
        row.drain(..consumed);
        if stop.is_some() {
            line += 1;
            matched = false;
        }
        if eof || hits.len() >= 2000 {
            break;
        }
    }
    Ok(hits)
}
pub fn verify_source(path: &Path, expected: &[u8]) -> Result<()> {
    ensure!(
        !path.is_symlink() && !sensitive(path) && path.is_file(),
        "不能替换该文件"
    );
    let current = fs::read(path).context("无法复核文件")?;
    ensure!(current == expected, "文件已在外部改变，已跳过");
    Ok(())
}
pub fn checked_write(
    path: &Path,
    expected: &[u8],
    data: &[u8],
    save: impl FnOnce(&Path, &[u8]) -> Result<()>,
) -> Result<()> {
    verify_source(path, expected)?;
    save(path, data)
}
