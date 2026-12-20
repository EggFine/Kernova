use crate::{Document, EditError, Origin, Transaction};

/// Undo and redo stacks of transactions.
#[derive(Clone, Debug)]
pub struct History {
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
    limit: usize,
}

impl Default for History {
    fn default() -> Self {
        History::new(1000)
    }
}

impl History {
    /// A history that keeps at most `limit` undoable transactions.
    pub fn new(limit: usize) -> Self {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
        }
    }

    /// Records a transaction that was just made. Empty transactions are
    /// ignored; any other clears the redo stack.
    pub fn record(&mut self, transaction: Transaction) {
        if transaction.is_empty() {
            return;
        }
        self.redo.clear();
        self.undo.push(transaction);
        if self.undo.len() > self.limit {
            let excess = self.undo.len() - self.limit;
            self.undo.drain(..excess);
        }
    }

    /// Records a transaction as part of the previous one if both have the
    /// same origin, so that a burst of typing is undone in one step. The
    /// caller decides what counts as a burst. The merged transaction keeps
    /// the first one's `selection_before` and this one's `selection_after`.
    pub fn record_merged(&mut self, transaction: Transaction) {
        if transaction.is_empty() {
            return;
        }
        match self.undo.last_mut() {
            Some(last) if last.origin == transaction.origin => {
                self.redo.clear();
                last.steps.extend(transaction.steps);
                last.selection_after = transaction.selection_after;
            }
            _ => self.record(transaction),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Who made the change [`History::undo`] would undo next.
    pub fn undo_origin(&self) -> Option<Origin> {
        self.undo.last().map(|transaction| transaction.origin)
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Undoes the last transaction and returns the transaction that was
    /// applied to do it, or `None` if there is nothing to undo.
    pub fn undo(&mut self, doc: &mut Document) -> Result<Option<Transaction>, EditError> {
        let Some(transaction) = self.undo.pop() else {
            return Ok(None);
        };
        let inverse = transaction.inverted();
        if let Err(error) = doc.apply(&inverse) {
            self.undo.push(transaction);
            return Err(error);
        }
        self.redo.push(transaction);
        Ok(Some(inverse))
    }

    /// Redoes the last undone transaction and returns it, or `None` if there
    /// is nothing to redo.
    pub fn redo(&mut self, doc: &mut Document) -> Result<Option<Transaction>, EditError> {
        let Some(transaction) = self.redo.pop() else {
            return Ok(None);
        };
        if let Err(error) = doc.apply(&transaction) {
            self.redo.push(transaction);
            return Err(error);
        }
        self.undo.push(transaction.clone());
        Ok(Some(transaction))
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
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
