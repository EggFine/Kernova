//! How many words the document has, counted again only where it changed.

use crate::breaking::is_east_asian;
use kernova_document::{Changes, Document, Paragraph};

/// Words as Word counts them for Chinese: each Chinese, Japanese or Korean
/// character, plus each run of other letters and digits.
pub fn count_words(doc: &Document) -> usize {
    WordCount::new(doc).total()
}

/// The words of each block of a document.
pub(super) struct WordCount {
    /// By the block's index; `None` until it is counted.
    blocks: Vec<Option<usize>>,
    total: usize,
}

impl WordCount {
    pub fn new(doc: &Document) -> Self {
        let mut count = WordCount {
            blocks: vec![None; doc.blocks().len()],
            total: 0,
        };
        count.fill(doc);
        count
    }

    /// See [`count_words`].
    pub fn total(&self) -> usize {
        self.total
    }

    /// Follows changes that led to `doc`.
    pub fn update(&mut self, doc: &Document, changes: &Changes) {
        for replaced in &changes.blocks {
            let end = self.blocks.len();
            let range = replaced.index.min(end)..(replaced.index + replaced.removed).min(end);
            let counted = std::iter::repeat_n(None, replaced.inserted);
            let gone = self.blocks.splice(range, counted);
            self.total -= gone.flatten().sum::<usize>();
        }
        if self.blocks.len() == doc.blocks().len() {
            self.fill(doc);
        } else {
            debug_assert!(false, "changes that do not lead to the document");
            *self = WordCount::new(doc);
        }
    }

    fn fill(&mut self, doc: &Document) {
        for (count, block) in self.blocks.iter_mut().zip(doc.blocks()) {
            if count.is_none() {
                let words = block.as_paragraph().map_or(0, words);
                self.total += words;
                *count = Some(words);
            }
        }
    }
}

fn words(paragraph: &Paragraph) -> usize {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{Origin, Position};

    #[test]
    fn counts_follow_edits() {
        let mut builder = Document::builder();
        for text in ["第一段", "two words", "2027 年，Kernova"] {
            builder.push(Paragraph::with_text(text));
        }
        let mut doc = builder.build();
        let mut count = WordCount::new(&doc);
        assert_eq!(count.total(), 3 + 2 + 3);
        let second = doc.blocks()[1].id;
        let (_, transaction) = doc
            .edit(Origin::User, |tx| {
                tx.split_block(Position::new(second, 3))?;
                tx.insert_text(Position::new(second, 0), "又一")
            })
            .unwrap();
        count.update(&doc, &transaction.changes(&doc));
        assert_eq!(count.total(), 3 + 3 + 1 + 3);
        assert_eq!(count.total(), WordCount::new(&doc).total());
        let undone = transaction.inverted();
        doc.apply(&undone).unwrap();
        count.update(&doc, &undone.changes(&doc));
        assert_eq!(count.total(), 8);
    }
}
