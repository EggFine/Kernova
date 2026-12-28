//! What is worked out from each block of a document by itself, such as how
//! many words it has: after an edit, only for the blocks it touched.

use crate::breaking::is_east_asian;
use kernova_document::{Block, Changes, Document, Paragraph, View};

/// Something about each block of a document, in the blocks' order.
pub(super) struct PerBlock<T>(Vec<Option<T>>);

impl<T> PerBlock<T> {
    pub fn new(doc: &Document, work_out: impl Fn(&Block) -> T) -> Self {
        PerBlock(
            doc.blocks()
                .iter()
                .map(|block| Some(work_out(block)))
                .collect(),
        )
    }

    /// Follows changes that led to `doc`.
    pub fn update(&mut self, doc: &Document, changes: &Changes, work_out: impl Fn(&Block) -> T) {
        if !self.update_in_place(doc, changes, |_, block| work_out(block)) {
            self.realign(doc, changes, work_out);
        }
    }

    /// Typing and formatting normally replace a single run of blocks in
    /// place. There are no holes to fill or later indices to shift.
    fn update_in_place(
        &mut self,
        doc: &Document,
        changes: &Changes,
        mut replace: impl FnMut(&T, &Block) -> T,
    ) -> bool {
        let [change] = changes.blocks.as_slice() else {
            return false;
        };
        if change.removed != change.inserted || self.0.len() != doc.blocks().len() {
            return false;
        }
        let range = change.index..change.index.saturating_add(change.inserted);
        let Some(slots) = self.0.get_mut(range.clone()) else {
            return false;
        };
        for (slot, block) in slots.iter_mut().zip(&doc.blocks()[range]) {
            let old = slot.as_ref().expect("aligned block cache");
            *slot = Some(replace(old, block));
        }
        true
    }

    /// Indices in compound edits refer to intermediate documents. Align
    /// all entries first, then compute missing values in the final document.
    fn realign(&mut self, doc: &Document, changes: &Changes, work_out: impl Fn(&Block) -> T) {
        for replaced in &changes.blocks {
            let end = self.0.len();
            let range = replaced.index.min(end)..(replaced.index + replaced.removed).min(end);
            let to_come = std::iter::repeat_with(|| None).take(replaced.inserted);
            self.0.splice(range, to_come);
        }
        if self.0.len() != doc.blocks().len() {
            debug_assert!(false, "changes that do not lead to the document");
            *self = PerBlock::new(doc, work_out);
            return;
        }
        for (known, block) in self.0.iter_mut().zip(doc.blocks()) {
            known.get_or_insert_with(|| work_out(block));
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.0.iter().flatten()
    }
}

/// The status bar reads this on every frame, even when only the caret moved.
pub(super) struct WordCount {
    by_block: PerBlock<usize>,
    total: usize,
}

impl WordCount {
    pub fn new(doc: &Document) -> Self {
        let by_block = PerBlock::new(doc, words);
        let total = by_block.iter().sum();
        Self { by_block, total }
    }

    pub fn total(&self) -> usize {
        self.total
    }

    pub fn update(&mut self, doc: &Document, changes: &Changes) {
        if !self.by_block.update_in_place(doc, changes, |old, block| {
            let new = words(block);
            self.total = self.total - old + new;
            new
        }) {
            self.by_block.realign(doc, changes, words);
            self.total = self.by_block.iter().sum();
        }
    }
}

/// How many words a document has, counted as [`words`] does.
pub fn count_words(doc: &Document) -> usize {
    doc.blocks().iter().map(words).sum()
}

/// A block's words as Word counts them for Chinese: each Chinese, Japanese
/// or Korean character, plus each run of other letters and digits.
pub(super) fn words(block: &Block) -> usize {
    let characters = |paragraph: &Paragraph| {
        let mut count = 0;
        let mut in_word = false;
        for ch in paragraph.runs.iter().flat_map(|run| run.text.chars()) {
            if is_east_asian(ch) && ch.is_alphanumeric() {
                count += 1;
                in_word = false;
            } else if ch.is_alphanumeric() {
                count += usize::from(!in_word);
                in_word = true;
            } else {
                in_word = false;
            }
        }
        count
    };
    // What was taken out counts no more, though it may still be there.
    let paragraph = block.as_paragraph();
    paragraph.map_or(0, |paragraph| match paragraph.has_tracked() {
        true => characters(&paragraph.shown(View::Final).paragraph),
        false => characters(paragraph),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{Origin, Position};

    #[test]
    fn cached_total_tracks_typing_splits_compound_edits_undo_and_redo() {
        let mut builder = Document::builder();
        for text in ["第一段", "two words", "2027 年，Kernova"] {
            builder.push(Paragraph::with_text(text));
        }
        let mut doc = builder.build();
        let mut count = WordCount::new(&doc);
        assert_eq!(count.total(), count_words(&doc));
        let second = doc.blocks()[1].id;
        let first = doc.blocks()[0].id;
        let mut transactions = Vec::new();
        for step in 0..4 {
            let (_, tx) = doc
                .edit(Origin::User, |tx| match step {
                    0 => tx.insert_text(Position::new(second, 0), "又一"),
                    1 => {
                        tx.insert_text(Position::new(first, 0), "一")?;
                        tx.insert_text(Position::new(second, 0), "word ")
                    }
                    2 => tx.split_block(Position::new(second, 5)),
                    _ => tx.insert_text(Position::new(second, 0), "终"),
                })
                .unwrap();
            count.update(&doc, &tx.changes(&doc));
            assert_eq!(count.total(), count_words(&doc));
            transactions.push(tx);
        }
        for tx in transactions
            .iter()
            .rev()
            .map(|tx| tx.inverted())
            .chain(transactions.iter().cloned())
        {
            doc.apply(&tx).unwrap();
            count.update(&doc, &tx.changes(&doc));
            assert_eq!(count.total(), count_words(&doc));
        }
    }

    #[test]
    fn counts_follow_edits() {
        let mut builder = Document::builder();
        for text in ["第一段", "two words", "2027 年，Kernova"] {
            builder.push(Paragraph::with_text(text));
        }
        let mut doc = builder.build();
        let mut count = PerBlock::new(&doc, words);
        let counts = |count: &PerBlock<usize>| count.iter().copied().collect::<Vec<_>>();
        assert_eq!(counts(&count), [3, 2, 3]);
        let second = doc.blocks()[1].id;
        let (_, transaction) = doc
            .edit(Origin::User, |tx| {
                tx.split_block(Position::new(second, 3))?;
                tx.insert_text(Position::new(second, 0), "又一")
            })
            .unwrap();
        // Only what changed is worked out again.
        let kept = [doc.blocks()[0].id, doc.blocks()[3].id];
        count.update(&doc, &transaction.changes(&doc), |block| {
            assert!(!kept.contains(&block.id));
            words(block)
        });
        assert_eq!(counts(&count), [3, 3, 1, 3]);
        let undone = transaction.inverted();
        doc.apply(&undone).unwrap();
        count.update(&doc, &undone.changes(&doc), words);
        assert_eq!(counts(&count), [3, 2, 3]);
    }
}
