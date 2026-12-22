use crate::{EditError, Origin, Transaction, Workbook};
use kernova_history::Undoable;

/// Undo and redo stacks of a workbook's transactions.
pub type History = kernova_history::History<Transaction>;

impl Undoable for Transaction {
    type Content = Workbook;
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

    fn apply_to(&self, workbook: &mut Workbook) -> Result<(), EditError> {
        workbook.apply(self)
    }

    fn absorb(&mut self, next: Self) {
        self.steps.extend(next.steps);
    }
}
