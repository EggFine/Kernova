use crate::{EditError, Origin, Presentation, Transaction};
use kernova_history::Undoable;

/// Undo and redo stacks of a presentation's transactions.
pub type History = kernova_history::History<Transaction>;

impl Undoable for Transaction {
    type Content = Presentation;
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

    fn apply_to(&self, pres: &mut Presentation) -> Result<(), EditError> {
        pres.apply(self)
    }

    fn absorb(&mut self, next: Self) {
        self.steps.extend(next.steps);
    }
}
