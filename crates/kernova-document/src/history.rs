use crate::{Document, EditError, Origin, Transaction};
use kernova_history::Undoable;

/// Undo and redo stacks of a document's transactions.
pub type History = kernova_history::History<Transaction>;

impl Undoable for Transaction {
    type Content = Document;
    type Error = EditError;

    fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    fn origin(&self) -> Origin {
        self.origin
    }

    fn inverted(&self) -> Self {
        Transaction::inverted(self)
    }

    fn apply_to(&self, doc: &mut Document) -> Result<(), EditError> {
        doc.apply(self)
    }

    /// Keeps the selection from before this transaction, and takes the one
    /// after `next`.
    fn absorb(&mut self, next: Self) {
        self.steps.extend(next.steps);
        self.selection_after = next.selection_after;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Origin, Position};

    fn type_text(doc: &mut Document, text: &str) -> Transaction {
        let end = doc.end();
        doc.edit(Origin::User, |tx| tx.insert_text(end, text))
            .unwrap()
            .1
    }

    #[test]
    fn merged_typing_undoes_at_once() {
        let mut doc = Document::new();
        let mut history = History::default();
        for c in ["a", "b", "c"] {
            let tx = type_text(&mut doc, c);
            history.record_merged(tx);
        }
        assert_eq!(doc.plain_text(), "abc");
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.plain_text(), "");
        assert!(!history.can_undo());
        assert!(history.can_redo());
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut doc = Document::new();
        let mut history = History::default();
        let tx = type_text(&mut doc, "a");
        history.record(tx);
        history.undo(&mut doc).unwrap();
        let tx = type_text(&mut doc, "b");
        history.record(tx);
        assert!(!history.can_redo());
        assert_eq!(history.redo(&mut doc).unwrap(), None);
    }

    #[test]
    fn limit_drops_the_oldest() {
        let mut doc = Document::new();
        let mut history = History::new(2);
        for c in ["a", "b", "c"] {
            let tx = type_text(&mut doc, c);
            history.record(tx);
        }
        history.undo(&mut doc).unwrap();
        history.undo(&mut doc).unwrap();
        assert_eq!(history.undo(&mut doc).unwrap(), None);
        assert_eq!(doc.plain_text(), "a");
    }

    #[test]
    fn failed_undo_keeps_the_transaction() {
        let mut doc = Document::new();
        let mut history = History::default();
        let tx = type_text(&mut doc, "a");
        history.record(tx);
        // Change the document behind the history's back.
        let block = doc.start().block;
        doc.edit(Origin::User, |tx| {
            tx.insert_text(Position::new(block, 0), "z")
        })
        .unwrap();
        assert_eq!(history.undo(&mut doc), Err(EditError::Mismatch));
        assert!(history.can_undo());
    }
}
