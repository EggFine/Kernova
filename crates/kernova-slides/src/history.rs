use crate::{EditError, Presentation, Transaction};
use kernova_document::Origin;

/// Undo and redo stacks of a presentation's transactions.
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
    /// same origin, so that a burst of typing or a drag is undone in one
    /// step. The caller decides what counts as a burst.
    pub fn record_merged(&mut self, transaction: Transaction) {
        if transaction.is_empty() {
            return;
        }
        match self.undo.last_mut() {
            Some(last) if last.origin == transaction.origin => {
                self.redo.clear();
                last.steps.extend(transaction.steps);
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
    pub fn undo(&mut self, pres: &mut Presentation) -> Result<Option<Transaction>, EditError> {
        let Some(transaction) = self.undo.pop() else {
            return Ok(None);
        };
        let inverse = transaction.inverted();
        if let Err(error) = pres.apply(&inverse) {
            self.undo.push(transaction);
            return Err(error);
        }
        self.redo.push(transaction);
        Ok(Some(inverse))
    }

    /// Redoes the last undone transaction and returns it, or `None` if
    /// there is nothing to redo.
    pub fn redo(&mut self, pres: &mut Presentation) -> Result<Option<Transaction>, EditError> {
        let Some(transaction) = self.redo.pop() else {
            return Ok(None);
        };
        if let Err(error) = pres.apply(&transaction) {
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
