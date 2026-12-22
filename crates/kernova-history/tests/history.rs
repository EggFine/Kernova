//! The history over a toy document: a string, changed by replacing a part
//! of it.

use kernova_history::{History, Origin, RequestId, RequestState, Revision, Undoable};

#[derive(Clone, Debug, PartialEq)]
struct Edit {
    origin: Origin,
    /// Each part replaced: where, what was there and what is there now.
    parts: Vec<(usize, String, String)>,
}

#[derive(Debug, PartialEq)]
struct Mismatch;

impl Edit {
    fn new(origin: Origin, at: usize, old: &str, new: &str) -> Self {
        let parts = match old == new {
            true => Vec::new(),
            false => vec![(at, old.to_owned(), new.to_owned())],
        };
        Edit { origin, parts }
    }
}

impl Undoable for Edit {
    type Content = String;
    type Error = Mismatch;

    fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    fn origin(&self) -> Origin {
        self.origin
    }

    fn inverted(&self) -> Self {
        let parts = self.parts.iter().rev();
        Edit {
            origin: self.origin,
            parts: parts
                .map(|(at, old, new)| (*at, new.clone(), old.clone()))
                .collect(),
        }
    }

    fn apply_to(&self, content: &mut String) -> Result<(), Mismatch> {
        let mut changed = content.clone();
        for (at, old, new) in &self.parts {
            if !changed.get(*at..).is_some_and(|rest| rest.starts_with(old)) {
                return Err(Mismatch);
            }
            changed.replace_range(*at..at + old.len(), new);
        }
        *content = changed;
        Ok(())
    }

    fn absorb(&mut self, next: Self) {
        for part in next.parts {
            let (at, old, new) = &part;
            let undone = (*at, new.clone(), old.clone());
            match self.parts.last() == Some(&undone) {
                true => drop(self.parts.pop()),
                false => self.parts.push(part),
            }
        }
    }

    /// Only past parts that stand clear of its own.
    fn carry(&mut self, next: &Self) -> bool {
        let mut others = next.parts.clone();
        for (at, old, new) in &mut self.parts {
            for (other, other_old, other_new) in &mut others {
                if *at + old.len() <= *other {
                    *other = *other + new.len() - old.len();
                } else if *other + other_old.len() <= *at {
                    *at = *at + other_new.len() - other_old.len();
                } else {
                    return false;
                }
            }
        }
        true
    }
}

/// Appends `text` and returns the edit that did.
fn append(content: &mut String, origin: Origin, text: &str) -> Edit {
    let edit = Edit::new(origin, content.len(), "", text);
    edit.apply_to(content).unwrap();
    edit
}

#[test]
fn a_burst_is_undone_at_once() {
    let (mut content, mut history) = (String::new(), History::default());
    for letter in ["a", "b", "c"] {
        history.record_merged(append(&mut content, Origin::User, letter));
    }
    assert_eq!(content, "abc");
    history.undo(&mut content).unwrap();
    assert_eq!(content, "");
    assert!(!history.can_undo());
    assert!(history.can_redo());
}

#[test]
fn a_burst_joins_only_changes_of_the_same_origin() {
    let (mut content, mut history) = (String::new(), History::default());
    history.record_merged(append(&mut content, Origin::Mcp, "a"));
    history.record_merged(append(&mut content, Origin::User, "b"));
    assert_eq!(history.undo_origin(), Some(Origin::User));
    history.undo(&mut content).unwrap();
    assert_eq!(content, "a");
    assert_eq!(history.undo_origin(), Some(Origin::Mcp));
}

#[test]
fn a_new_change_clears_redo_and_an_empty_one_does_not() {
    let (mut content, mut history) = (String::new(), History::default());
    history.record(append(&mut content, Origin::User, "a"));
    history.undo(&mut content).unwrap();
    let revision = history.revision();
    let empty = Edit::new(Origin::User, 0, "", "");
    history.record(empty.clone());
    history.record_merged(empty.clone());
    history.record_for(RequestId::new(), empty);
    assert!(history.can_redo());
    assert_eq!(history.revision(), revision);
    history.record(append(&mut content, Origin::User, "b"));
    assert!(!history.can_redo());
    assert_eq!(history.redo(&mut content), Ok(None));
}

#[test]
fn the_limit_drops_the_oldest() {
    let (mut content, mut history) = (String::new(), History::new(2));
    for letter in ["a", "b", "c"] {
        history.record(append(&mut content, Origin::User, letter));
    }
    history.undo(&mut content).unwrap();
    history.undo(&mut content).unwrap();
    assert_eq!(history.undo(&mut content), Ok(None));
    assert_eq!(content, "a");
}

#[test]
fn a_change_that_does_not_fit_stays_to_be_undone() {
    let (mut content, mut history) = (String::new(), History::default());
    history.record(append(&mut content, Origin::User, "a"));
    let revision = history.revision();
    content = "z".into();
    assert_eq!(history.undo(&mut content), Err(Mismatch));
    assert!(history.can_undo());
    assert!(!history.can_redo());
    assert_eq!((content.as_str(), history.revision()), ("z", revision));

    content = "a".into();
    history.undo(&mut content).unwrap();
    let replace = Edit::new(Origin::User, 0, "", "b");
    replace.apply_to(&mut content).unwrap();
    history.record(replace);
    let replace = Edit::new(Origin::User, 0, "b", "c");
    replace.apply_to(&mut content).unwrap();
    history.record(replace);
    history.undo(&mut content).unwrap();
    content = "z".into();
    assert_eq!(history.redo(&mut content), Err(Mismatch));
    assert!(history.can_redo());
    assert_eq!(content, "z");
}

#[test]
fn a_request_is_one_step() {
    let (mut content, mut history) = (String::from("-"), History::default());
    let request = RequestId::new();
    assert_eq!(history.request_state(request), RequestState::Absent);
    for word in ["one ", "two ", "three "] {
        history.record_for(request, append(&mut content, Origin::Ai, word));
    }
    assert_eq!(history.undo_request(), Some(request));
    assert_eq!(history.request_state(request), RequestState::Ready);

    history.undo(&mut content).unwrap();
    assert_eq!(content, "-");
    assert_eq!(history.request_state(request), RequestState::Undone);
    assert_eq!(history.take_back(request, &mut content), Ok(None));

    history.redo(&mut content).unwrap();
    assert_eq!(content, "-one two three ");
    assert_eq!(history.request_state(request), RequestState::Ready);
    assert!(history.take_back(request, &mut content).unwrap().is_some());
    assert_eq!(content, "-");
    assert_eq!(history.request_state(request), RequestState::Undone);

    // Taking it back is a step as well.
    history.undo(&mut content).unwrap();
    assert_eq!(content, "-one two three ");
    assert_eq!(history.request_state(request), RequestState::Ready);
    history.redo(&mut content).unwrap();
    assert_eq!(content, "-");
    assert_eq!(history.request_state(request), RequestState::Undone);
}

#[test]
fn a_request_is_taken_back_from_under_what_was_typed_since() {
    let (mut content, mut history) = (String::from("-"), History::default());
    let request = RequestId::new();
    history.record_for(request, append(&mut content, Origin::Ai, "A"));
    let typed = Edit::new(Origin::User, 0, "", "u");
    typed.apply_to(&mut content).unwrap();
    history.record_merged(typed);
    history.record_for(request, append(&mut content, Origin::Ai, "B"));
    history.record_merged(append(&mut content, Origin::User, "v"));
    assert_eq!(content, "u-ABv");
    assert_eq!(history.request_state(request), RequestState::Ready);

    history.take_back(request, &mut content).unwrap();
    assert_eq!(content, "u-v");
    assert_eq!(history.request_state(request), RequestState::Undone);
    assert_eq!(history.take_back(request, &mut content), Ok(None));
    // A step of its own, which nothing joins.
    history.record_merged(append(&mut content, Origin::Ai, "C"));
    history.undo(&mut content).unwrap();
    assert_eq!(content, "u-v");
    for expected in ["u-ABv", "u-AB", "u-A", "-A", "-"] {
        history.undo(&mut content).unwrap();
        assert_eq!(content, expected);
    }
    assert!(!history.can_undo());
    while history.redo(&mut content).unwrap().is_some() {}
    assert_eq!(content, "u-vC");

    // The request goes on after it was taken back.
    history.record_for(request, append(&mut content, Origin::Ai, "D"));
    assert_eq!(history.request_state(request), RequestState::Ready);
    history.take_back(request, &mut content).unwrap();
    assert_eq!(content, "u-vC");
}

#[test]
fn a_request_built_upon_stays() {
    let (mut content, mut history) = (String::new(), History::default());
    let request = RequestId::new();
    history.record_for(request, append(&mut content, Origin::Ai, "word"));
    // Typed inside of what the request wrote.
    let typed = Edit::new(Origin::User, 2, "", "-");
    typed.apply_to(&mut content).unwrap();
    history.record(typed);
    assert_eq!(history.request_state(request), RequestState::Covered);
    assert_eq!(history.take_back(request, &mut content), Ok(None));
    assert_eq!(content, "wo-rd");
    history.undo(&mut content).unwrap();
    assert_eq!(history.request_state(request), RequestState::Ready);
}

#[test]
fn a_burst_that_comes_to_nothing_is_no_step() {
    let (mut content, mut history) = (String::new(), History::default());
    history.record(append(&mut content, Origin::User, "a"));
    let saved = history.revision();
    let erase = |content: &mut String, letter: &str| {
        let edit = Edit::new(Origin::User, content.len() - 1, letter, "");
        edit.apply_to(content).unwrap();
        edit
    };
    history.record(append(&mut content, Origin::User, "b"));
    history.record_merged(erase(&mut content, "b"));
    assert_eq!((content.as_str(), history.revision()), ("a", saved));
    // What follows does not join the step before it.
    history.record_merged(append(&mut content, Origin::User, "c"));
    history.record_merged(append(&mut content, Origin::User, "d"));
    history.undo(&mut content).unwrap();
    assert_eq!((content.as_str(), history.revision()), ("a", saved));
    history.undo(&mut content).unwrap();
    assert!(!history.can_undo());
}

#[test]
fn typing_during_a_request_stays_out_of_it() {
    let (mut content, mut history) = (String::new(), History::default());
    let request = RequestId::new();
    history.record_for(request, append(&mut content, Origin::Ai, "A"));
    history.record_merged(append(&mut content, Origin::User, "u"));
    history.record_for(request, append(&mut content, Origin::Ai, "B"));
    assert_eq!(content, "AuB");

    // Undone step by step, each by itself.
    history.undo(&mut content).unwrap();
    assert_eq!(content, "Au");
    history.undo(&mut content).unwrap();
    assert_eq!(history.request_state(request), RequestState::Ready);
    history.take_back(request, &mut content).unwrap();
    assert_eq!(content, "");
    assert_eq!(history.request_state(request), RequestState::Undone);
}

#[test]
fn nothing_joins_the_change_of_another_request() {
    let (mut content, mut history) = (String::new(), History::default());
    let (first, second) = (RequestId::new(), RequestId::new());
    assert_ne!(first, second);
    history.record_for(first, append(&mut content, Origin::Ai, "1"));
    history.record_for(second, append(&mut content, Origin::Ai, "2"));
    // Not even a burst of the same origin.
    history.record_merged(append(&mut content, Origin::Ai, "3"));
    assert_eq!(history.undo_request(), None);
    history.undo(&mut content).unwrap();
    assert_eq!(content, "12");
    assert_eq!(history.request_state(second), RequestState::Ready);
    history.take_back(second, &mut content).unwrap();
    assert_eq!(content, "1");
    assert_eq!(history.request_state(first), RequestState::Ready);
    history.take_back(first, &mut content).unwrap();
    assert_eq!(content, "");
    history.undo(&mut content).unwrap();
    history.undo(&mut content).unwrap();
    assert_eq!(content, "12");
}

#[test]
fn a_request_too_long_ago_is_absent() {
    let (mut content, mut history) = (String::new(), History::new(2));
    let request = RequestId::new();
    history.record_for(request, append(&mut content, Origin::Ai, "A"));
    for letter in ["b", "c"] {
        history.record(append(&mut content, Origin::User, letter));
    }
    assert_eq!(history.request_state(request), RequestState::Absent);
}

#[test]
fn the_revision_tells_whether_the_content_is_as_saved() {
    let (mut content, mut history) = (String::new(), History::default());
    let opened = history.revision();
    history.record(append(&mut content, Origin::User, "a"));
    let saved = history.revision();
    assert_ne!(saved, opened);
    // Joined to the last step, it is still a state of its own.
    history.record_merged(append(&mut content, Origin::User, "b"));
    assert_ne!(history.revision(), saved);
    history.undo(&mut content).unwrap();
    assert_eq!(history.revision(), opened);
    // The same text typed again is not the state that was saved.
    history.record(append(&mut content, Origin::User, "a"));
    assert_ne!(history.revision(), saved);
    history.clear();
    assert_ne!(history.revision(), opened);
    assert!(!history.can_undo());
}

/// Numbers that look random but are the same every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// What a step was made for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum For {
    Itself,
    Request(RequestId),
    TakingBack(RequestId),
}

/// The history as it should be, told by keeping every state whole.
#[derive(Default)]
struct Expected {
    /// The states before each step, with who and what each step was for.
    undo: Vec<(State, Origin, For)>,
    redo: Vec<(State, Origin, For)>,
    /// Whether the last step came to nothing.
    burst_is_over: bool,
}

type State = (String, Revision);

impl Expected {
    fn push(&mut self, limit: usize, step: (State, Origin, For)) {
        self.undo.push(step);
        if self.undo.len() <= limit {
            return;
        }
        if let (_, _, For::Request(request) | For::TakingBack(request)) = self.undo.remove(0) {
            for (_, _, purpose) in &mut self.undo {
                if *purpose == For::Request(request) {
                    *purpose = For::Itself;
                }
            }
        }
    }

    /// The states a request may be in.
    fn states_of(&self, request: RequestId) -> &'static [RequestState] {
        let made = |step: &&(State, Origin, For)| step.2 == For::Request(request);
        let taken = |step: &(State, Origin, For)| step.2 == For::TakingBack(request);
        let since = self
            .undo
            .iter()
            .rposition(taken)
            .map_or(0, |index| index + 1);
        match self.undo[since..].iter().filter(made).count() {
            0 if since > 0 || self.redo.iter().any(|step| made(&step)) => &[RequestState::Undone],
            0 => &[RequestState::Absent],
            1 if self.undo.last().is_some_and(|step| made(&step)) => &[RequestState::Ready],
            _ => &[RequestState::Ready, RequestState::Covered],
        }
    }
}

#[test]
fn thousands_of_random_steps_follow_the_snapshots() {
    const LIMIT: usize = 40;
    let mut taken_from_under = 0;
    for seed in 1..=20u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let (mut content, mut history) = (String::from("start"), History::new(LIMIT));
        let mut expected = Expected::default();
        let requests: Vec<RequestId> = (0..3).map(|_| RequestId::new()).collect();
        let mut current = requests[0];
        for _ in 0..2000 {
            let before: State = (content.clone(), history.revision());
            match rng.below(10) {
                0..=5 => {
                    let at = rng.below(content.len() + 1);
                    let end = (at + rng.below(3)).min(content.len());
                    let new = ["", "x", "yz"][rng.below(3)];
                    let origin = [Origin::User, Origin::Ai][rng.below(2)];
                    let edit = Edit::new(origin, at, &content[at..end], new);
                    edit.apply_to(&mut content).unwrap();
                    let empty = edit.is_empty();
                    if rng.below(8) == 0 {
                        current = requests[rng.below(3)];
                    }
                    let top = expected.undo.last().map(|step| (step.1, step.2));
                    let (purpose, joins) = match rng.below(3) {
                        0 => {
                            history.record(edit);
                            (For::Itself, false)
                        }
                        1 => {
                            history.record_merged(edit);
                            let joins = top == Some((origin, For::Itself));
                            (For::Itself, joins && !expected.burst_is_over)
                        }
                        _ => {
                            history.record_for(current, edit);
                            let purpose = For::Request(current);
                            (purpose, top.is_some_and(|(_, top)| top == purpose))
                        }
                    };
                    if empty {
                        assert_eq!(history.revision(), before.1);
                        continue;
                    }
                    assert_ne!(history.revision(), before.1);
                    expected.redo.clear();
                    expected.burst_is_over = false;
                    if !joins {
                        expected.push(LIMIT, (before, origin, purpose));
                    } else if let Some((state, ..)) = expected.undo.last()
                        && history.revision() == state.1
                    {
                        // What joined the step undid it.
                        assert_eq!(content, state.0);
                        expected.undo.pop();
                        expected.burst_is_over = true;
                    }
                }
                6 | 7 => {
                    let undone = history.undo(&mut content).unwrap();
                    assert_eq!(undone.is_some(), !expected.undo.is_empty());
                    if let Some((state, origin, purpose)) = expected.undo.pop() {
                        assert_eq!((&content, history.revision()), (&state.0, state.1));
                        expected.redo.push((before, origin, purpose));
                    }
                }
                8 => {
                    let redone = history.redo(&mut content).unwrap();
                    assert_eq!(redone.is_some(), !expected.redo.is_empty());
                    if let Some((state, origin, purpose)) = expected.redo.pop() {
                        assert_eq!((&content, history.revision()), (&state.0, state.1));
                        expected.undo.push((before, origin, purpose));
                    }
                }
                _ => {
                    let request = requests[rng.below(3)];
                    let state = history.request_state(request);
                    let states = expected.states_of(request);
                    assert!(states.contains(&state), "{state:?}, not {states:?}");
                    let taken = history.take_back(request, &mut content).unwrap();
                    assert_eq!(taken.is_some(), state == RequestState::Ready);
                    let Some(taken) = taken else {
                        assert_eq!((&content, history.revision()), (&before.0, before.1));
                        continue;
                    };
                    match (states.len(), expected.undo.last()) {
                        (1, Some((state, ..))) => {
                            let made = expected.undo.iter();
                            let made = made.filter(|step| step.2 == For::Request(request));
                            assert_eq!(content, state.0);
                            assert!(made.count() > 1 || history.revision() == state.1);
                        }
                        _ => taken_from_under += 1,
                    }
                    expected.redo.clear();
                    expected.burst_is_over = false;
                    expected.push(LIMIT, (before, taken.origin, For::TakingBack(request)));
                    assert_eq!(history.request_state(request), RequestState::Undone);
                }
            }
            assert_eq!(history.can_undo(), !expected.undo.is_empty());
            assert_eq!(history.can_redo(), !expected.redo.is_empty());
            let top = expected.undo.last();
            assert_eq!(history.undo_origin(), top.map(|step| step.1));
            let request = top.and_then(|step| match step.2 {
                For::Request(request) => Some(request),
                _ => None,
            });
            assert_eq!(history.undo_request(), request);
        }
    }
    assert!(taken_from_under > 100, "{taken_from_under}");
}
