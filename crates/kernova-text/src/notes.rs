//! Local, passive Markdown indexing. No fetching or evaluating links.
use crate::{
    Edit, Language,
    search::{self, Batch, Proposal},
    sensitive,
};
use anyhow::{Context, Result, ensure};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};
use std::{
    collections::BTreeMap,
    ops::Range,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Debug, Clone)]
pub struct Link {
    pub target: PathBuf,
    pub anchor: String,
    pub range: Range<usize>,
    pub wiki: bool,
}
#[derive(Debug)]
pub struct Region {
    pub label: String,
    pub lang: Language,
    pub at: Range<usize>,
}
pub fn regions(s: &str) -> Vec<Region> {
    let mut result = vec![];
    if let Some((first, tail)) = s.split_once('\n')
        && first.trim_end() == "---"
    {
        let start = first.len() + 1;
        let mut end = start;
        for line in tail.split_inclusive('\n') {
            if matches!(line.trim_end(), "---" | "...") {
                let body = &s[start..end];
                if !body.starts_with('\n')
                    && body.lines().any(|l| {
                        l.split_once(':').is_some_and(|(k, v)| {
                            !k.trim().is_empty()
                                && (v.is_empty() || v.starts_with(char::is_whitespace))
                        })
                    })
                {
                    result.push(Region {
                        label: "文件属性".into(),
                        lang: Language::Yaml,
                        at: start..end,
                    })
                }
                break;
            }
            end += line.len();
        }
    }
    let mut previous = 0;
    let mut line = 1;
    for (event, r) in Parser::new_ext(s, Options::ENABLE_GFM).into_offset_iter() {
        if result.len() == 300 {
            break;
        }
        if let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) = event {
            let raw = &s[r.clone()];
            let Some((first, rest)) = raw.split_once('\n') else {
                continue;
            };
            if first.starts_with(char::is_whitespace) || first.starts_with('>') {
                continue;
            }
            let Some(last) = rest.rfind('\n') else {
                continue;
            };
            let fence = first.chars().next().unwrap_or('`');
            if !rest[last + 1..]
                .trim()
                .starts_with(&fence.to_string().repeat(3))
            {
                continue;
            }
            let name = info.split_whitespace().next().unwrap_or("");
            let lang = Language::detect(Path::new(&format!("x.{name}")));
            let start = r.start + first.len() + 1;
            if lang != Language::Text {
                line += s[previous..start].matches('\n').count();
                previous = start;
                result.push(Region {
                    label: format!("{}（第 {line} 行）", lang.label()),
                    lang,
                    at: start..start + last + 1,
                })
            }
        }
    }
    result
}
pub fn resolve(root: &Path, base: &Path, relative: &str) -> Option<PathBuf> {
    if relative.contains([':', '\\', '\0']) || relative.starts_with('/') || relative.is_empty() {
        return None;
    }
    let mut path = base.to_path_buf();
    for c in Path::new(relative).components() {
        match c {
            Component::Normal(p) => path.push(p),
            Component::CurDir => continue,
            Component::ParentDir => {
                if path == root || !path.pop() {
                    return None;
                }
            }
            _ => return None,
        }
        if !path.starts_with(root) || path.is_symlink() {
            return None;
        }
    }
    (!sensitive(&path) && path.starts_with(root)).then_some(path)
}
fn relative(from: &Path, to: &Path) -> String {
    let shared = from
        .components()
        .zip(to.components())
        .take_while(|(a, b)| a == b)
        .count();
    let mut path = PathBuf::new();
    for _ in shared..from.components().count() {
        path.push("..")
    }
    path.extend(to.components().skip(shared));
    path.to_string_lossy().replace('\\', "/")
}
pub fn links(root: &Path, note: &Path, s: &str, wiki: bool) -> Vec<Link> {
    let mut out = vec![];
    let mut literal = vec![];
    let mut add = |start: usize, href: &str, is_wiki: bool| {
        let (name, anchor) = href.split_once('#').unwrap_or((href, ""));
        let Ok(path) = percent_encoding::percent_decode_str(name).decode_utf8() else {
            return;
        };
        let mut path = path.into_owned();
        if is_wiki && Path::new(&path).extension().is_none() && !path.is_empty() {
            path.push_str(".md")
        }
        let target = if path.is_empty() {
            note.to_owned()
        } else {
            let Some(p) = resolve(root, note.parent().unwrap_or(root), &path) else {
                return;
            };
            p
        };
        out.push(Link {
            target,
            anchor: percent_encoding::percent_decode_str(anchor)
                .decode_utf8_lossy()
                .into_owned(),
            range: start..start + name.len(),
            wiki: is_wiki,
        })
    };
    for (ev, r) in
        Parser::new_ext(s, Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES).into_offset_iter()
    {
        match ev {
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                if let Some((_, dest)) = s[r.clone()].split_once("](")
                    && let Some(k) = dest.find(&*dest_url)
                {
                    add(r.end - dest.len() + k, &dest_url, false);
                }
            }
            Event::Start(Tag::CodeBlock(_)) | Event::Code(_) | Event::Html(_) => literal.push(r),
            _ => {}
        }
    }
    if wiki {
        let mut skip = 0;
        for (pos, _) in s.match_indices("[[") {
            while skip < literal.len() && literal[skip].end <= pos {
                skip += 1
            }
            if literal.get(skip).is_some_and(|r| r.contains(&pos)) || s[..pos].ends_with('\\') {
                continue;
            }
            let end = s.floor_char_boundary((pos + 4096).min(s.len()));
            if let Some((inner, _)) = s[pos + 2..end].split_once("]]")
                && !inner.contains(['\n', '['])
            {
                add(pos + 2, inner.split('|').next().unwrap_or(""), true)
            }
        }
    }
    out
}
#[derive(Debug)]
pub struct Note {
    pub path: PathBuf,
    pub links: Vec<Link>,
    pub headings: Vec<(String, usize)>,
}
pub fn library(
    root: &Path,
    opened: &BTreeMap<PathBuf, String>,
    wiki: bool,
    cancel: &AtomicBool,
    headings: impl Fn(&str) -> Vec<(String, usize)>,
) -> Result<Vec<Note>> {
    let mut out = vec![];
    for path in search::paths(root, "*.md;*.markdown;*.MD", cancel)? {
        ensure!(!cancel.load(Ordering::Relaxed), "已取消");
        let s = if let Some(s) = opened.get(&path) {
            s.clone()
        } else if let Ok((_, f)) = search::read_text(&path) {
            f.text
        } else {
            continue;
        };
        let headings = headings(&s);
        out.push(Note {
            links: links(root, &path, &s, wiki),
            path,
            headings,
        })
    }
    Ok(out)
}
pub fn move_plan(
    root: &Path,
    from: &Path,
    to: &Path,
    opened: &BTreeMap<PathBuf, String>,
    wiki: bool,
    cancel: &AtomicBool,
) -> Result<Batch> {
    ensure!(
        from.starts_with(root)
            && to.starts_with(root)
            && !sensitive(from)
            && !sensitive(to)
            && from.is_file()
            && !from.is_symlink()
            && !to.exists()
            && to.parent().is_some_and(Path::is_dir),
        "目标必须是库中不存在的文件，父目录须存在"
    );
    let mut batch = Batch::default();
    for n in library(root, opened, wiki, cancel, |_| vec![])? {
        let moving = n.path == from;
        if !moving && !n.links.iter().any(|l| l.target == from) {
            continue;
        }
        let (s, raw) = if let Some(s) = opened.get(&n.path) {
            (s.clone(), None)
        } else {
            let (b, f) = search::read_text(&n.path)?;
            (f.text.clone(), Some((b, f)))
        };
        let base = if moving { to } else { &n.path }
            .parent()
            .context("无父目录")?;
        let mut edits: Vec<Edit> = vec![];
        for link in links(root, &n.path, &s, wiki) {
            if link.range.is_empty() || (!moving && link.target != from) {
                continue;
            }
            let destination = if link.target == from {
                to
            } else {
                &link.target
            };
            let mut name = relative(base, destination);
            if link.wiki && name.ends_with(".md") && !s[link.range.clone()].ends_with(".md") {
                name.truncate(name.len() - 3)
            } else if !link.wiki {
                const ESCAPE: &percent_encoding::AsciiSet = &percent_encoding::CONTROLS
                    .add(b' ')
                    .add(b'#')
                    .add(b'%')
                    .add(b'?')
                    .add(b'(')
                    .add(b')')
                    .add(b'<')
                    .add(b'>')
                    .add(b'[')
                    .add(b']')
                    .add(b'"');
                name = percent_encoding::utf8_percent_encode(&name, ESCAPE).to_string();
            }
            if name != s[link.range.clone()] {
                edits.push((link.range, name))
            }
        }
        if !edits.is_empty() {
            batch.files.push(Proposal::new(n.path, s, edits, raw)?)
        }
    }
    Ok(batch)
}
