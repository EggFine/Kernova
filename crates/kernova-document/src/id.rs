use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

/// Stable identifier of a block.
///
/// A block keeps its id while it is edited, so the editor, AI tools and MCP
/// clients can keep addressing the same paragraph as the document changes.
/// Displayed and parsed as `b<number>`, for example `b12`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BlockId(pub u64);

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "b{}", self.0)
    }
}

impl FromStr for BlockId {
    type Err = std::num::ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.strip_prefix('b').unwrap_or(s).parse().map(BlockId)
    }
}

/// Identifier of a list definition in [`Document::lists`](crate::Document::lists).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ListId(pub u32);

impl fmt::Display for ListId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "l{}", self.0)
    }
}

/// Identifier of a paragraph or character style, such as `Normal` or
/// `Heading1`. The built-in ids match the style ids Word uses.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StyleId(Cow<'static, str>);

impl StyleId {
    /// The default paragraph style.
    pub const NORMAL: StyleId = StyleId::from_static("Normal");
    /// The document title paragraph style.
    pub const TITLE: StyleId = StyleId::from_static("Title");
    /// The block quote paragraph style.
    pub const QUOTE: StyleId = StyleId::from_static("Quote");
    /// The code block paragraph style.
    pub const CODE_BLOCK: StyleId = StyleId::from_static("CodeBlock");
    /// The paragraph style drawn as a horizontal rule.
    pub const HORIZONTAL_RULE: StyleId = StyleId::from_static("HorizontalRule");
    /// The inline code character style.
    pub const INLINE_CODE: StyleId = StyleId::from_static("InlineCode");
    /// The hyperlink character style.
    pub const HYPERLINK: StyleId = StyleId::from_static("Hyperlink");

    pub const fn from_static(id: &'static str) -> Self {
        StyleId(Cow::Borrowed(id))
    }

    pub fn new(id: impl Into<String>) -> Self {
        StyleId(Cow::Owned(id.into()))
    }

    /// The built-in heading style for `level` 1 to 6, for example `Heading1`.
    pub fn heading(level: u8) -> Self {
        const HEADINGS: [&str; 6] = [
            "Heading1", "Heading2", "Heading3", "Heading4", "Heading5", "Heading6",
        ];
        let index = usize::from(level.clamp(1, 6)) - 1;
        StyleId::from_static(HEADINGS[index])
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StyleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for StyleId {
    fn from(id: &str) -> Self {
        StyleId::new(id)
    }
}

impl From<String> for StyleId {
    fn from(id: String) -> Self {
        StyleId::new(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_id_round_trips_through_text() {
        assert_eq!(BlockId(12).to_string(), "b12");
        assert_eq!("b12".parse::<BlockId>(), Ok(BlockId(12)));
        assert_eq!("12".parse::<BlockId>(), Ok(BlockId(12)));
        assert!("bx".parse::<BlockId>().is_err());
    }

    #[test]
    fn heading_ids_are_clamped() {
        assert_eq!(StyleId::heading(1).as_str(), "Heading1");
        assert_eq!(StyleId::heading(9).as_str(), "Heading6");
        assert_eq!(StyleId::heading(0).as_str(), "Heading1");
    }
}
