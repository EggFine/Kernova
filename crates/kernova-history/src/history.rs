use crate::{Origin, RequestId, RequestState};
use std::collections::VecDeque;

/// A change that can be undone: the transaction one edit made.
pub trait Undoable: Clone {
    /// What it changes, such as a document.
    type Content;
    /// Why it could not be applied.
    type Error;

    /// Whether it changes nothing.
    fn is_empty(&self) -> bool;

    /// Who made it.
    fn origin(&self) -> Origin;

    /// The change that undoes this one.
    fn inverted(&self) -> Self;

    /// Makes the change. If it does not fit the content, the content stays
    /// as it was.
    fn apply_to(&self, content: &mut Self::Content) -> Result<(), Self::Error>;

    /// Takes in `next`, the change made right after this one, so that both
    /// are undone at once.
    fn absorb(&mut self, next: Self);
}

/// Names a state of the content: each change leads to a new one, undoing
/// goes back to the one before it, and redoing returns to the one undone.
/// No two states of a history share a revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Revision(u64);

/// Undo and redo stacks of transactions.
#[derive(Clone, Debug)]
pub struct History<T> {
    undo: VecDeque<Entry<T>>,
    redo: Vec<Entry<T>>,
    limit: usize,
    revision: Revision,
    /// The last revision given out.
    last_revision: Revision,
}

/// A step to undo or redo, with the states it leads between.
#[derive(Clone, Debug)]
struct Entry<T> {
    change: T,
    request: Option<RequestId>,
    before: Revision,
    after: Revision,
}

impl<T> Default for History<T> {
    /// A history of 1000 steps.
    fn default() -> Self {
        History::new(1000)
    }
}

impl<T> History<T> {
    /// A history that keeps at most `limit` undoable transactions.
    pub fn new(limit: usize) -> Self {
        History {
            undo: VecDeque::new(),
            redo: Vec::new(),
            limit: limit.max(1),
            revision: Revision(0),
            last_revision: Revision(0),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The state the content is in. A window that keeps the revision it
    /// saved knows by comparing whether anything was changed since.
    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// Forgets every step, as when another file is opened in place of the
    /// content. The revision is a new one.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.revision = self.next_revision();
    }

    /// The request whose change [`History::undo`] would undo next, if it was
    /// made for one.
    pub fn undo_request(&self) -> Option<RequestId> {
        self.undo.back()?.request
    }

    /// Whether the changes made for `request` can be taken back.
    pub fn request_state(&self, request: RequestId) -> RequestState {
        let of_request = |entry: &&Entry<T>| entry.request == Some(request);
        let made = self.undo.iter().filter(of_request).count();
        let on_top = self.undo.iter().rev().take_while(of_request).count();
        if made == 0 {
            match self.redo.iter().any(|entry| of_request(&entry)) {
                true => RequestState::Undone,
                false => RequestState::Absent,
            }
        } else if made == on_top {
            RequestState::Ready
        } else {
            RequestState::Covered
        }
    }

    fn next_revision(&mut self) -> Revision {
        self.last_revision.0 += 1;
        self.last_revision
    }
}

impl<T: Undoable> History<T> {
    /// Records a transaction that was just made. Empty transactions are
    /// ignored; any other clears the redo stack.
    pub fn record(&mut self, transaction: T) {
        self.push(transaction, None);
    }

    /// Records a transaction as part of the previous one if both have the
    /// same origin, so that a burst of typing or a drag is undone in one
    /// step. The caller decides what counts as a burst. What was changed for
    /// a request stays a step of its own.
    pub fn record_merged(&mut self, transaction: T) {
        let joins = self.undo.back().is_some_and(|last| {
            last.request.is_none() && last.change.origin() == transaction.origin()
        });
        match joins {
            true => self.join(transaction),
            false => self.push(transaction, None),
        }
    }

    /// Records a transaction made for `request`. It joins the previous one
    /// if that was made for the same request, so the whole request is undone
    /// in one step; after a change that was not, it starts a new step.
    pub fn record_for(&mut self, request: RequestId, transaction: T) {
        match self.undo_request() == Some(request) {
            true => self.join(transaction),
            false => self.push(transaction, Some(request)),
        }
    }

    /// Makes the transaction part of the last step.
    fn join(&mut self, transaction: T) {
        if transaction.is_empty() {
            return;
        }
        self.redo.clear();
        self.revision = self.next_revision();
        if let Some(last) = self.undo.back_mut() {
            last.change.absorb(transaction);
            last.after = self.revision;
        }
    }

    fn push(&mut self, transaction: T, request: Option<RequestId>) {
        if transaction.is_empty() {
            return;
        }
        self.redo.clear();
        let before = self.revision;
        self.revision = self.next_revision();
        self.undo.push_back(Entry {
            change: transaction,
            request,
            before,
            after: self.revision,
        });
        if self.undo.len() > self.limit {
            self.undo.pop_front();
        }
    }

    /// Who made the change [`History::undo`] would undo next.
    pub fn undo_origin(&self) -> Option<Origin> {
        self.undo.back().map(|entry| entry.change.origin())
    }

    /// Undoes the last transaction and returns the transaction that was
    /// applied to do it, or `None` if there is nothing to undo.
    pub fn undo(&mut self, content: &mut T::Content) -> Result<Option<T>, T::Error> {
        let Some(entry) = self.undo.back() else {
            return Ok(None);
        };
        let inverse = entry.change.inverted();
        inverse.apply_to(content)?;
        if let Some(entry) = self.undo.pop_back() {
            self.revision = entry.before;
            self.redo.push(entry);
        }
        Ok(Some(inverse))
    }

    /// Redoes the last undone transaction and returns it, or `None` if there
    /// is nothing to redo.
    pub fn redo(&mut self, content: &mut T::Content) -> Result<Option<T>, T::Error> {
        let Some(entry) = self.redo.last() else {
            return Ok(None);
        };
        entry.change.apply_to(content)?;
        let change = entry.change.clone();
        if let Some(entry) = self.redo.pop() {
            self.revision = entry.after;
            self.undo.push_back(entry);
        }
        Ok(Some(change))
    }

    /// Undoes all that was changed for `request`, in one step, and returns
    /// the transaction that was applied to do it. Returns `None`, changing
    /// nothing, unless the request is [`RequestState::Ready`]. Redo brings
    /// the changes back.
    pub fn take_back(
        &mut self,
        request: RequestId,
        content: &mut T::Content,
    ) -> Result<Option<T>, T::Error> {
        // Changes for one request that follow one another are one step, so
        // a request that is ready is the last step, whole.
        match self.request_state(request) {
            RequestState::Ready => self.undo(content),
            _ => Ok(None),
        }
    }
}
