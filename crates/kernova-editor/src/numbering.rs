//! List markers: bullets and item numbers.
//!
//! Numbers count per list and level. An item resets the counts of the
//! levels below it, and only the top level uses the list's start number, as
//! the DOCX export writes it.

use kernova_document::{BlockId, Document, ListDef, ListId, ListKind, ListRef, MAX_LIST_LEVEL};
use std::collections::HashMap;

const LEVELS: usize = MAX_LIST_LEVEL as usize + 1;

/// A list item, and which one it is of those at its level: from 1, since
/// the last item above it that is at a level above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub list: ListRef,
    pub number: u32,
    counters: [u32; LEVELS],
}

/// Counts list items, going through a document from its start.
#[derive(Clone, Debug, Default)]
pub struct Counter {
    counts: HashMap<ListId, [u32; LEVELS]>,
}

impl Counter {
    /// Counts the next item of the document's lists.
    pub fn next(&mut self, list: ListRef) -> Item {
        let level = usize::from(list.level.min(MAX_LIST_LEVEL));
        let count = self.counts.entry(list.list).or_insert([0; LEVELS]);
        count[level] += 1;
        count[level + 1..].fill(0);
        Item {
            list,
            number: count[level],
            counters: *count,
        }
    }
}

/// The marker text of an item of the list `def`.
pub fn marker(def: &ListDef, item: Item) -> String {
    let level = usize::from(item.list.level.min(MAX_LIST_LEVEL));
    if let Some(pattern) = def.levels.get(&(level as u8)) {
        if pattern.format.is_none() {
            return pattern.text.clone();
        }
        let mut out = String::new();
        let mut chars = pattern.text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '%'
                && let Some(digit @ '1'..='9') = chars.peek().copied()
            {
                let index = digit as u8 - b'1';
                if usize::from(index) <= level {
                    chars.next();
                    let style = def.level(index);
                    let number = style
                        .start
                        .saturating_add(item.counters[usize::from(index)].saturating_sub(1));
                    out.push_str(&style.format.unwrap_or_default().write(number));
                    continue;
                }
            }
            out.push(c);
        }
        return out;
    }
    match def.kind {
        ListKind::Bullet => ["•", "◦", "▪"][level % 3].to_owned(),
        ListKind::Ordered => {
            let start = if level == 0 { def.start } else { 1 };
            let number = start.saturating_add(item.number).saturating_sub(1);
            format!("{}.", format_number(number, level % 3))
        }
    }
}

/// The marker text of every list paragraph in the document.
pub fn list_markers(doc: &Document) -> HashMap<BlockId, String> {
    let mut counter = Counter::default();
    doc.paragraphs()
        .filter_map(|(id, paragraph)| {
            let list = paragraph.list?;
            let def = doc.list(list.list)?;
            Some((id, marker(def, counter.next(list))))
        })
        .collect()
}

/// Formats a number as decimal (style 0), lower-case letters (1) or lower
/// case roman numerals (2).
fn format_number(number: u32, style: usize) -> String {
    match style {
        1 => letters(number.max(1)),
        2 => roman(number.max(1)),
        _ => number.to_string(),
    }
}

fn letters(mut number: u32) -> String {
    let mut text = Vec::new();
    while number > 0 {
        number -= 1;
        text.push(b'a' + (number % 26) as u8);
        number /= 26;
    }
    text.reverse();
    String::from_utf8(text).unwrap_or_default()
}

fn roman(mut number: u32) -> String {
    const NUMERALS: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut text = String::new();
    for (value, numeral) in NUMERALS {
        while number >= value {
            text.push_str(numeral);
            number -= value;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{ListDef, ListRef, Paragraph};

    #[test]
    fn number_formats() {
        assert_eq!(letters(1), "a");
        assert_eq!(letters(26), "z");
        assert_eq!(letters(27), "aa");
        assert_eq!(roman(4), "iv");
        assert_eq!(roman(14), "xiv");
    }

    #[test]
    fn nested_numbering_resets_and_continues() {
        let mut builder = Document::builder();
        let list = builder.add_list(ListDef::ordered(3));
        let bullets = builder.add_list(ListDef::bullet());
        let item = |level| Paragraph::with_text("item").with_list(ListRef { list, level });
        builder
            .push(item(0))
            .push(item(1))
            .push(item(1))
            .push(item(0))
            .push(item(1))
            .push(Paragraph::with_text("interruption"))
            .push(item(0))
            .push(Paragraph::with_text("dot").with_list(ListRef {
                list: bullets,
                level: 1,
            }));
        let doc = builder.build();
        let markers = list_markers(&doc);
        let in_order: Vec<String> = doc
            .paragraphs()
            .filter_map(|(id, _)| markers.get(&id).cloned())
            .collect();
        assert_eq!(in_order, ["3.", "a.", "b.", "4.", "a.", "5.", "◦"]);
    }
}

#[test]
fn custom_levels_expand_their_ancestors_and_reset() {
    use kernova_document::{ListLevel, NumberFormat, Paragraph};
    let mut b = Document::builder();
    let mut def = ListDef::ordered(3);
    def.levels.insert(
        0,
        ListLevel {
            start: 3,
            text: "第%1章".into(),
            format: Some(NumberFormat::ChineseCounting),
        },
    );
    def.levels.insert(
        1,
        ListLevel {
            start: 2,
            text: "%1.%2）".into(),
            format: Some(NumberFormat::UpperRoman),
        },
    );
    let list = b.add_list(def);
    for level in [0, 1, 1, 0, 1] {
        b.push(Paragraph::with_text("段落").with_list(ListRef { list, level }));
    }
    let doc = b.build();
    let labels = list_markers(&doc);
    let texts: Vec<_> = doc
        .paragraphs()
        .map(|(id, _)| labels[&id].as_str())
        .collect();
    assert_eq!(
        texts,
        ["第三章", "三.II）", "三.III）", "第四章", "四.II）"]
    );
}
