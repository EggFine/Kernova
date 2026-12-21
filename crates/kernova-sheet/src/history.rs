use crate::{EditError, Transaction, Workbook};
use kernova_document::Origin;

/// Undo and redo stacks of a workbook's transactions.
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
    pub fn undo(&mut self, workbook: &mut Workbook) -> Result<Option<Transaction>, EditError> {
        let Some(transaction) = self.undo.pop() else {
            return Ok(None);
        };
        let inverse = transaction.inverted();
        if let Err(error) = workbook.apply(&inverse) {
            self.undo.push(transaction);
            return Err(error);
        }
        self.redo.push(transaction);
        Ok(Some(inverse))
    }

    /// Redoes the last undone transaction and returns it, or `None` if
    /// there is nothing to redo.
    pub fn redo(&mut self, workbook: &mut Workbook) -> Result<Option<Transaction>, EditError> {
        let Some(transaction) = self.redo.pop() else {
            return Ok(None);
        };
        if let Err(error) = workbook.apply(&transaction) {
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
