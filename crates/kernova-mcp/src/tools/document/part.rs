//! A part of a document: the paragraphs the user brought along to a question
//! to the assistant, and the ones it has put there since. It reads and
//! changes nothing else.
//!
//! Two things keep it to them. The tools work on [`DocumentPart::excerpt`],
//! in which the other paragraphs are not there to be read or named; and an
//! edit goes through only if [`DocumentPart::holds`] finds everything else
//! as it was, whatever the tool meant to do.

use kernova_document::{Block, BlockId, Document, Range, Section, SectionId, StoryId};
use std::collections::BTreeSet;

/// The paragraphs of a document the assistant may work on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentPart(BTreeSet<BlockId>);

/// Said to the model when an edit would have reached past the part.
pub const OUTSIDE: &str = "Not done: that would change something the user did not bring along. Only the paragraphs they brought, and ones added among them, can be changed; new paragraphs go after one of those, not at the start. To put something before the first of them, replace that paragraph with both.";

/// Said to the model when nothing of the part is left.
pub const GONE: &str =
    "The paragraphs the user brought along are not in the document any more. Tell them.";

impl DocumentPart {
    /// The whole paragraphs `selection` touches.
    pub fn selected(doc: &Document, selection: Range) -> Self {
        let place = |id| doc.index_of(id);
        let (Some(a), Some(b)) = (place(selection.start.block), place(selection.end.block)) else {
            return DocumentPart::default();
        };
        let (mut first, last) = (a.min(b), a.max(b));
        // One that ends at the start of a paragraph does not touch it, as
        // when whole lines are selected with Shift and the arrows.
        let end = if a <= b {
            selection.end
        } else {
            selection.start
        };
        let mut blocks = &doc.blocks()[first..=last];
        if end.offset == 0 && first < last {
            blocks = &blocks[..blocks.len() - 1];
        }
        // Nor does one that starts at the end of a paragraph with words.
        let start = if a <= b {
            selection.start
        } else {
            selection.end
        };
        let past = |block: &Block| {
            block
                .as_paragraph()
                .is_some_and(|paragraph| !paragraph.is_empty() && start.offset == paragraph.len())
        };
        if blocks.len() > 1 && past(&blocks[0]) {
            blocks = &blocks[1..];
            first += 1;
        }
        debug_assert!(first <= last);
        DocumentPart(blocks.iter().map(|block| block.id).collect())
    }

    /// Whether it is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains(&self, id: BlockId) -> bool {
        self.0.contains(&id)
    }

    /// How many of its paragraphs the document has.
    pub fn count(&self, doc: &Document) -> usize {
        doc.blocks()
            .iter()
            .filter(|block| self.contains(block.id))
            .count()
    }

    /// The part by itself, for the tools to work on; `None` when nothing of
    /// it is left.
    pub fn excerpt(&self, doc: &Document) -> Option<Document> {
        doc.excerpt(|id| self.contains(id))
    }

    /// Whether everything outside the part is in `after` as it was in
    /// `before`: the other paragraphs, their order and their tables, the
    /// texts beside the body, the sections with their pages and headers, and
    /// the styles; and whether whatever is new is where the part is. Only the
    /// comments on nothing but the part may be gone, with the text they were
    /// on.
    pub fn holds(&self, before: &Document, after: &Document) -> bool {
        // The places between the paragraphs outside, counted from the
        // start, that something of the part is in.
        let mut places = BTreeSet::new();
        let mut outside = Vec::new();
        for block in before.blocks() {
            if self.contains(block.id) {
                places.insert(outside.len());
            } else {
                outside.push(block);
            }
        }
        let mut seen = 0;
        for block in after.blocks() {
            match outside.get(seen) {
                Some(same) if same.id == block.id => {
                    if *same != block {
                        return false;
                    }
                    seen += 1;
                }
                _ if places.contains(&seen) => {}
                _ => return false,
            }
        }
        let tables_kept = outside.iter().all(|block| {
            block
                .as_paragraph()
                .and_then(|paragraph| paragraph.cell)
                .is_none_or(|cell| before.table(cell.table) == after.table(cell.table))
        });
        let lists_kept = before
            .lists()
            .iter()
            .all(|(id, list)| after.list(*id) == Some(list));
        let styles_kept = before
            .styles()
            .iter()
            .all(|style| after.styles().get(&style.id) == Some(style));
        let gone = self.own_comments(before, &outside);
        let stays = |id: StoryId| after.story(id).is_some() || !gone.contains(&id);
        let beside_kept = before
            .stories()
            .filter(|(id, _)| stays(*id))
            .eq(after.stories())
            && after
                .stories()
                .all(|(id, _)| before.story(id) == after.story(id))
            && before
                .comments()
                .iter()
                .filter(|(id, _)| stays(**id))
                .eq(after.comments());
        seen == outside.len()
            && beside_kept
            && tables_kept
            && lists_kept
            && styles_kept
            && sections(before) == sections(after)
            && before.settings() == after.settings()
            && before.meta() == after.meta()
    }

    /// The comments, with their replies, that are on none of the paragraphs
    /// `outside`.
    fn own_comments(&self, doc: &Document, outside: &[&Block]) -> BTreeSet<StoryId> {
        let others = outside.iter().filter_map(|block| block.as_paragraph());
        let others: BTreeSet<StoryId> = others
            .flat_map(|paragraph| paragraph.comment_ranges())
            .map(|(id, _)| id)
            .collect();
        let threads = doc.comment_threads().into_iter();
        let own = threads.filter(|thread| !others.contains(&thread.id));
        own.flat_map(|thread| thread.comments().collect::<Vec<_>>())
            .collect()
    }

    /// Takes in the paragraphs an edit added.
    pub fn grow(&mut self, before: &Document, after: &Document) {
        let known: BTreeSet<BlockId> = before.blocks().iter().map(|block| block.id).collect();
        let new = after.blocks().iter().map(|block| block.id);
        self.0.extend(new.filter(|id| !known.contains(id)));
    }
}

/// A document's sections in order, with their settings.
fn sections(doc: &Document) -> Vec<(SectionId, Option<&Section>)> {
    let spans = doc.section_spans().into_iter();
    spans.map(|span| (span.id, doc.section(span.id))).collect()
}
