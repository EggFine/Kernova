//! What a transaction changed, for views that keep results for each block,
//! such as an editor's layout, and want to redo only those it touched.

use crate::{
    Block, BlockId, Document, ListId, ParagraphAttribute, Part, Setting, Step, StoryId, StyleId,
    TableId, Transaction,
};
use std::collections::{BTreeSet, HashSet};

/// Blocks that took the place of others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlocksReplaced {
    /// Index of the first, in the document as the replacements before this
    /// one left it.
    pub index: usize,
    /// How many blocks went.
    pub removed: usize,
    /// How many blocks came.
    pub inserted: usize,
}

/// What one or more transactions changed in a document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Changes {
    /// The blocks changed, added and removed, in the order it happened. A
    /// block that only changed counts as replaced by itself.
    pub blocks: Vec<BlocksReplaced>,
    /// Tables whose grid changed: rows, columns, merged cells or borders.
    pub tables: BTreeSet<TableId>,
    /// Lists whose definition changed.
    pub lists: BTreeSet<ListId>,
    /// Styles added, changed or removed.
    pub styles: BTreeSet<StyleId>,
    /// Whether a section began or ended elsewhere, or its pages changed: the
    /// paper, the margins, or which header or footer they show.
    pub sections: bool,
    /// Whether the theme changed. Anything may look different then, so every
    /// block and style is among those changed.
    pub theme: bool,
    /// Whether a comment was added or removed, or one's writer, time or
    /// state changed. That the text of one did is in `stories`, and that one
    /// is on other text in `blocks`.
    pub comments: bool,
    /// Stories beside the body that were added, changed or removed.
    pub stories: BTreeSet<StoryId>,
}

impl Changes {
    /// Whether nothing changed that a view of the text shows.
    pub fn is_empty(&self) -> bool {
        *self == Changes::default()
    }

    /// Adds what a later transaction changed.
    pub fn append(&mut self, later: Changes) {
        self.blocks.extend(later.blocks);
        self.tables.extend(later.tables);
        self.lists.extend(later.lists);
        self.styles.extend(later.styles);
        self.sections |= later.sections;
        self.theme |= later.theme;
        self.comments |= later.comments;
        self.stories.extend(later.stories);
    }
}

impl Transaction {
    /// What this transaction changed, told by the document it left. Of the
    /// body's blocks, each it changed is there, if several times, once.
    pub fn changes(&self, after: &Document) -> Changes {
        let mut changes = Changes::default();
        let mut written = BTreeSet::new();
        let ends_section = |block: &Block| {
            let paragraph = block.as_paragraph();
            paragraph.is_some_and(|paragraph| paragraph.section.is_some())
        };
        for step in &self.steps {
            match step {
                Step::InsertText { at, .. }
                | Step::DeleteText { at, .. }
                | Step::FormatText { at, .. } => written.extend(after.place_of(at.block)),
                Step::Set(setting) => match setting {
                    Setting::Paragraph(id, change) => {
                        written.extend(after.place_of(*id));
                        changes.sections |= matches!(change.new, ParagraphAttribute::Section(_));
                    }
                    Setting::Section(..) | Setting::Document(_) => changes.sections = true,
                    Setting::Comment(..) => changes.comments = true,
                    Setting::Theme(_) => changes.theme = true,
                    Setting::Meta(_) => {}
                    Setting::Style(id, _) => drop(changes.styles.insert(id.clone())),
                    Setting::List(id, _) => drop(changes.lists.insert(*id)),
                    Setting::Table(id, _)
                    | Setting::Row(id, ..)
                    | Setting::Column(id, ..)
                    | Setting::Merge(id, ..) => drop(changes.tables.insert(*id)),
                },
                Step::Add(part) | Step::Remove(part) => match &**part {
                    Part::Style(style) => drop(changes.styles.insert(style.id.clone())),
                    Part::List(id, _) => drop(changes.lists.insert(*id)),
                    Part::Table(id, _) => drop(changes.tables.insert(*id)),
                    Part::Image(..) => {}
                    Part::Section(..) => changes.sections = true,
                    Part::Comment(..) => changes.comments = true,
                },
                Step::InsertLines { table, .. } | Step::DeleteLines { table, .. } => {
                    changes.tables.insert(*table);
                }
                Step::Split { format, mark, .. } | Step::Join { format, mark, .. } => {
                    let mark_ends_one = mark.get().is_some_and(|mark| mark.section.is_some());
                    changes.sections |= format.section.is_some() || mark_ends_one;
                }
                Step::InsertBlocks { blocks, .. } | Step::DeleteBlocks { blocks, .. } => {
                    changes.sections |= blocks.iter().any(ends_section);
                }
                // Which blocks end one is only known of the others.
                Step::MoveBlocks { .. } => changes.sections |= !after.sections().is_empty(),
            }
        }
        self.rearranged(after, &mut changes);
        if changes.theme {
            changes.stories.extend(after.stories().map(|(id, _)| id));
            let styles = after.styles().iter().map(|style| style.id.clone());
            changes.styles.extend(styles);
            written = (0..after.blocks().len()).collect();
        }
        // What is still there and changed only in place, at the end.
        for index in written {
            if index >= after.blocks().len() {
                changes
                    .stories
                    .extend(after.story_of(after.all_blocks()[index].id));
                continue;
            }
            match changes.blocks.last_mut() {
                Some(last)
                    if last.removed == last.inserted && last.index + last.removed == index =>
                {
                    last.removed += 1;
                    last.inserted += 1;
                }
                _ => changes.blocks.push(BlocksReplaced {
                    index,
                    removed: 1,
                    inserted: 1,
                }),
            }
        }
        changes
    }

    /// Adds the blocks that came, went or were cut or joined, in the order it
    /// happened. The steps name blocks by their ids; where those were is
    /// found by going back from how the blocks stand after the last step.
    fn rearranged(&self, after: &Document, changes: &mut Changes) {
        let is_rearranging = |step: &&Step| {
            matches!(
                step,
                Step::Split { .. }
                    | Step::Join { .. }
                    | Step::InsertBlocks { .. }
                    | Step::DeleteBlocks { .. }
                    | Step::MoveBlocks { .. }
            )
        };
        let mut steps = self.steps.iter().rev().filter(is_rearranging).peekable();
        // The ids as they stood after the step at hand, once one was undone.
        let mut ids: Option<Vec<BlockId>> = None;
        // Which ids start a story, and how many blocks the body has.
        let mut heads: HashSet<BlockId> = after.stories().map(|(id, _)| id.0).collect();
        let mut body = after.blocks().len();
        while let Some(step) = steps.next() {
            let place_of = |id: BlockId| match &ids {
                Some(ids) => ids.iter().position(|other| *other == id),
                None => after.place_of(id),
            };
            let place_after = |after: Option<BlockId>| match after {
                Some(id) => place_of(id).map_or(0, |place| place + 1),
                None => 0,
            };
            // Backwards: what stands there now, and what stood there before.
            let mut undone: Vec<(usize, usize, Vec<BlockId>)> = Vec::new();
            match step {
                Step::Split { at, .. } => {
                    undone.push((place_of(at.block).unwrap_or(0), 2, vec![at.block]));
                }
                Step::Join { at, tail, .. } => {
                    let place = place_of(at.block).unwrap_or(0);
                    undone.push((place, 1, vec![at.block, *tail]));
                }
                Step::InsertBlocks { after, blocks } => {
                    undone.push((place_after(*after), blocks.len(), Vec::new()));
                }
                Step::DeleteBlocks { after, blocks } => {
                    let starts = blocks.iter().filter(|block| block.is_boundary());
                    heads.extend(starts.map(|block| block.id));
                    let gone = blocks.iter().map(|block| block.id).collect();
                    undone.push((place_after(*after), 0, gone));
                }
                Step::MoveBlocks { blocks, from, to } => {
                    let (len, back) = (blocks.len(), place_after(*to));
                    let mut start = place_after(*from);
                    if start > back {
                        start -= len;
                    }
                    undone.push((back, len, Vec::new()));
                    undone.push((start, 0, blocks.clone()));
                }
                _ => {}
            }
            for (place, inserted, before) in undone {
                let removed = before.len();
                if place + inserted <= body && place <= body {
                    changes.blocks.push(BlocksReplaced {
                        index: place,
                        removed,
                        inserted,
                    });
                    body = body + removed - inserted;
                } else {
                    // Of stories: those that start here, or the one it is in.
                    let now = |place: usize| match &ids {
                        Some(ids) => ids[place],
                        None => after.all_blocks()[place].id,
                    };
                    let here = (place..place + inserted).map(now);
                    let starts = here.chain(before.iter().copied());
                    let starts: Vec<BlockId> = starts.filter(|id| heads.contains(id)).collect();
                    let around = || (0..place).rev().map(now).find(|id| heads.contains(id));
                    match starts.is_empty() {
                        true => changes.stories.extend(around().map(StoryId)),
                        false => changes.stories.extend(starts.into_iter().map(StoryId)),
                    }
                }
                if steps.peek().is_some() {
                    let all = || after.all_blocks().iter().map(|block| block.id).collect();
                    ids.get_or_insert_with(all)
                        .splice(place..place + inserted, before);
                }
            }
        }
        changes.blocks.reverse();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Rng, random_document, random_edit, seeds};
    use crate::{Origin, PageSetup, Paragraph, Position, TableDef};
    use kernova_history::Undoable;

    fn document(texts: &[&str]) -> Document {
        let mut builder = Document::builder();
        for text in texts {
            builder.push(Paragraph::with_text(*text));
        }
        builder.build()
    }

    /// Checks that a block that was not replaced is the same as it was, and
    /// stands where the replacements lead to.
    fn check(from: &Document, changes: &Changes, to: &Document) {
        for (index, kept) in follow(from, changes, to).into_iter().enumerate() {
            let block = &to.blocks()[index];
            if let Some(id) = kept {
                assert_eq!(block.id.0, id);
                assert_eq!(
                    from.block(block.id),
                    Some(block),
                    "a kept block is the same"
                );
            }
        }
    }

    #[test]
    fn whatever_changes_is_said() {
        for seed in seeds(3000) {
            let mut rng = Rng::new(seed);
            let before = random_document(&mut rng);
            let mut doc = before.clone();
            let mut all = Transaction::default();
            for _ in 0..rng.below(6) + 1 {
                let edit = random_edit(&mut doc, &mut rng);
                match rng.chance(50) {
                    true => all.steps.extend(edit.steps),
                    false => all.absorb(edit),
                }
            }
            let changes = all.changes(&doc);
            assert!(changes.theme || before.theme() == doc.theme());
            check(&before, &changes, &doc);
            check(&doc, &all.inverted().changes(&before), &before);
            let sections = |doc: &Document| {
                let spans = doc.section_spans().into_iter();
                let ends = spans.map(|span| (span.id, doc.section(span.id).cloned()));
                (ends.collect::<Vec<_>>(), *doc.settings())
            };
            assert!(changes.sections || sections(&before) == sections(&doc));
            for (id, table) in doc.tables() {
                assert!(changes.tables.contains(id) || before.table(*id) == Some(table));
            }
            for (id, list) in doc.lists() {
                assert!(changes.lists.contains(id) || before.list(*id) == Some(list));
            }
            for (id, _) in doc.stories().chain(before.stories()) {
                let known = changes.stories.contains(&id);
                assert!(known || before.story(id) == doc.story(id));
            }
            for style in doc.styles().iter() {
                let known = changes.styles.contains(&style.id);
                assert!(known || before.styles().get(&style.id) == Some(style));
            }
        }
    }

    /// Follows the replacements on a list of block ids.
    fn follow(before: &Document, changes: &Changes, after: &Document) -> Vec<Option<u64>> {
        let mut ids: Vec<Option<u64>> = before.blocks().iter().map(|b| Some(b.id.0)).collect();
        for replaced in &changes.blocks {
            let at = replaced.index..replaced.index + replaced.removed;
            ids.splice(at, std::iter::repeat_n(None, replaced.inserted));
        }
        assert_eq!(ids.len(), after.blocks().len());
        ids
    }

    #[test]
    fn changes_say_which_blocks_to_look_at_again() {
        let mut doc = document(&["一", "二", "三", "四"]);
        let before = doc.clone();
        let (second, fourth) = (doc.blocks()[1].id, doc.blocks()[3].id);
        let (_, transaction) = doc
            .edit(Origin::User, |tx| {
                tx.split_block(Position::new(second, 0))?;
                tx.insert_text(Position::new(fourth, 0), "第")?;
                tx.remove_block(second)
            })
            .unwrap();
        for (from, changes, to) in [
            (&before, transaction.changes(&doc), &doc),
            (&doc, transaction.inverted().changes(&before), &before),
        ] {
            check(from, &changes, to);
        }
    }

    #[test]
    fn changes_name_what_else_changed() {
        let mut doc = document(&["一"]);
        let at = doc.start();
        let (_, transaction) = doc
            .edit(Origin::User, |tx| {
                tx.set_page(PageSetup::letter())?;
                tx.insert_table(at, TableDef::new(2, 2, 200.0))
            })
            .unwrap();
        let mut changes = transaction.changes(&doc);
        assert!(changes.sections);
        assert_eq!(changes.tables.len(), 1);
        assert!(!changes.is_empty());

        let (_, typed) = doc
            .edit(Origin::User, |tx| tx.insert_text(at, "字"))
            .unwrap();
        let blocks = changes.blocks.len();
        changes.append(typed.changes(&doc));
        assert_eq!(changes.blocks.len(), blocks + 1);
        assert!(changes.sections);
        assert!(Transaction::default().changes(&doc).is_empty());
    }
}
