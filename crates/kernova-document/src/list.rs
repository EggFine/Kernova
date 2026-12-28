use crate::{ListId, NumberFormat};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The deepest list level, counted from 0. DOCX allows nine levels.
pub const MAX_LIST_LEVEL: u8 = 8;

/// How a list's items are marked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListKind {
    #[default]
    Bullet,
    Ordered,
}

/// Office level text. %1 to %9 refer to the counters of this list,
/// formatted in the styles of those levels. A bullet has no number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListLevel {
    pub format: Option<NumberFormat>,
    pub text: String,
    pub start: u32,
}

/// A list that paragraphs can belong to. Items of the same list share one
/// numbering sequence; a separate list starts its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDef {
    pub kind: ListKind,
    /// The number of the first item of an ordered list.
    #[serde(default = "default_start")]
    pub start: u32,
    /// Only overrides are stored, keeping old native documents compatible.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub levels: BTreeMap<u8, ListLevel>,
}

impl ListDef {
    pub fn level(&self, index: u8) -> ListLevel {
        let index = index.min(MAX_LIST_LEVEL);
        let variant = usize::from(index % 3);
        let mut level = self
            .levels
            .get(&index)
            .cloned()
            .unwrap_or_else(|| match self.kind {
                ListKind::Bullet => ListLevel {
                    format: None,
                    text: ["•", "◦", "▪"][variant].to_owned(),
                    start: 1,
                },
                ListKind::Ordered => ListLevel {
                    format: Some(
                        [
                            NumberFormat::Decimal,
                            NumberFormat::LowerLetter,
                            NumberFormat::LowerRoman,
                        ][variant],
                    ),
                    text: format!("%{}.", index + 1),
                    start: 1,
                },
            });
        if index == 0 {
            level.start = self.start;
        }
        level
    }

    pub fn bullet() -> Self {
        ListDef {
            kind: ListKind::Bullet,
            levels: Default::default(),
            start: 1,
        }
    }

    pub fn ordered(start: u32) -> Self {
        ListDef {
            kind: ListKind::Ordered,
            levels: Default::default(),
            start,
        }
    }
}

fn default_start() -> u32 {
    1
}

/// A paragraph's membership in a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListRef {
    pub list: ListId,
    /// Nesting level, from 0 to [`MAX_LIST_LEVEL`].
    #[serde(default)]
    pub level: u8,
}
