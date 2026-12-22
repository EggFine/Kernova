//! What a transaction changed, for views that keep results for each block,
//! such as an editor's layout, and want to redo only those it touched.

use crate::{ListId, Step, StyleId, TableId, Transaction};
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
    /// What this transaction changed.
    pub fn changes(&self) -> Changes {
        let mut changes = Changes::default();
        for step in &self.steps {
            match step {
                Step::ReplaceBlocks {
                    index,
                    removed,
                    inserted,
                } => changes.blocks.push(BlocksReplaced {
                    index: *index,
                    removed: removed.len(),
                    inserted: inserted.len(),
                }),
                Step::SetPage { .. } => changes.page = true,
                Step::SetHeaderFooter { .. } => changes.header_footer = true,
                Step::SetStyle { id, .. } => {
                    changes.styles.insert(id.clone());
                }
                Step::SetList { id, .. } => {
                    changes.lists.insert(*id);
                }
                Step::SetTable { id, .. } => {
                    changes.tables.insert(*id);
                }
                Step::SetMeta { .. } | Step::SetImage { .. } => {}
            }
        }
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Origin, PageSetup, Paragraph, Position, TableDef};

    fn document(texts: &[&str]) -> Document {
        let mut builder = Document::builder();
        for text in texts {
            builder.push(Paragraph::with_text(*text));
        }
        builder.build()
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
            (&before, transaction.changes(), &doc),
            (&doc, transaction.inverted().changes(), &before),
        ] {
            for (index, kept) in follow(from, &changes, to).into_iter().enumerate() {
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
        let mut changes = transaction.changes();
        assert!(changes.page && !changes.header_footer);
        assert_eq!(changes.tables.len(), 1);
        assert!(!changes.is_empty());

        let (_, typed) = doc
            .edit(Origin::User, |tx| tx.insert_text(at, "字"))
            .unwrap();
        let blocks = changes.blocks.len();
        changes.append(typed.changes());
        assert_eq!(changes.blocks.len(), blocks + 1);
        assert!(changes.page);
        assert!(Transaction::default().changes().is_empty());
    }
}
