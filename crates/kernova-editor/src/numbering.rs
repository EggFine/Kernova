//! List markers: bullets and item numbers.
//!
//! Numbers count per list and level. An item resets the counts of the
//! levels below it, and only the top level uses the list's start number, as
//! the DOCX export writes it.

use kernova_document::{BlockId, Document, ListId, ListKind, MAX_LIST_LEVEL};
use std::collections::HashMap;

const LEVELS: usize = MAX_LIST_LEVEL as usize + 1;

/// The marker text of every list paragraph in the document.
pub fn list_markers(doc: &Document) -> HashMap<BlockId, String> {
    let mut counts: HashMap<ListId, [u32; LEVELS]> = HashMap::new();
    let mut markers = HashMap::new();
    for (id, paragraph) in doc.paragraphs() {
        let Some(list) = paragraph.list else {
            continue;
        };
        let Some(def) = doc.list(list.list) else {
            continue;
        };
        let level = usize::from(list.level.min(MAX_LIST_LEVEL));
        let count = counts.entry(list.list).or_insert([0; LEVELS]);
        count[level] += 1;
        for deeper in &mut count[level + 1..] {
            *deeper = 0;
        }
        let marker = match def.kind {
            ListKind::Bullet => ["•", "◦", "▪"][level % 3].to_owned(),
            ListKind::Ordered => {
                let start = if level == 0 { def.start } else { 1 };
                let number = start + count[level] - 1;
                format!("{}.", format_number(number, level % 3))
            }
        };
        markers.insert(id, marker);
    }
    markers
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
