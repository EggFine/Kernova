use crate::step::push_joined;
use crate::{EditError, Origin, Transaction, Workbook};
use kernova_history::{Undoable, carry};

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
        for step in next.steps {
            push_joined(&mut self.steps, step);
        }
    }

    fn carry(&mut self, next: &Self) -> bool {
        carry(&mut self.steps, &next.steps)
    }

    fn apply_carried(mut self, workbook: &mut Workbook) -> Result<Self, EditError> {
        self.steps = workbook.apply_carried(self.steps)?;
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::LAST;
    use crate::testing::{Rng, is_sound, random_edit, random_workbook, seeds};
    use crate::{CellRef, Change, RequestId, RequestState, SourceFile};

    /// Whatever comes after it, a request is taken back or is not to be, and
    /// undo and redo lead through the same states all the same.
    #[test]
    fn requests_are_taken_back_under_later_edits() {
        let mut taken = 0;
        for seed in seeds(400) {
            let mut rng = Rng::new(seed);
            let mut book = random_workbook(&mut rng);
            let start = book.clone();
            let mut history = History::default();
            let request = RequestId::new();
            for turn in 0..=2 + rng.below(3) {
                let edit = random_edit(&mut book, &mut rng, "");
                match turn {
                    1 => history.record_for(request, edit),
                    _ => history.record(edit),
                };
            }
            if history.request_state(request) == RequestState::Ready {
                let made = history.take_back(request, &mut book);
                let made = made.unwrap_or_else(|error| panic!("seed {seed}: {error:?}"));
                taken += u32::from(made.is_some());
            }
            assert!(is_sound(&book), "seed {seed}");
            let last = book.clone();
            let mut states = vec![book.clone()];
            while history.undo(&mut book).unwrap().is_some() {
                states.push(book.clone());
            }
            assert!(book == start, "seed {seed}");
            while let Some(state) = states.pop() {
                assert!(book == state, "seed {seed}");
                history.redo(&mut book).unwrap();
            }
            assert!(book == last, "seed {seed}");
        }
        assert!(taken > 50, "{taken}");
    }

    /// The trail says of every place what the moves made say, but for the
    /// cells of a change taken back: those it does not call gone.
    #[test]
    fn the_trail_knows_where_everything_went() {
        for seed in seeds(400) {
            let mut rng = Rng::new(seed);
            let mut book = random_workbook(&mut rng);
            book.set_source(Some(SourceFile::new(Vec::new())));
            let start: Vec<_> = book.sheets().iter().map(|sheet| sheet.id()).collect();
            let mut history = History::default();
            let mut moves = Vec::new();
            let request = RequestId::new();
            for turn in 0..=2 + rng.below(4) {
                LAST.take();
                match rng.below(4) {
                    0 => drop(history.undo(&mut book).unwrap()),
                    1 => drop(history.redo(&mut book).unwrap()),
                    2 if history.request_state(request) == RequestState::Ready => {
                        history.take_back(request, &mut book).unwrap();
                    }
                    _ => {
                        let edit = random_edit(&mut book, &mut rng, "");
                        match turn {
                            0 => history.record_for(request, edit),
                            _ => history.record(edit),
                        };
                    }
                }
                moves.extend(LAST.take().moves);
            }
            let follow = |moves: &[Change], sheet, at| {
                let place = Some((sheet, at));
                moves.iter().fold(place, |place, change| {
                    place.and_then(|(sheet, at)| change.cell(sheet, at))
                })
            };
            assert!(book.trail().len() <= moves.len());
            for (row, col) in (0..14).flat_map(|row| (0..10).map(move |col| (row, col))) {
                for sheet in &start {
                    let at = CellRef::new(row, col);
                    let went = follow(&moves, *sheet, at);
                    let told = follow(book.trail(), *sheet, at);
                    assert!(
                        went.is_none() || went == told,
                        "seed {seed}: {at} went to {went:?}, not {told:?}: {moves:#?} {:#?}",
                        book.trail()
                    );
                }
            }
            while history.undo(&mut book).unwrap().is_some() {}
            assert!(book.trail().is_empty(), "seed {seed}: {:#?}", book.trail());
        }
    }
}
