//! Word stores nine LVLs per definition (or just one for a simple
//! list), referred to by 1-based indices into PlfLfo. A converter may
//! merge all of them into one decimal sequence. Reconnect the levels
//! only for paragraphs matched by exact text and an unambiguous id.
use super::{offset, properties, short, utf16};
use kernova_document::{ListDef, ListLevel, NumberFormat};
use kernova_ooxml::{
    OpcError,
    edit::Editor,
    tree::{Elem, Item},
};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

const FORMATS: &[(u8, NumberFormat)] = &[
    (0, NumberFormat::Decimal),
    (1, NumberFormat::UpperRoman),
    (2, NumberFormat::LowerRoman),
    (3, NumberFormat::UpperLetter),
    (4, NumberFormat::LowerLetter),
    (14, NumberFormat::DecimalFullWidth),
    (18, NumberFormat::DecimalEnclosedCircle),
    (22, NumberFormat::DecimalZero),
    (30, NumberFormat::IdeographTraditional),
    (31, NumberFormat::IdeographZodiac),
    (37, NumberFormat::ChineseCounting),
    (38, NumberFormat::ChineseLegalSimplified),
    (39, NumberFormat::ChineseCountingThousand),
    (57, NumberFormat::NumberInDash),
    // Word 97's Japanese counting also names the common 一、二、三 style.
    (11, NumberFormat::ChineseCounting),
    (19, NumberFormat::DecimalFullWidth),
    (28, NumberFormat::DecimalEnclosedCircle),
];
pub(crate) fn code(fmt: Option<NumberFormat>) -> u8 {
    FORMATS
        .iter()
        .find(|(_, f)| Some(*f) == fmt)
        .map_or(23, |(id, _)| *id)
}

#[derive(Default)]
pub(crate) struct Lists {
    defs: BTreeMap<u16, Arc<ListDef>>,
    paragraphs: HashMap<String, Option<(u16, u8)>>,
}
impl Lists {
    pub fn read(defs: &[u8], mut levels: &[u8], overrides: &[u8]) -> Option<Self> {
        let mut templates = HashMap::new();
        let count = usize::from(short(defs, 0)?);
        if count > 4096 {
            return None;
        }
        for def in defs.get(2..)?.get(..count * 28)?.as_chunks::<28>().0 {
            let n = if def[26] & 1 == 0 { 9 } else { 1 };
            let mut list = ListDef::ordered(1);
            for i in 0..n {
                let head = levels.get(..28)?;
                levels = levels.get(28 + usize::from(head[24]) + usize::from(head[25])..)?;
                let size = usize::from(short(levels, 0)?) * 2;
                let (bytes, rest) = levels.get(2..)?.split_at_checked(size)?;
                levels = rest;
                if size > 510 {
                    continue;
                }
                let format = if head[4] == 23 {
                    None
                } else if let Some((_, f)) = FORMATS.iter().find(|(id, _)| *id == head[4]) {
                    Some(*f)
                } else {
                    continue;
                };
                let mut text = String::new();
                for c in utf16(bytes)?.chars() {
                    if c <= '\u{8}' {
                        text.push('%');
                        text.push((b'1' + c as u8) as char);
                    } else if !c.is_control() {
                        text.push(c);
                    }
                }
                let start = offset(head, 0)? as u32;
                if i == 0 {
                    if format.is_none() {
                        list = ListDef::bullet();
                    }
                    list.start = start;
                }
                if !text.is_empty() {
                    list.levels.insert(
                        i,
                        ListLevel {
                            format,
                            text,
                            start,
                        },
                    );
                }
            }
            if list.levels.contains_key(&0) {
                templates.insert(offset(def, 0)?, Arc::new(list));
            }
        }
        let size = offset(overrides, 0)?.checked_mul(16)?;
        let mut out = Self::default();
        for (i, lfo) in overrides
            .get(4..)?
            .get(..size)?
            .as_chunks::<16>()
            .0
            .iter()
            .enumerate()
        {
            // Keep the original converter's result for LFOs with custom
            // restart or formatting records we can't interpret.
            if lfo[12] == 0
                && let Some(list) = templates.get(&offset(lfo, 0)?)
            {
                out.defs.insert(u16::try_from(i + 1).ok()?, list.clone());
            }
        }
        Some(out)
    }

    pub fn observe(&mut self, text: &[u8], props: &[u8]) {
        if self.defs.is_empty() || text.len() > 8192 {
            return;
        }
        let mut id = None;
        let mut level = 0;
        for (op, payload) in properties(props) {
            match op {
                0x260a => level = payload.first().copied().unwrap_or(0),
                0x460b => id = short(payload, 0),
                _ => {}
            }
        }
        let Some(id) = id else { return };
        let Some(text) = text.strip_suffix(&[13, 0]).and_then(utf16) else {
            return;
        };
        if text.is_empty() || text.chars().any(char::is_control) {
            return;
        }
        let tag = self
            .defs
            .get(&id)
            .filter(|def| def.levels.contains_key(&level))
            .map(|_| (id, level));
        let known = self.paragraphs.entry(text).or_insert(tag);
        if *known != tag {
            *known = None;
        }
    }

    pub fn repair(&self, editor: &mut Editor<'_>, body: &mut Elem) -> Result<(), OpcError> {
        const FILE: &str = "word/numbering.xml";
        if self.paragraphs.is_empty() {
            return Ok(());
        }
        let Some(mut tree) = editor.tree(FILE, &[])? else {
            return Ok(());
        };
        let highest = tree
            .root
            .elements()
            .filter_map(|n| {
                n.attr("w:numId")
                    .or_else(|| n.attr("w:abstractNumId"))?
                    .parse::<usize>()
                    .ok()
            })
            .max()
            .unwrap_or(0);
        let mut used = HashMap::new();
        body.walk_mut(&mut |p| {
            if !p.is("w:p") || p.at(&["w:pPr", "w:numPr"]).is_none() {
                return;
            }
            let Some(&Some((id, level))) = self.paragraphs.get(&super::super::contents(p)) else {
                return;
            };
            let num_id = if let Some(&num_id) = used.get(&id) {
                num_id
            } else {
                let Some(n) = highest.checked_add(used.len() + 1).filter(|n| *n < 65536) else {
                    return;
                };
                let markup = kernova_docx::list_definition(&self.defs[&id], n);
                let Some(Item::Elem(elem)) = tree.root.fragment(&markup, "").into_iter().next()
                else {
                    return;
                };
                tree.root.insert_ordered(elem, &["w:abstractNum", "w:num"]);
                let mut num = Elem::new(tree.root.scope(), "w:num").with("w:numId", n.to_string());
                num.push(
                    Elem::new(tree.root.scope(), "w:abstractNumId").with("w:val", n.to_string()),
                );
                tree.root.push(num);
                used.insert(id, n);
                n
            };
            if let Some(num) = p.at_mut(&["w:pPr", "w:numPr"]) {
                for (key, value) in [
                    ("w:ilvl", level.to_string()),
                    ("w:numId", num_id.to_string()),
                ] {
                    num.child_or_insert(key, &["w:ilvl", "w:numId"])
                        .set_attr("w:val", value);
                }
            }
        });
        if !used.is_empty() {
            editor.put_tree(FILE, &tree)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_text_with_conflicting_lists_is_never_guessed() {
        let mut lists = Lists::default();
        let mut list = ListDef::ordered(1);
        list.levels.insert(0, list.level(0));
        let shared = Arc::new(list);
        lists.defs.insert(1, shared.clone());
        lists.defs.insert(2, shared);
        let text = "相同文本\r"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        for n in [1, 1, 2, 1] {
            lists.observe(&text, &[0x0b, 0x46, n, 0]);
        }
        assert_eq!(lists.paragraphs["相同文本"], None);
    }
}
