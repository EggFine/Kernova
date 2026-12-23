use crate::join::push_joined;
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
        for step in next.steps {
            push_joined(&mut self.steps, step);
        }
        self.selection_after = next.selection_after;
    }

    fn carry(&mut self, next: &Self) -> bool {
        Transaction::carry(self, next)
    }

    fn apply_carried(mut self, doc: &mut Document) -> Result<Self, EditError> {
        doc.apply_steps(&self.steps)?;
        match doc.settle() {
            Ok(steps) => self.steps.extend(steps),
            Err(error) => {
                doc.rollback(&self.steps);
                return Err(error);
            }
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Rng, looks_right, random_document, random_edit, seeds};
    use crate::{
        Origin, Paragraph, Position, Range, RequestId, RequestState, StyleId, TableDef, TableId, Tx,
    };
    use std::collections::HashMap;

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

    /// Words of the assistant's under words of the person's.
    #[test]
    fn a_request_is_taken_back_and_what_was_typed_since_stays() {
        let mut builder = Document::builder();
        for line in ["First paragraph", "Second paragraph", "Third paragraph"] {
            builder.push(Paragraph::with_text(line));
        }
        let mut doc = builder.build();
        let mut history = History::default();
        let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
        let request = RequestId::new();
        let mut ask = |doc: &mut Document, f: &dyn Fn(&mut Tx<'_>) -> Result<(), EditError>| {
            let (_, tx) = doc.edit(Origin::Ai, |tx| f(tx)).unwrap();
            history.record_for(request, tx);
        };
        let second = Range::new(Position::new(ids[1], 0), Position::new(ids[1], 6));
        ask(&mut doc, &|tx| {
            let at = tx.delete(second)?;
            tx.insert_text(at, "Better").map(drop)
        });
        ask(&mut doc, &|tx| {
            let new = vec![Paragraph::with_text("Added")];
            tx.insert_paragraphs(Some(ids[1]), new).map(drop)
        });
        ask(&mut doc, &|tx| {
            tx.set_paragraph_style(ids[2], StyleId::heading(1))
        });

        // Typed in the same paragraph, in another, and Enter at its end.
        for (block, offset, text) in [(ids[1], 16, "!"), (ids[0], 0, ">"), (ids[2], 5, "ly")] {
            let at = Position::new(block, offset);
            let (_, tx) = doc
                .edit(Origin::User, |tx| tx.insert_text(at, text))
                .unwrap();
            history.record(tx);
        }
        let end = doc.end();
        history.record(doc.edit(Origin::User, |tx| tx.split_block(end)).unwrap().1);
        let before = doc.clone();
        assert_eq!(
            doc.plain_text(),
            ">First paragraph\nBetter paragraph!\nAdded\nThirdly paragraph\n"
        );
        assert_eq!(history.request_state(request), RequestState::Ready);
        history.take_back(request, &mut doc).unwrap().unwrap();
        assert_eq!(
            doc.plain_text(),
            ">First paragraph\nSecond paragraph!\nThirdly paragraph\n"
        );
        assert_eq!(doc.paragraph(ids[2]).unwrap().style, StyleId::NORMAL);
        assert_eq!(history.request_state(request), RequestState::Undone);
        history.undo(&mut doc).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn what_was_typed_into_a_request_keeps_it_from_being_taken_back() {
        let mut doc = Document::new();
        let mut history = History::default();
        let request = RequestId::new();
        let start = doc.start().block;
        let new = vec![Paragraph::with_text("Added")];
        let (_, tx) = doc
            .edit(Origin::Ai, |tx| tx.insert_paragraphs(Some(start), new))
            .unwrap();
        history.record_for(request, tx);
        // Made bold, the paragraph can still go.
        let added = doc.end().block;
        let all = Range::new(Position::new(added, 0), Position::new(added, 5));
        let (_, tx) = doc
            .edit(Origin::User, |tx| {
                tx.format_text(all, |props| props.bold = Some(true))
            })
            .unwrap();
        history.record(tx);
        assert_eq!(history.request_state(request), RequestState::Ready);
        let end = doc.end();
        let (_, tx) = doc
            .edit(Origin::User, |tx| tx.insert_text(end, " mine"))
            .unwrap();
        history.record(tx);
        assert_eq!(history.request_state(request), RequestState::Covered);
        let before = doc.clone();
        assert_eq!(history.take_back(request, &mut doc), Ok(None));
        assert_eq!(doc, before);
    }

    #[test]
    fn a_request_is_taken_back_though_nothing_else_is_left() {
        let mut doc = Document::new();
        let mut history = History::default();
        let request = RequestId::new();
        let first = doc.start().block;
        let new = vec![Paragraph::with_text("Added")];
        let (_, tx) = doc
            .edit(Origin::Ai, |tx| tx.insert_paragraphs(Some(first), new))
            .unwrap();
        history.record_for(request, tx);
        let (_, tx) = doc.edit(Origin::User, |tx| tx.remove_block(first)).unwrap();
        history.record(tx);
        let before = doc.clone();
        assert!(history.take_back(request, &mut doc).unwrap().is_some());
        assert_eq!((doc.blocks().len(), doc.plain_text().as_str()), (1, ""));
        history.undo(&mut doc).unwrap();
        assert_eq!(doc, before);
    }

    /// A document with a table of two rows and two columns.
    fn table() -> (Document, TableId) {
        let mut doc = Document::new();
        let start = doc.start();
        let grid = TableDef::new(2, 2, 400.0);
        let added = doc.edit(Origin::User, |tx| tx.insert_table(start, grid));
        let id = added.unwrap().0.0;
        (doc, id)
    }

    /// The new row is another one than the one that went.
    #[test]
    fn a_row_comes_back_beside_one_added_since() {
        let (mut doc, id) = table();
        let (mut history, request) = (History::default(), RequestId::new());
        let rows = |doc: &Document| -> Vec<_> {
            let rows = doc.table(id).unwrap().rows.iter();
            rows.map(|row| row.id).collect()
        };
        let old = rows(&doc);
        let removed = doc.edit(Origin::Ai, |tx| tx.remove_rows(id, &old[1..]));
        history.record_for(request, removed.unwrap().1);
        let added = doc.edit(Origin::User, |tx| tx.insert_rows(id, 1, 1));
        let (new, added) = added.unwrap();
        history.record(added);
        assert_eq!(history.request_state(request), RequestState::Ready);
        assert!(history.take_back(request, &mut doc).unwrap().is_some());
        let all = rows(&doc);
        assert_eq!((all.len(), all[0]), (3, old[0]));
        assert!(all.contains(&old[1]) && all.contains(&new[0]));
    }

    #[test]
    fn a_table_goes_with_its_last_columns() {
        let (mut doc, id) = table();
        let (mut history, request) = (History::default(), RequestId::new());
        let columns = doc.table(id).unwrap().columns.iter();
        let old: Vec<_> = columns.map(|column| column.id).collect();
        let added = doc.edit(Origin::Ai, |tx| tx.insert_columns(id, 2, 1));
        history.record_for(request, added.unwrap().1);
        let removed = doc.edit(Origin::User, |tx| tx.remove_columns(id, &old));
        history.record(removed.unwrap().1);
        let before = doc.clone();
        assert!(history.take_back(request, &mut doc).unwrap().is_some());
        assert!(doc.tables().is_empty());
        assert!(doc.paragraphs().all(|(_, one)| one.cell.is_none()));
        history.undo(&mut doc).unwrap();
        assert_eq!(doc, before);
    }

    /// Whether every table and style is as it must be, which is so if there
    /// is nothing to settle.
    fn is_settled(doc: &Document) -> bool {
        doc.clone().settle().unwrap().is_empty()
    }

    #[test]
    fn a_thousand_random_edits_follow_the_snapshots() {
        let (mut taken_back, mut covered, mut known) = (0, 0, 0);
        for seed in seeds(10) {
            let mut rng = Rng::new(seed);
            let mut doc = random_document(&mut rng);
            let mut history = History::default();
            let mut request = RequestId::new();
            // The document in each state the history names.
            let mut states = HashMap::from([(history.revision(), doc.clone())]);
            for step in 0..1000 {
                let context = || format!("seed {seed}, step {step}");
                match rng.below(20) {
                    0..=11 => {
                        let edit = random_edit(&mut doc, &mut rng);
                        match rng.below(3) {
                            0 => history.record(edit),
                            1 => history.record_merged(edit),
                            _ => history.record_for(request, edit),
                        }
                    }
                    12..=14 => {
                        let undone = history.undo(&mut doc);
                        undone.unwrap_or_else(|error| panic!("{}: {error}", context()));
                    }
                    15..=17 => {
                        let redone = history.redo(&mut doc);
                        redone.unwrap_or_else(|error| panic!("{}: {error}", context()));
                    }
                    _ => {
                        let state = history.request_state(request);
                        let taken = history.take_back(request, &mut doc);
                        let taken = taken.unwrap_or_else(|error| panic!("{}: {error}", context()));
                        assert_eq!(taken.is_some(), state == RequestState::Ready);
                        taken_back += usize::from(taken.is_some());
                        covered += usize::from(state == RequestState::Covered);
                        request = RequestId::new();
                    }
                }
                match states.get(&history.revision()) {
                    Some(state) => {
                        assert!(doc == *state, "{}", context());
                        known += 1;
                    }
                    None => drop(states.insert(history.revision(), doc.clone())),
                }
                assert!(is_settled(&doc) && looks_right(&doc), "{}", context());
            }
        }
        assert!(
            taken_back > 200 && covered > 10 && known > 2000,
            "{taken_back} {covered} {known}"
        );
    }
}
