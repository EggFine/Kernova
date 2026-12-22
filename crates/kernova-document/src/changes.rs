//! What a transaction changed, for views that keep results for each block,
//! such as an editor's layout, and want to redo only those it touched.

use crate::{BlockId, Document, ListId, Part, Setting, Step, StyleId, TableId, Transaction};
use std::collections::BTreeSet;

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
    /// Whether the paper or the margins changed.
    pub page: bool,
    /// Whether the headers or footers changed.
    pub header_footer: bool,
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
        self.page |= later.page;
        self.header_footer |= later.header_footer;
    }
}

impl Transaction {
    /// What this transaction changed, told by the document it left. A block
    /// it changed several times is there once.
    pub fn changes(&self, after: &Document) -> Changes {
        let mut changes = Changes::default();
        let mut written = BTreeSet::new();
        for step in &self.steps {
            match step {
                Step::InsertText { at, .. }
                | Step::DeleteText { at, .. }
                | Step::FormatText { at, .. } => written.extend(after.index_of(at.block)),
                Step::Set(setting) => match setting {
                    Setting::Paragraph(id, _) => written.extend(after.index_of(*id)),
                    Setting::Page(_) => changes.page = true,
                    Setting::HeaderFooter(_) => changes.header_footer = true,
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
                },
                Step::InsertLines { table, .. } | Step::DeleteLines { table, .. } => {
                    changes.tables.insert(*table);
                }
                Step::Split { .. }
                | Step::Join { .. }
                | Step::InsertBlocks { .. }
                | Step::DeleteBlocks { .. }
                | Step::MoveBlocks { .. } => {}
            }
        }
        changes.blocks = self.rearranged(after);
        // What is still there and changed only in place, at the end.
        for index in written {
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

    /// The blocks that came, went or were cut or joined, in the order it
    /// happened. The steps name blocks by their ids; where those were is
    /// found by going back from how the blocks stand after the last step.
    fn rearranged(&self, after: &Document) -> Vec<BlocksReplaced> {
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
        let mut blocks = Vec::new();
        // The ids as they stood after the step at hand, once one was undone.
        let mut ids: Option<Vec<BlockId>> = None;
        while let Some(step) = steps.next() {
            let index_of = |id: BlockId| match &ids {
                Some(ids) => ids.iter().position(|other| *other == id),
                None => after.index_of(id),
            };
            let index_after = |after: Option<BlockId>| match after {
                Some(id) => index_of(id).map_or(0, |index| index + 1),
                None => 0,
            };
            // Backwards: what stands there now, and what stood there before.
            let mut undone: Vec<(usize, usize, Vec<BlockId>)> = Vec::new();
            match step {
                Step::Split { at, .. } => {
                    undone.push((index_of(at.block).unwrap_or(0), 2, vec![at.block]));
                }
                Step::Join { at, tail, .. } => {
                    let index = index_of(at.block).unwrap_or(0);
                    undone.push((index, 1, vec![at.block, *tail]));
                }
                Step::InsertBlocks { after, blocks } => {
                    undone.push((index_after(*after), blocks.len(), Vec::new()));
                }
                Step::DeleteBlocks { after, blocks } => {
                    let gone = blocks.iter().map(|block| block.id).collect();
                    undone.push((index_after(*after), 0, gone));
                }
                Step::MoveBlocks { blocks, from, to } => {
                    let (len, back) = (blocks.len(), index_after(*to));
                    let mut start = index_after(*from);
                    if start > back {
                        start -= len;
                    }
                    undone.push((back, len, Vec::new()));
                    undone.push((start, 0, blocks.clone()));
                }
                _ => {}
            }
            for (index, inserted, before) in undone {
                blocks.push(BlocksReplaced {
                    index,
                    removed: before.len(),
                    inserted,
                });
                if steps.peek().is_some() {
                    let all = || after.blocks().iter().map(|block| block.id).collect();
                    ids.get_or_insert_with(all)
                        .splice(index..index + inserted, before);
                }
            }
        }
        blocks.reverse();
        blocks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Rng, random_document, random_edit};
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
        for seed in 0..3000 {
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
            check(&before, &changes, &doc);
            check(&doc, &all.inverted().changes(&before), &before);
            assert!(changes.page || before.page() == doc.page());
            for (id, table) in doc.tables() {
                assert!(changes.tables.contains(id) || before.table(*id) == Some(table));
            }
            for (id, list) in doc.lists() {
                assert!(changes.lists.contains(id) || before.list(*id) == Some(list));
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
        assert!(changes.page && !changes.header_footer);
        assert_eq!(changes.tables.len(), 1);
        assert!(!changes.is_empty());

        let (_, typed) = doc
            .edit(Origin::User, |tx| tx.insert_text(at, "字"))
            .unwrap();
        let blocks = changes.blocks.len();
        changes.append(typed.changes(&doc));
        assert_eq!(changes.blocks.len(), blocks + 1);
        assert!(changes.page);
        assert!(Transaction::default().changes(&doc).is_empty());
    }
}
