use crate::{Origin, RequestId, RequestState};
use std::cell::{RefCell, RefMut};
use std::collections::VecDeque;
use std::collections::hash_map::{Entry, HashMap};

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
    /// are undone at once. What `next` undoes of this one can be left out of
    /// both.
    fn absorb(&mut self, next: Self);

    /// Turns this change, which has not been made, into the one that does
    /// the same after `next`, another change to the same content. Where both
    /// set the same thing, what `next` set stays.
    ///
    /// Gives `false` if this change would destroy something that `next`
    /// added, or if there is no telling. What it is then does not matter.
    fn carry(&mut self, next: &Self) -> bool {
        let _ = next;
        false
    }

    /// Makes a change that was carried past others, along with what it takes
    /// for the content to hold together after it, and gives all that was
    /// changed. If it does not fit, the content stays as it was.
    fn apply_carried(self, content: &mut Self::Content) -> Result<Self, Self::Error> {
        self.apply_to(content)?;
        Ok(self)
    }
}

/// Names a state of the content: each change leads to a new one, undoing
/// goes back to the one before it, and redoing returns to the one undone.
/// Two states of a history that differ never share a revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Revision(u64);

/// Undo and redo stacks of transactions.
#[derive(Clone, Debug)]
pub struct History<T> {
    undo: VecDeque<Step<T>>,
    redo: Vec<Step<T>>,
    limit: usize,
    revision: Revision,
    /// The last revision given out.
    last_revision: Revision,
    /// Whether the last step came to nothing and is gone, so that the next
    /// change must not join the one before it.
    burst_is_over: bool,
    /// How to take back the requests that were asked about, kept up to date
    /// as changes are recorded.
    ways_back: RefCell<HashMap<RequestId, WayBack<T>>>,
}

/// A step to undo or redo, with the states it leads between.
#[derive(Clone, Debug)]
struct Step<T> {
    change: T,
    purpose: Purpose,
    before: Revision,
    after: Revision,
}

/// What a step was made for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Purpose {
    /// For itself, as when someone types.
    Edit,
    /// For a request.
    Request(RequestId),
    /// To take back what was changed for a request.
    TakeBack(RequestId),
}

/// How to take back what was changed for a request, as the content is now.
#[derive(Clone, Debug)]
enum WayBack<T> {
    /// By making this change.
    Open(T),
    /// Later changes would be lost with it, or left nothing of it.
    Lost,
    /// It is taken back.
    Taken,
}

impl<T: Undoable> WayBack<T> {
    /// The way back for `request` after a further change.
    fn after(way: Option<Self>, change: &T, purpose: Purpose, request: RequestId) -> Option<Self> {
        if purpose == Purpose::TakeBack(request) {
            return Some(WayBack::Taken);
        }
        if purpose != Purpose::Request(request) {
            return way.map(|way| match way {
                WayBack::Open(mut back) => match back.carry(change) && !back.is_empty() {
                    true => WayBack::Open(back),
                    false => WayBack::Lost,
                },
                other => other,
            });
        }
        let mut back = change.inverted();
        Some(match way {
            None | Some(WayBack::Taken) => WayBack::Open(back),
            Some(WayBack::Lost) => WayBack::Lost,
            Some(WayBack::Open(earlier)) => {
                back.absorb(earlier);
                WayBack::Open(back)
            }
        })
    }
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
            burst_is_over: false,
            ways_back: RefCell::default(),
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
        self.ways_back.get_mut().clear();
        self.revision = self.next_revision();
    }

    /// The request whose change [`History::undo`] would undo next, if it was
    /// made for one.
    pub fn undo_request(&self) -> Option<RequestId> {
        match self.undo.back()?.purpose {
            Purpose::Request(request) => Some(request),
            _ => None,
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
        self.push(transaction, Purpose::Edit);
    }

    /// Records a transaction as part of the previous one if both have the
    /// same origin, so that a burst of typing or a drag is undone in one
    /// step. The caller decides what counts as a burst. What was changed for
    /// a request stays a step of its own.
    pub fn record_merged(&mut self, transaction: T) {
        let joins = self.undo.back().is_some_and(|last| {
            last.purpose == Purpose::Edit && last.change.origin() == transaction.origin()
        });
        match joins && !self.burst_is_over {
            true => self.join(transaction),
            false => self.push(transaction, Purpose::Edit),
        }
    }

    /// Records a transaction made for `request`. It joins the previous one
    /// if that was made for the same request, so the whole request is undone
    /// in one step; after a change that was not, it starts a new step.
    pub fn record_for(&mut self, request: RequestId, transaction: T) {
        match self.undo_request() == Some(request) {
            true => self.join(transaction),
            false => self.push(transaction, Purpose::Request(request)),
        }
    }

    /// Makes the transaction part of the last step. If that comes to nothing,
    /// as when a letter is typed and deleted again, the step is gone.
    fn join(&mut self, transaction: T) {
        let Some(last) = self.undo.back() else {
            return;
        };
        if transaction.is_empty() {
            return;
        }
        self.follow(&transaction, last.purpose);
        self.redo.clear();
        self.revision = self.next_revision();
        if let Some(last) = self.undo.back_mut() {
            last.change.absorb(transaction);
            last.after = self.revision;
        }
        if let Some(nothing) = self.undo.pop_back_if(|last| last.change.is_empty()) {
            self.revision = nothing.before;
            self.burst_is_over = true;
            self.ways_back.get_mut().clear();
        }
    }

    fn push(&mut self, transaction: T, purpose: Purpose) {
        if transaction.is_empty() {
            return;
        }
        self.follow(&transaction, purpose);
        let after = self.next_revision();
        self.push_to(transaction, purpose, after);
    }

    /// Adds a step that led to the state `after`.
    fn push_to(&mut self, change: T, purpose: Purpose, after: Revision) {
        self.redo.clear();
        self.burst_is_over = false;
        self.undo.push_back(Step {
            change,
            purpose,
            before: self.revision,
            after,
        });
        self.revision = after;
        if self.undo.len() > self.limit {
            self.drop_oldest();
        }
    }

    /// Forgets the first step. If it was made for a request, the rest of the
    /// request can no longer be taken back whole, so it no longer counts as
    /// one.
    fn drop_oldest(&mut self) {
        let Some(oldest) = self.undo.pop_front() else {
            return;
        };
        let (Purpose::Request(request) | Purpose::TakeBack(request)) = oldest.purpose else {
            return;
        };
        self.ways_back.get_mut().remove(&request);
        for entry in &mut self.undo {
            if entry.purpose == Purpose::Request(request) {
                entry.purpose = Purpose::Edit;
            }
        }
    }

    /// Takes a change that is being recorded into account in the ways back.
    fn follow(&self, change: &T, purpose: Purpose) {
        for (request, way) in self.ways_back.borrow_mut().iter_mut() {
            let before = std::mem::replace(way, WayBack::Lost);
            if let Some(after) = WayBack::after(Some(before), change, purpose, *request) {
                *way = after;
            }
        }
    }

    /// The steps to undo, but for changes for a request that were taken back
    /// right after they were made: it is as if they had never been. Gives
    /// the requests of those, too.
    fn standing(&self) -> (Vec<&Step<T>>, Vec<RequestId>) {
        let (mut standing, mut taken) = (Vec::<&Step<T>>::new(), Vec::new());
        for entry in &self.undo {
            let Purpose::TakeBack(request) = entry.purpose else {
                standing.push(entry);
                continue;
            };
            let made = |entry: &&&Step<T>| entry.purpose == Purpose::Request(request);
            let is_last = standing.last().is_some_and(|last| made(&last));
            if is_last && standing.iter().filter(made).count() == 1 {
                standing.pop();
                taken.push(request);
            } else {
                standing.push(entry);
            }
        }
        (standing, taken)
    }

    /// Works out the way back for `request` if it is not known. Gives `None`
    /// if there is nothing to take back.
    fn find_way_back(&self, request: RequestId) -> Option<RefMut<'_, WayBack<T>>> {
        let mut ways = self.ways_back.borrow_mut();
        if let Entry::Vacant(unknown) = ways.entry(request) {
            let (standing, taken) = self.standing();
            let start = taken.contains(&request).then_some(WayBack::Taken);
            let way = standing.into_iter().fold(start, |way, entry| {
                WayBack::after(way, &entry.change, entry.purpose, request)
            });
            unknown.insert(way?);
        }
        RefMut::filter_map(ways, |ways| ways.get_mut(&request)).ok()
    }

    /// Whether the changes made for `request` can be taken back.
    pub fn request_state(&self, request: RequestId) -> RequestState {
        match self.find_way_back(request).as_deref() {
            Some(WayBack::Open(_)) => RequestState::Ready,
            Some(WayBack::Lost) => RequestState::Covered,
            Some(WayBack::Taken) => RequestState::Undone,
            None => {
                let mut undone = self.redo.iter().map(|entry| entry.purpose);
                match undone.any(|purpose| purpose == Purpose::Request(request)) {
                    true => RequestState::Undone,
                    false => RequestState::Absent,
                }
            }
        }
    }

    /// What was changed from the first change made for `request` on, and
    /// whether each was made for it. Empty if none was, or if it is undone.
    pub fn changes_since(&self, request: RequestId) -> impl Iterator<Item = (&T, bool)> {
        let made = move |entry: &Step<T>| entry.purpose == Purpose::Request(request);
        let steps = self.undo.iter().skip_while(move |entry| !made(entry));
        steps.map(move |entry| (&entry.change, made(entry)))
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
        self.ways_back.get_mut().clear();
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
        self.ways_back.get_mut().clear();
        Ok(Some(change))
    }

    /// Undoes all that was changed for `request` and leaves what was changed
    /// since, and returns the transaction that was applied to do it. Returns
    /// `None`, changing nothing, unless the request is
    /// [`RequestState::Ready`].
    ///
    /// This is a step like any other: undoing it brings the changes back.
    pub fn take_back(
        &mut self,
        request: RequestId,
        content: &mut T::Content,
    ) -> Result<Option<T>, T::Error> {
        let back = match self.find_way_back(request).as_deref() {
            Some(WayBack::Open(back)) => back.clone(),
            _ => return Ok(None),
        };
        // Right after the request, the content is as it was before it.
        let (standing, _) = self.standing();
        let made = |entry: &&&Step<T>| entry.purpose == Purpose::Request(request);
        let last = standing.last().filter(made);
        let before = last.filter(|_| standing.iter().filter(made).count() == 1);
        let before = before.map(|entry| entry.before);

        let change = back.apply_carried(content)?;
        let after = before.unwrap_or_else(|| self.next_revision());
        self.push_to(change.clone(), Purpose::TakeBack(request), after);
        self.ways_back.get_mut().clear();
        Ok(Some(change))
    }
}
