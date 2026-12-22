use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

/// The part of an id that counts is its low 40 bits. The high 24 name the
/// session that made it, as people editing a document together each have
/// their own and so never give out the same id. A document edited by one
/// person alone has session 0, whose ids are just the count.
const COUNT_BITS: u32 = 40;

/// Gives out ids, each once, for one kind of thing in a document.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct IdCounter {
    /// The session, in the high bits of its ids.
    session: u64,
    /// The highest count seen among the session's ids.
    last: u64,
}

impl IdCounter {
    /// The session of the ids [`settled_id`] makes, which no one has.
    const SETTLED: u32 = (1 << (64 - COUNT_BITS)) - 1;

    /// A counter for ids of `session` after those of `ids`, which may be of
    /// any session.
    pub(crate) fn new(session: u32, ids: impl IntoIterator<Item = u64>) -> Self {
        let mut counter = IdCounter {
            session: u64::from(session.min(Self::SETTLED - 1)) << COUNT_BITS,
            last: 0,
        };
        for id in ids {
            counter.note(id);
        }
        counter
    }

    /// Makes sure an id in use is not given out again.
    pub(crate) fn note(&mut self, id: u64) {
        let count = id & ((1 << COUNT_BITS) - 1);
        if id - count == self.session {
            self.last = self.last.max(count);
        }
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.last += 1;
        self.session | self.last
    }
}

/// An id for something every copy of a document must add alike, each on its
/// own: the same for the same `parts`. `is_taken` tells of ids in use.
pub(crate) fn settled_id(parts: &[u64], is_taken: impl Fn(u64) -> bool) -> u64 {
    // FNV-1a, which is the same everywhere and every time.
    let bytes = parts.iter().flat_map(|part| part.to_le_bytes());
    let hash = bytes.fold(0xCBF2_9CE4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    });
    let counts = 1 << COUNT_BITS;
    let session = u64::from(IdCounter::SETTLED) << COUNT_BITS;
    let mut count = hash % counts;
    while is_taken(session | count) {
        count = (count + 1) % counts;
    }
    session | count
}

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
pub struct ListId(pub u64);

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
    /// The style of the text in headers.
    pub const HEADER: StyleId = StyleId::from_static("Header");
    /// The style of the text in footers.
    pub const FOOTER: StyleId = StyleId::from_static("Footer");
    /// The style of the text of comments.
    pub const COMMENT_TEXT: StyleId = StyleId::from_static("CommentText");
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
    fn sessions_never_give_out_the_same_id() {
        let mut alone = IdCounter::new(0, [3, 1]);
        let mut other = IdCounter::new(5, [3, 1]);
        let first = other.next();
        assert_eq!((alone.next(), alone.next()), (4, 5));
        assert_eq!(first, (5 << 40) + 1);
        // Ids of others do not matter to a counter, its own do.
        alone.note(first);
        assert_eq!(alone.next(), 6);
        let mut back = IdCounter::new(5, [4, first]);
        assert_eq!(back.next(), first + 1);
        // The highest session still leaves room to count.
        let mut last = IdCounter::new(u32::MAX, []);
        assert_eq!(last.next(), (((1 << 24) - 2) << 40) + 1);
    }

    #[test]
    fn settled_ids_are_the_same_everywhere_and_nobodys() {
        let id = settled_id(&[1, 2, 3], |_| false);
        assert_eq!(id, settled_id(&[1, 2, 3], |_| false));
        assert_ne!(id, settled_id(&[1, 3, 2], |_| false));
        assert_eq!(settled_id(&[1, 2, 3], |taken| taken == id), id + 1);
        let mut last = IdCounter::new(u32::MAX, [id]);
        assert!(last.next() < id & !((1 << 40) - 1));
    }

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
