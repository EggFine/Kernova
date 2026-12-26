//! Convert the Word 97 annotation story and character revision marks into
//! WordprocessingML. Apply only to a verified, contiguous Unicode story:
//! fast saves and unmatched field results must never move a comment.
use super::{formatting, offset, piece, properties, short, utf16};
use kernova_ooxml::tree::{Elem, Tree};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Review {
    paragraphs: Vec<String>,
    notes: Vec<Note>,
    edits: Vec<Edit>,
}

struct Note {
    author: String,
    text: String,
    from: usize,
    to: usize,
}
struct Edit {
    author: String,
    removed: bool,
    from: usize,
    to: usize,
    date: u32,
}

fn names(mut bytes: &[u8]) -> Option<Vec<String>> {
    let mut owners = Vec::new();
    while !bytes.is_empty() {
        let n = usize::from(short(bytes, 0)?);
        if n > 255 || owners.len() >= 65535 {
            return None;
        }
        let (s, rest) = bytes.get(2..)?.split_at_checked(2 * n)?;
        let name = utf16(s)?;
        if name.chars().any(char::is_control) {
            return None;
        }
        owners.push(name);
        bytes = rest;
    }
    Some(owners)
}

impl Review {
    pub fn read<'a>(word: &[u8], part: &impl Fn(usize) -> Option<&'a [u8]>) -> Option<Self> {
        let clx = part(33)?;
        let len = offset(word, 76)?;
        if len > 2_000_000 {
            return None;
        }
        let (at, main) = piece(word, clx, 0, len)?;
        let mut result = Self::default();
        // Convert CPs to visible text offsets, excluding reference marks.
        let mut positions = Vec::with_capacity(len + 1);
        let mut visible = 0;
        for cp in main.as_chunks::<2>().0 {
            positions.push(visible);
            match u16::from_le_bytes(*cp) {
                5 => {}
                13 => visible += 1,
                0..=31 => return None,
                _ => visible += 1,
            }
        }
        positions.push(visible);
        let body = utf16(main)?.replace('\x05', "");
        result.paragraphs = body
            .strip_suffix('\r')?
            .split('\r')
            .map(str::to_owned)
            .collect();
        if offset(word, 92)? > 0 {
            let start = (76..92)
                .step_by(4)
                .try_fold(0usize, |n, i| n.checked_add(offset(word, i)?))?;
            let (_, story) = piece(word, clx, start, offset(word, 92)?)?;
            let refs = part(4)?;
            let texts = part(5)?;
            let owners = names(part(36)?)?;
            let n = refs.len().checked_sub(4)? / 34;
            if n == 0 || n > 65535 || refs.len() != n * 34 + 4 {
                return None;
            }
            let bookmarks = part(37).unwrap_or_default();
            let starts = part(42).unwrap_or_default();
            let mut anchors = BTreeMap::new();
            if bookmarks.len() == 6 + n * 12 && starts.len() == 4 + n * 8 {
                for i in 0..n {
                    anchors.insert(offset(bookmarks, 10 + 12 * i)?, offset(starts, 4 * i)?);
                }
            }
            let mut last = 0;
            for i in 0..n {
                let desc = (n + 1) * 4 + i * 30;
                let author = owners.get(usize::from(short(refs, desc + 20)?))?.clone();
                let end = offset(refs, i * 4)?;
                let begin = *anchors.get(&offset(refs, desc + 26)?).unwrap_or(&end);
                let a = offset(texts, 4 * i)?.checked_mul(2)?;
                let b = offset(texts, 4 * i + 4)?.checked_mul(2)?;
                if a != last || begin > end || short(main, end.checked_mul(2)?)? != 5 {
                    return None;
                }
                last = b;
                let raw = utf16(story.get(a..b)?)?;
                let text = raw.trim_matches(['\x05', '\r']).to_owned();
                if text.is_empty() || text.chars().any(|c| c.is_control() && c != '\r') {
                    return None;
                }
                result.notes.push(Note {
                    author,
                    text,
                    from: *positions.get(begin)?,
                    to: *positions.get(end)?,
                });
            }
        }
        if let Some(authors) = part(51).filter(|a| !a.is_empty()) {
            let authors = names(authors.get(6..)?)?;
            formatting(word, part(12)?, false, |start, run, props| {
                let Some(relative) = start.checked_sub(at) else {
                    return;
                };
                if relative + run.len() > main.len() {
                    return;
                }
                let mut removed = None;
                let mut who = 0;
                let mut date = 0;
                for (op, value) in properties(props) {
                    match op {
                        0x0800 | 0x0801 if value == [1] => removed = Some(op == 0x0800),
                        0x4804 | 0x4863 => who = usize::from(short(value, 0).unwrap_or_default()),
                        0x6805 | 0x6864 => date = offset(value, 0).unwrap_or_default() as u32,
                        _ => {}
                    }
                }
                if let Some(removed) = removed
                    && let Some(name) = authors.get(who)
                {
                    result.edits.push(Edit {
                        removed,
                        author: name.clone(),
                        from: positions[relative / 2],
                        to: positions[(relative + run.len()) / 2],
                        date,
                    });
                }
            })?;
        }
        Some(result)
    }

    /// The intermediate writer appends the comment story to the main
    /// paragraphs. Verify the entire suffix before moving any of its text.
    pub fn apply(&self, body: &mut Elem) -> Option<Option<Tree>> {
        let mut expected = self
            .paragraphs
            .iter()
            .map(String::as_str)
            .chain(self.notes.iter().flat_map(|n| n.text.split('\r')));
        if body.child("w:tbl").is_some() {
            return None;
        }
        for p in body.children_named("w:p") {
            if super::super::contents(p) != expected.next()? {
                return None;
            }
        }
        if expected.next().is_some() {
            return None;
        }
        if self.notes.is_empty() && self.edits.is_empty() {
            return Some(None);
        }
        let mut copy = body.clone();
        let scope = body.scope();
        let mut comments = Elem::new(scope, "w:comments");
        let mut marks: BTreeMap<usize, Vec<Elem>> = BTreeMap::new();
        for (i, note) in self.notes.iter().enumerate() {
            let tag = |name| Elem::new(scope, name).with("w:id", i.to_string());
            let mut entry = tag("w:comment").with("w:author", &note.author);
            for line in note.text.split('\r') {
                let mut text = Elem::new(scope, "w:t").with("xml:space", "preserve");
                text.set_text(line);
                entry.push(Elem::new(scope, "w:p").holding(Elem::new(scope, "w:r").holding(text)));
            }
            comments.push(entry);
            marks
                .entry(note.from)
                .or_default()
                .push(tag("w:commentRangeStart"));
            marks.entry(note.to).or_default().extend([
                tag("w:commentRangeEnd"),
                Elem::new(scope, "w:r").holding(tag("w:commentReference")),
            ]);
        }
        let mut cp = 0;
        let mut edits = self.edits.iter().enumerate().peekable();
        let mut ordinal = 0;
        copy.items_mut().retain(|item| {
            if !item.is("w:p") {
                return true;
            }
            ordinal += 1;
            ordinal <= self.paragraphs.len()
        });
        for p in copy.elements_mut().filter(|p| p.is("w:p")) {
            let old = std::mem::take(p.items_mut());
            for item in old {
                if !item.is("w:r") {
                    if item.is("w:hyperlink") {
                        return None;
                    }
                    p.items_mut().push(item);
                    continue;
                }
                let r = item.as_elem()?;
                let text = r.child("w:t")?.text();
                // Split formatting only. A long run can have many anchors.
                let mut template = r.clone();
                template.child_mut("w:t")?.set_text("");
                let mut at = 0;
                while at < text.len() {
                    if let Some(tags) = marks.remove(&cp) {
                        for tag in tags {
                            p.push(tag);
                        }
                    }
                    while edits.peek().is_some_and(|(_, e)| e.to <= cp) {
                        edits.next();
                    }
                    let mut stop = marks.first_key_value().map_or(usize::MAX, |(k, _)| *k);
                    let mut wrapper = None;
                    let mut deleted = false;
                    if let Some((id, e)) = edits.peek() {
                        if e.from > cp {
                            stop = stop.min(e.from);
                        } else {
                            stop = stop.min(e.to);
                            deleted = e.removed;
                            let mut tag = Elem::new(scope, if deleted { "w:del" } else { "w:ins" })
                                .with("w:id", id.to_string())
                                .with("w:author", &e.author);
                            if let Some(at) = timestamp(e.date) {
                                tag.set_attr("w:date", at);
                            }
                            wrapper = Some(tag);
                        }
                    }
                    let start = at;
                    for ch in text[at..].chars() {
                        if cp >= stop {
                            break;
                        }
                        cp += ch.len_utf16();
                        at += ch.len_utf8();
                    }
                    if start == at || cp > stop {
                        return None;
                    }
                    let mut run = template.clone();
                    let t = run.child_mut("w:t")?;
                    if deleted {
                        t.rename("w:delText");
                    }
                    t.set_attr("xml:space", "preserve");
                    t.set_text(&text[start..at]);
                    if let Some(wrapper) = wrapper {
                        p.push(wrapper.holding(run));
                    } else {
                        p.push(run);
                    }
                }
            }
            if let Some(tags) = marks.remove(&cp) {
                for tag in tags {
                    p.push(tag);
                }
            }
            cp += 1;
        }
        if !marks.is_empty() {
            return None;
        }
        *body = copy;
        Some((!self.notes.is_empty()).then(|| Tree::new(comments)))
    }
}

fn timestamp(date: u32) -> Option<String> {
    let y = 1900 + ((date >> 20) & 511) as i64;
    let m = ((date >> 16) & 15) as u8;
    let d = ((date >> 11) & 31) as u8;
    let h = ((date >> 6) & 31) as u8;
    let min = (date & 63) as u8;
    kernova_document::Moment::from_clock((y, m, d), (h, min, 0))?;
    Some(format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:00Z"))
}
