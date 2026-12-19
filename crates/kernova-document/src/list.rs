use crate::ListId;
use serde::{Deserialize, Serialize};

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

/// A list that paragraphs can belong to. Items of the same list share one
/// numbering sequence; a separate list starts its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDef {
    pub kind: ListKind,
    /// The number of the first item of an ordered list.
    #[serde(default = "default_start")]
    pub start: u32,
}

impl ListDef {
    pub fn bullet() -> Self {
        ListDef {
            kind: ListKind::Bullet,
            start: 1,
        }
    }

    pub fn ordered(start: u32) -> Self {
        ListDef {
            kind: ListKind::Ordered,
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
