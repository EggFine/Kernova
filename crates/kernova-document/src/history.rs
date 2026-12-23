use crate::join::push_joined;
use crate::step::{Setting, Step};
use crate::tx::cell_of;
use crate::{
    BlockId, Document, EditError, Origin, Paragraph, ParagraphAttribute, Position, RareAttribute,
    RequestId, RowAttribute, RunAttribute, Stamp, TrackedKind, TrackedParagraphAttribute,
    TrackedRowAttribute, TrackedTextAttribute, Transaction,
};
use kernova_history::Undoable;
use std::collections::HashSet;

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

impl Transaction {
    /// Who it marks text, marks that end paragraphs or rows as taken out by.
    fn takes_out_as(&self) -> HashSet<Stamp> {
        let mut all = HashSet::new();
        for step in &self.steps {
            match step {
                Step::FormatText { stretches, .. } => {
                    let changes = stretches.iter().flat_map(|stretch| &stretch.changes);
                    all.extend(changes.filter_map(|change| match &change.new {
                        RunAttribute::Tracked(RareAttribute(TrackedTextAttribute::Deleted(
                            edit,
                        ))) => Some(edit.as_ref()?.by.clone()),
                        _ => None,
                    }));
                }
                Step::Set(Setting::Paragraph(_, change)) => {
                    if let ParagraphAttribute::Tracked(RareAttribute(
                        TrackedParagraphAttribute::Deleted(Some(edit)),
                    )) = &change.new
                    {
                        all.insert(edit.by.clone());
                    }
                }
                Step::Set(Setting::Row(_, _, change)) => {
                    if let RowAttribute::Tracked(RareAttribute(TrackedRowAttribute::Deleted(
                        Some(edit),
                    ))) = &change.new
                    {
                        all.insert(edit.by.clone());
                    }
                }
                _ => {}
            }
        }
        all
    }

    /// Whether it removes text or paragraphs.
    fn removes_any(&self) -> bool {
        self.steps.iter().any(|step| {
            matches!(
                step,
                Step::DeleteText { .. } | Step::DeleteBlocks { .. } | Step::Join { .. }
            )
        })
    }
}

impl Document {
    /// In how many places something that was taken out for a request, as a
    /// tracked change, is really gone, as whoever accepted that wanted. It
    /// stays gone if the request is [taken back](History::take_back), so say
    /// so. The document must be as the last change left it.
    pub fn accepted_of(&self, history: &History, request: RequestId) -> usize {
        let changes: Vec<(&Transaction, bool)> = history.changes_since(request).collect();
        let made = changes.iter().filter(|(_, is_for_it)| *is_for_it);
        let by: HashSet<Stamp> = made.flat_map(|(change, _)| change.takes_out_as()).collect();
        if by.is_empty() {
            return 0;
        }
        let mut count = 0;
        let mut after = self.clone();
        for (change, is_for_it) in changes.into_iter().rev() {
            let mut before = after.clone();
            if before.apply(&change.inverted()).is_err() {
                break;
            }
            if !is_for_it && change.removes_any() {
                count += before.gone_after(change, &after, &by);
            }
            after = before;
        }
        count
    }

    /// How many of the places taken out by some have less in them after a
    /// change.
    fn gone_after(&self, change: &Transaction, after: &Document, by: &HashSet<Stamp>) -> usize {
        // The length of what is from one position to another, with one for
        // each paragraph that ends on the way.
        let size = |doc: &Document, start: Position, end: Position| {
            let place = |id: BlockId| doc.place_of(id).unwrap_or(0);
            let blocks = doc.all_blocks().get(place(start.block)..place(end.block));
            let paragraphs = blocks.unwrap_or_default().iter();
            let lens = paragraphs.map(|block| block.as_paragraph().map_or(0, Paragraph::len) + 1);
            (lens.sum::<usize>() + end.offset).saturating_sub(start.offset)
        };
        let places = self.tracked_changes().into_iter();
        let places = places.filter(|place| {
            let is_out = matches!(place.kind, TrackedKind::Deleted | TrackedKind::MovedAway);
            is_out && by.contains(&place.by) && {
                let (start, end) = (place.range.start, place.range.end);
                let (now_start, now_end) = (
                    change.map_position(after, start),
                    change.map_position(after, end),
                );
                let cell = self.block(start.block).and_then(cell_of);
                cell.is_some() && after.block(start.block).is_none()
                    || size(after, now_start, now_end) < size(self, start, end)
            }
        });
        places.count()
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

    /// What was accepted of a request stays, and it is said in how many
    /// places.
    #[test]
    fn a_tracked_request_is_taken_back_but_for_what_was_accepted() {
        let mut builder = Document::builder();
        for line in ["First paragraph", "Second one", "Third one", "Fourth one"] {
            builder.push(Paragraph::with_text(line));
        }
        let mut doc = builder.build();
        let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
        let mut history = History::default();
        let request = RequestId::new();
        let assistant = Stamp::new("AI 助手", crate::Moment::new(90, 0));
        let (_, tx) = doc
            .edit_tracked(Origin::Ai, assistant, |tx| {
                // Across three paragraphs, within one, and something new.
                let from = Position::new(ids[0], 5);
                tx.delete(Range::new(from, Position::new(ids[2], 5)))?;
                let last = |offset| Position::new(ids[3], offset);
                tx.delete(Range::new(last(6), last(10)))?;
                tx.insert_text(last(0), "The ").map(drop)
            })
            .unwrap();
        history.record_for(request, tx);
        assert_eq!(doc.accepted_of(&history, request), 0);
        let end = doc.end();
        history.record(
            doc.edit(Origin::User, |tx| tx.insert_text(end, "!"))
                .unwrap()
                .1,
        );

        let changes = doc.tracked_changes();
        let kinds: Vec<TrackedKind> = changes.iter().map(|change| change.kind).collect();
        use TrackedKind::{Deleted, Inserted};
        assert_eq!(kinds, [Deleted, Inserted, Deleted]);
        let (_, tx) = doc.edit(Origin::User, |tx| tx.accept(&changes[0])).unwrap();
        history.record(tx);
        assert_eq!(doc.plain_text(), "First one\nThe Fourth one!");
        assert_eq!(doc.accepted_of(&history, request), 1);

        history.take_back(request, &mut doc).unwrap().unwrap();
        assert_eq!(doc.plain_text(), "First one\nFourth one!");
        assert!(!doc.has_tracked_changes());
        history.undo(&mut doc).unwrap();
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.accepted_of(&history, request), 0);
        // Rejecting is no accepting.
        let (_, tx) = doc.edit(Origin::User, |tx| tx.reject(&changes[0])).unwrap();
        history.record(tx);
        assert_eq!(doc.accepted_of(&history, request), 0);
    }

    #[test]
    fn rows_a_request_took_out_count_once_that_is_accepted() {
        let mut doc = Document::new();
        let mut history = History::default();
        let at = doc.start();
        let ((table, _), _) = doc
            .edit(Origin::User, |tx| {
                tx.insert_table(at, TableDef::new(3, 1, 100.0))
            })
            .unwrap();
        let rows: Vec<_> = doc
            .table(table)
            .unwrap()
            .rows
            .iter()
            .map(|row| row.id)
            .collect();
        let request = RequestId::new();
        let assistant = Stamp::new("AI 助手", crate::Moment::new(90, 0));
        let (_, tx) = doc
            .edit_tracked(Origin::Ai, assistant, |tx| {
                tx.remove_rows(table, &[rows[0], rows[2]])
            })
            .unwrap();
        history.record_for(request, tx);
        assert_eq!(doc.accepted_of(&history, request), 0);
        let changes = doc.tracked_changes();
        assert_eq!(changes.len(), 2);
        let (_, tx) = doc.edit(Origin::User, |tx| tx.accept(&changes[0])).unwrap();
        history.record(tx);
        assert_eq!(doc.accepted_of(&history, request), 1);
        history.take_back(request, &mut doc).unwrap().unwrap();
        let left = &doc.table(table).unwrap().rows;
        assert_eq!(left.iter().map(|row| row.id).collect::<Vec<_>>(), rows[1..]);
        assert!(!doc.has_tracked_changes());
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
