//! Where what was read stands in the file, for saving into it again.

use crate::xml::Element;
use kernova_document::{ListId, ParagraphProps, RunProps, TableId};
use kernova_ooxml::tree::{PLACE, Tree};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// The bytes an element takes up in its part.
pub(crate) type Span = Range<usize>;

/// The place of an element read from a tree that says it.
pub(crate) fn place(element: &Element) -> Option<Span> {
    let (start, end) = element.attr(PLACE)?.split_once('-')?;
    Some(start.parse().ok()?..end.parse().ok()?)
}

/// Where the texts of a document stand.
#[derive(Default)]
pub(crate) struct Trace {
    /// The body, then the others in the order of their stories.
    pub texts: Vec<TextTrace>,
    /// Those that are still being read, each within the one before it.
    open: Vec<TextTrace>,
    /// A `w:numId` of each list.
    pub lists: HashMap<ListId, i64>,
}

/// The paragraphs of a part, or of a comment in one.
pub(crate) struct TextTrace {
    pub part: String,
    pub tree: Arc<Tree>,
    /// Where the `w:comment` starts, if it is one.
    pub comment: Option<usize>,
    /// The paragraphs in the order they were read.
    pub paragraphs: Vec<ParagraphTrace>,
    pub tables: Vec<TableTrace>,
}

/// A `w:p`.
pub(crate) struct ParagraphTrace {
    pub place: Span,
    /// Its text, in the order it stands.
    pub pieces: Vec<Piece>,
    /// What it says of itself, without what the table it is in adds.
    pub own: ParagraphProps,
    /// Whether it is its style that puts it in a list.
    pub styled_list: bool,
}

/// Text of a paragraph from one element.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    /// The element that shows it: a `w:t`, a drawing, or everything from
    /// the start of a field to its end.
    pub span: Span,
    pub text: String,
    pub props: RunProps,
}

/// A `w:tbl` that is not in another.
pub(crate) struct TableTrace {
    pub place: Span,
    pub id: TableId,
    pub rows: Vec<RowTrace>,
}

pub(crate) struct RowTrace {
    pub place: Span,
    pub cells: Vec<CellTrace>,
}

pub(crate) struct CellTrace {
    pub place: Span,
    /// The columns of the grid it takes up.
    pub columns: Range<usize>,
}

impl Trace {
    /// Notes that what is read next is in a part, and in which comment there.
    pub fn begin(&mut self, part: &str, tree: Arc<Tree>, comment: Option<Span>) {
        self.open.push(TextTrace {
            part: part.to_owned(),
            tree,
            comment: comment.map(|place| place.start),
            paragraphs: Vec::new(),
            tables: Vec::new(),
        });
    }

    /// The text being read.
    pub fn text(&mut self) -> Option<&mut TextTrace> {
        self.open.last_mut()
    }

    /// Forgets the text being read, which turned out to be none.
    pub fn cancel(&mut self) {
        self.open.pop();
    }

    /// Ends the text being read, which is the body if there is no other.
    pub fn end(&mut self) {
        if let Some(text) = self.open.pop() {
            let place = if self.open.is_empty() {
                0
            } else {
                self.texts.len()
            };
            self.texts.insert(place, text);
        }
    }
}
