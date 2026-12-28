//! Reading `numbering.xml` into list definitions.

use crate::xml::Element;
use kernova_document::{ListDef, ListKind};
use std::collections::HashMap;

const LEVELS: usize = 9;

#[derive(Clone, Debug, Default)]
struct Level {
    format: Option<String>,
    text: Option<String>,
    start: Option<u32>,
    /// The paragraph style that puts a paragraph on this level, as written.
    style: Option<String>,
}

impl Level {
    fn parse(lvl: &Element) -> Self {
        let value = |name: &str| {
            lvl.child(name)
                .and_then(|child| child.attr("w:val"))
                .map(|value| value.trim().to_owned())
        };
        Level {
            format: value("w:numFmt"),
            text: lvl
                .child("w:lvlText")
                .and_then(|e| e.attr("w:val"))
                .map(str::to_owned),
            start: value("w:start")
                .and_then(|v| v.parse::<i64>().ok())
                .map(|v| v.clamp(0, u32::MAX.into()) as u32),
            style: value("w:pStyle").filter(|style| !style.is_empty()),
        }
    }

    /// Fills what this level leaves unset from `base`.
    fn over(&self, base: &Level) -> Level {
        Level {
            text: self.text.clone().or_else(|| base.text.clone()),
            format: self.format.clone().or_else(|| base.format.clone()),
            start: self.start.or(base.start),
            style: self.style.clone().or_else(|| base.style.clone()),
        }
    }
}

fn level_index(element: &Element) -> Option<usize> {
    let index = element.attr("w:ilvl")?.trim().parse::<usize>().ok()?;
    (index < LEVELS).then_some(index)
}

#[derive(Clone, Debug, Default)]
struct AbstractNum {
    levels: [Level; LEVELS],
    style_link: Option<String>,
    num_style_link: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct Num {
    abstract_id: String,
    start_overrides: HashMap<usize, u32>,
    level_overrides: HashMap<usize, Level>,
}

/// Which paragraphs share one numbering sequence. Word continues numbering
/// across every `w:num` of an abstract definition, unless one restarts it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ListKey {
    Abstract(String),
    Num(i64),
}

/// The numbering definitions of a document.
#[derive(Clone, Debug, Default)]
pub(crate) struct Numbering {
    abstracts: HashMap<String, AbstractNum>,
    nums: HashMap<i64, Num>,
}

impl Numbering {
    pub fn parse(root: &Element) -> Self {
        let mut numbering = Numbering::default();
        for element in root.elements() {
            match element.name.as_str() {
                "w:abstractNum" => {
                    let Some(id) = element.attr("w:abstractNumId") else {
                        continue;
                    };
                    let mut definition = AbstractNum::default();
                    for child in element.elements() {
                        match child.name.as_str() {
                            "w:lvl" => {
                                if let Some(index) = level_index(child) {
                                    definition.levels[index] = Level::parse(child);
                                }
                            }
                            "w:styleLink" => {
                                definition.style_link = child.attr("w:val").map(str::to_owned)
                            }
                            "w:numStyleLink" => {
                                definition.num_style_link = child.attr("w:val").map(str::to_owned);
                            }
                            _ => {}
                        }
                    }
                    numbering
                        .abstracts
                        .entry(id.trim().to_owned())
                        .or_insert(definition);
                }
                "w:num" => {
                    let Some(num_id) = element.attr("w:numId").and_then(|v| v.trim().parse().ok())
                    else {
                        continue;
                    };
                    let Some(abstract_id) = element
                        .child("w:abstractNumId")
                        .and_then(|child| child.attr("w:val"))
                    else {
                        continue;
                    };
                    let mut num = Num {
                        abstract_id: abstract_id.trim().to_owned(),
                        ..Num::default()
                    };
                    for over in element.children_named("w:lvlOverride") {
                        let Some(index) = level_index(over) else {
                            continue;
                        };
                        if let Some(start) = over
                            .child("w:startOverride")
                            .and_then(|child| child.attr("w:val"))
                            .and_then(|v| v.trim().parse::<i64>().ok())
                        {
                            num.start_overrides
                                .insert(index, start.clamp(0, u32::MAX.into()) as u32);
                        }
                        if let Some(lvl) = over.child("w:lvl") {
                            num.level_overrides.insert(index, Level::parse(lvl));
                        }
                    }
                    numbering.nums.entry(num_id).or_insert(num);
                }
                _ => {}
            }
        }
        numbering
    }

    /// The abstract definition of a `w:num`, following a link to a
    /// numbering style.
    fn definition(&self, num: &Num) -> Option<(&str, &AbstractNum)> {
        let (id, definition) = self.abstracts.get_key_value(&num.abstract_id)?;
        if let Some(link) = &definition.num_style_link
            && let Some((linked_id, linked)) = self
                .abstracts
                .iter()
                .find(|(_, other)| other.style_link.as_ref() == Some(link))
        {
            return Some((linked_id, linked));
        }
        Some((id, definition))
    }

    /// A level of a `w:num` with its overrides applied.
    fn level(&self, num: &Num, definition: &AbstractNum, index: usize) -> Level {
        let mut level = definition.levels[index].clone();
        if let Some(over) = num.level_overrides.get(&index) {
            level = over.over(&level);
        }
        if let Some(start) = num.start_overrides.get(&index) {
            level.start = Some(*start);
        }
        level
    }

    /// The list a `w:numId` stands for, and the key of its numbering
    /// sequence. `None` for 0 ("no list") and for unknown ids.
    pub fn list(&self, num_id: i64) -> Option<(ListKey, ListDef)> {
        let num = self.nums.get(&num_id)?;
        let (abstract_id, definition) = self.definition(num)?;
        let first = self.level(num, definition, 0);
        let kind = match first.format.as_deref() {
            Some("bullet") => ListKind::Bullet,
            _ => ListKind::Ordered,
        };
        // Word starts at 0 when a level gives no start value.
        let start = first.start.unwrap_or(match kind {
            ListKind::Bullet => 1,
            ListKind::Ordered => 0,
        });
        let restarts = num.start_overrides.contains_key(&0)
            || num
                .level_overrides
                .get(&0)
                .is_some_and(|l| l.start.is_some());
        let key = if restarts {
            ListKey::Num(num_id)
        } else {
            ListKey::Abstract(abstract_id.to_owned())
        };
        let mut list = ListDef {
            kind,
            start,
            levels: Default::default(),
        };
        for index in 0..LEVELS {
            let record = self.level(num, definition, index);
            if record.text.is_none() && record.format.is_none() && record.start.is_none() {
                continue;
            }
            let i = index as u8;
            let base = list.level(i);
            let mut level = base.clone();
            if let Some(name) = record.format {
                level.format = match name.as_str() {
                    "bullet" | "none" => None,
                    _ => Some(crate::vocab::number_format(&name)),
                };
                if name == "none" {
                    level.text.clear();
                }
            }
            if let Some(text) = record.text.filter(|s| s.len() <= 1024) {
                level.text = text;
            }
            if let Some(value) = record.start {
                level.start = value;
            }
            if level != base {
                list.levels.insert(i, level);
            }
        }
        Some((key, list))
    }

    /// The level whose `w:pStyle` matches, for paragraphs numbered through
    /// their style.
    pub fn level_for_style(&self, num_id: i64, matches: impl Fn(&str) -> bool) -> Option<u8> {
        let num = self.nums.get(&num_id)?;
        let (_, definition) = self.definition(num)?;
        (0..LEVELS)
            .find(|&index| {
                self.level(num, definition, index)
                    .style
                    .as_deref()
                    .is_some_and(&matches)
            })
            .map(|index| index as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;
    use kernova_document::{ListLevel, NumberFormat};

    fn numbering(xml: &str) -> Numbering {
        let xml = format!(
            "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{xml}</w:numbering>"
        );
        Numbering::parse(&parse(xml.as_bytes()).unwrap())
    }

    #[test]
    fn lists_from_abstract_definitions_and_overrides() {
        let n = numbering(
            r#"<w:abstractNum w:abstractNumId="0">
                 <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum>
               <w:abstractNum w:abstractNumId="1">
                 <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="chineseCounting"/><w:pStyle w:val="1"/></w:lvl>
                 <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:pStyle w:val="2"/></w:lvl></w:abstractNum>
               <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
               <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
               <w:num w:numId="3"><w:abstractNumId w:val="1"/></w:num>
               <w:num w:numId="4"><w:abstractNumId w:val="1"/>
                 <w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride></w:num>"#,
        );
        assert_eq!(
            n.list(1),
            Some((ListKey::Abstract("0".into()), ListDef::bullet()))
        );
        let chinese = |start| ListDef {
            kind: ListKind::Ordered,
            start,
            levels: [
                (
                    0,
                    ListLevel {
                        format: Some(NumberFormat::ChineseCounting),
                        text: "%1.".into(),
                        start,
                    },
                ),
                (
                    1,
                    ListLevel {
                        format: Some(NumberFormat::Decimal),
                        text: "%2.".into(),
                        start: 1,
                    },
                ),
            ]
            .into(),
        };
        assert_eq!(n.list(2), Some((ListKey::Abstract("1".into()), chinese(1))));
        assert_eq!(n.list(3).unwrap().0, n.list(2).unwrap().0);
        assert_eq!(n.list(4), Some((ListKey::Num(4), chinese(5))));
        assert_eq!(n.list(0), None);
        assert_eq!(n.list(9), None);
        assert_eq!(n.level_for_style(2, |s| s == "2"), Some(1));
        assert_eq!(n.level_for_style(2, |s| s == "x"), None);
    }

    #[test]
    fn follows_numbering_style_links() {
        let n = numbering(
            r#"<w:abstractNum w:abstractNumId="7"><w:styleLink w:val="MyList"/>
                 <w:lvl w:ilvl="0"><w:numFmt w:val="lowerLetter"/></w:lvl></w:abstractNum>
               <w:abstractNum w:abstractNumId="8"><w:numStyleLink w:val="MyList"/></w:abstractNum>
               <w:num w:numId="1"><w:abstractNumId w:val="8"/></w:num>"#,
        );
        let mut linked = ListDef::ordered(0);
        linked.levels.insert(
            0,
            ListLevel {
                format: Some(NumberFormat::LowerLetter),
                text: "%1.".into(),
                start: 0,
            },
        );
        assert_eq!(n.list(1), Some((ListKey::Abstract("7".into()), linked)));
    }
}
