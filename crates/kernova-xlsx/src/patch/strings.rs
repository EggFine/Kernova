//! The shared strings: what is there stays at its place, new text goes to
//! the end.

use crate::xstring::encode;
use kernova_ooxml::xml::Writer;
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

pub(super) struct Strings {
    text: String,
    /// Where each item is in `text`.
    items: Vec<Range<usize>>,
    /// The items that are plain text, by it.
    plain: HashMap<String, usize>,
    added: Vec<String>,
    /// The prefix the part's own elements have, with its colon.
    prefix: String,
    /// Items cells no longer use, to be emptied: the text the user took
    /// out of the workbook is not to stay in the file.
    unused: BTreeSet<usize>,
}

impl Strings {
    pub fn read(bytes: &[u8]) -> Result<Strings, String> {
        let text = kernova_ooxml::xml::decode(bytes);
        let mut items = Vec::new();
        let mut plain = HashMap::new();
        let mut prefix = String::new();
        let mut reader = Reader::from_str(&text);
        let mut depth = 0usize;
        let mut start = 0usize;
        // The plain text of the item, unless it holds anything but one `t`.
        let mut value: Option<String> = None;
        loop {
            let before = reader.buffer_position() as usize;
            let event = reader.read_event().map_err(|error| error.to_string())?;
            let after = reader.buffer_position() as usize;
            match event {
                Event::Start(tag) => {
                    let name = tag.name();
                    let name = name.as_ref();
                    match depth {
                        0 => prefix = prefix_of(name),
                        1 => {
                            start = before;
                            value = Some(String::new());
                        }
                        2 if tag.local_name().as_ref() == "t" => {}
                        _ => value = None,
                    }
                    depth += 1;
                }
                Event::Empty(tag) => match depth {
                    0 => prefix = prefix_of(tag.name().as_ref()),
                    1 => {
                        plain.entry(String::new()).or_insert(items.len());
                        items.push(before..after);
                    }
                    2 if tag.local_name().as_ref() == "t" => {}
                    _ => value = None,
                },
                Event::End(_) => {
                    depth = depth.saturating_sub(1);
                    if depth == 1 {
                        if let Some(value) = value.take() {
                            plain.entry(value).or_insert(items.len());
                        }
                        items.push(start..after);
                    }
                }
                Event::Eof => break,
                Event::Text(piece) if depth == 3 => {
                    if let Some(value) = &mut value {
                        value.push_str(&piece.xml10_content());
                    }
                }
                Event::CData(piece) if depth == 3 => {
                    if let Some(value) = &mut value {
                        value.push_str(&piece.xml10_content());
                    }
                }
                Event::GeneralRef(reference) if depth == 3 => {
                    let resolved = match reference.resolve_char_ref() {
                        Ok(Some(ch)) => Some(ch.to_string()),
                        _ => quick_xml::escape::resolve_predefined_entity(&reference)
                            .map(str::to_owned),
                    };
                    match (&mut value, resolved) {
                        (Some(value), Some(resolved)) => value.push_str(&resolved),
                        _ => value = None,
                    }
                }
                _ => {}
            }
        }
        Ok(Strings {
            text: text.into_owned(),
            items,
            plain,
            added: Vec::new(),
            prefix,
            unused: BTreeSet::new(),
        })
    }

    /// The place of a plain text, added if it is not there.
    pub fn add(&mut self, text: &str) -> usize {
        let text = &*encode(text);
        if let Some(index) = self.plain.get(text) {
            self.unused.remove(index);
            return *index;
        }
        let index = self.items.len() + self.added.len();
        self.added.push(text.to_owned());
        self.plain.insert(text.to_owned(), index);
        index
    }

    /// Says that no cell has the item any more.
    pub fn drop_unused(&mut self, items: impl IntoIterator<Item = usize>) {
        let count = self.items.len();
        self.unused
            .extend(items.into_iter().filter(|item| *item < count));
    }

    /// The part, or `None` when nothing in it has changed.
    pub fn finish(self) -> Option<Vec<u8>> {
        if self.added.is_empty() && self.unused.is_empty() {
            return None;
        }
        let p = &self.prefix;
        let mut added = String::new();
        for text in &self.added {
            added.push_str(&item(p, text));
        }
        let (head, tail) = match (self.items.first(), self.items.last()) {
            (Some(first), Some(last)) => (first.start, last.end),
            _ => {
                // No items: they go before the end tag, or make a tag that
                // is empty into two.
                let end = self.text.rfind("</").unwrap_or(self.text.len());
                (end, end)
            }
        };
        let mut out = String::with_capacity(self.text.len() + added.len());
        let mut open = self.text[..head].to_owned();
        let total = (self.items.len() + self.added.len()).to_string();
        // How many cells use them is not worth counting again: Excel does
        // it itself.
        open = without_attribute(&open, "count");
        open = set_attribute(&open, "uniqueCount", &total);
        if self.items.is_empty() && !self.text[head..].starts_with("</") {
            // `<sst .../>` holds nothing yet.
            let trimmed = open.trim_end().trim_end_matches("/>").trim_end().to_owned();
            out.push_str(&trimmed);
            out.push('>');
            out.push_str(&added);
            out.push_str(&format!("</{p}sst>"));
            return Some(out.into_bytes());
        }
        out.push_str(&open);
        let mut from = head;
        for (index, range) in self.items.iter().enumerate() {
            if self.unused.contains(&index) {
                out.push_str(&self.text[from..range.start]);
                out.push_str(&item(p, ""));
                from = range.end;
            }
        }
        out.push_str(&self.text[from..tail]);
        out.push_str(&added);
        out.push_str(&self.text[tail..]);
        Some(out.into_bytes())
    }
}

/// The prefix of a tag's name, with its colon.
fn prefix_of(name: &str) -> String {
    name.find(':')
        .map_or(String::new(), |colon| name[..=colon].to_owned())
}

fn item(prefix: &str, text: &str) -> String {
    if text.is_empty() {
        return format!("<{prefix}si><{prefix}t/></{prefix}si>");
    }
    let mut out = format!("<{prefix}si>");
    // Spaces at the ends, and line ends, are lost without this.
    if text.starts_with(char::is_whitespace)
        || text.ends_with(char::is_whitespace)
        || text.contains('\n')
    {
        out.push_str(&format!("<{prefix}t xml:space=\"preserve\">"));
    } else {
        out.push_str(&format!("<{prefix}t>"));
    }
    out.push_str(&escape(text));
    out.push_str(&format!("</{prefix}t></{prefix}si>"));
    out
}

/// Text as XML writes it between tags.
pub(super) fn escape(text: &str) -> String {
    let mut w = Writer::fragment();
    w.text(text);
    w.finish()
}

/// The last start tag in `head`, which is the root's.
fn root_tag(head: &str) -> Option<usize> {
    head.rfind('<')
}

fn without_attribute(head: &str, name: &str) -> String {
    let Some(tag) = root_tag(head) else {
        return head.to_owned();
    };
    let Some((start, end)) = attribute(&head[tag..], name) else {
        return head.to_owned();
    };
    format!("{}{}", &head[..tag + start], &head[tag + end..])
}

fn set_attribute(head: &str, name: &str, value: &str) -> String {
    let Some(tag) = root_tag(head) else {
        return head.to_owned();
    };
    let written = format!(" {name}=\"{value}\"");
    match attribute(&head[tag..], name) {
        Some((start, end)) => format!("{}{written}{}", &head[..tag + start], &head[tag + end..]),
        None => {
            let name_end = head[tag..]
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .map_or(head.len(), |i| tag + i);
            format!("{}{written}{}", &head[..name_end], &head[name_end..])
        }
    }
}

/// Where an attribute is in a start tag, with the space ahead of it.
fn attribute(tag: &str, name: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    while let Some(found) = tag[from..].find(name) {
        let start = from + found;
        from = start + name.len();
        let ahead = &tag[..start];
        if !ahead.ends_with(char::is_whitespace) {
            continue;
        }
        let rest = &tag[from..];
        let equals = rest.trim_start();
        if !equals.starts_with('=') {
            continue;
        }
        let value = equals[1..].trim_start();
        let quote = value.chars().next()?;
        let value_at = tag.len() - value.len() + 1;
        let end = value_at + tag[value_at..].find(quote)? + 1;
        return Some((ahead.trim_end().len(), end));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = r#"<?xml version="1.0"?><sst xmlns="x" count="9" uniqueCount="3">"#;

    #[test]
    fn adds_at_the_end_and_keeps_the_rest_as_it_was() {
        let rich = "<si><r><rPr><b/></rPr><t>甲</t></r><r><t>乙</t></r></si>";
        let text = format!("{HEAD}<si><t>a &amp; b</t></si>\n{rich}<si><t> c</t></si></sst>");
        let mut strings = Strings::read(text.as_bytes()).unwrap();
        assert_eq!(strings.add("a & b"), 0);
        // The rich one is not what someone typing the same means.
        assert_eq!(strings.add("甲乙"), 3);
        assert_eq!(strings.add("<新>"), 4);
        strings.drop_unused([2, 7]);
        let out = String::from_utf8(strings.finish().unwrap()).unwrap();
        assert_eq!(
            out,
            format!(
                "<?xml version=\"1.0\"?><sst xmlns=\"x\" uniqueCount=\"5\"><si><t>a &amp; b</t></si>\n{rich}\
                 <si><t/></si><si><t>甲乙</t></si><si><t>&lt;新&gt;</t></si></sst>"
            )
        );
    }

    #[test]
    fn nothing_changed_is_nothing_to_write() {
        let text = format!("{HEAD}<si><t>a</t></si></sst>");
        let mut strings = Strings::read(text.as_bytes()).unwrap();
        strings.add("a");
        assert!(strings.finish().is_none());
    }

    #[test]
    fn fills_an_empty_list() {
        for empty in [
            "<s:sst xmlns:s='x' count='0' />",
            "<s:sst xmlns:s='x'></s:sst>",
        ] {
            let mut strings = Strings::read(empty.as_bytes()).unwrap();
            strings.add("a");
            let out = String::from_utf8(strings.finish().unwrap()).unwrap();
            assert_eq!(
                out, "<s:sst uniqueCount=\"1\" xmlns:s='x'><s:si><s:t>a</s:t></s:si></s:sst>",
                "from {empty}"
            );
        }
    }
}
