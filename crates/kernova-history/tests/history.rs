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
        self.parts.extend(next.parts);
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
}

#[test]
fn typing_during_a_request_stays_out_of_it() {
    let (mut content, mut history) = (String::new(), History::default());
    let request = RequestId::new();
    history.record_for(request, append(&mut content, Origin::Ai, "A"));
    history.record_merged(append(&mut content, Origin::User, "u"));
    assert_eq!(history.request_state(request), RequestState::Covered);
    history.record_for(request, append(&mut content, Origin::Ai, "B"));
    assert_eq!(history.request_state(request), RequestState::Covered);
    assert_eq!(history.take_back(request, &mut content), Ok(None));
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
    assert_eq!(history.request_state(first), RequestState::Covered);
    history.take_back(second, &mut content).unwrap();
    assert_eq!(history.request_state(first), RequestState::Ready);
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

/// The history as it should be, told by keeping every state whole.
#[derive(Default)]
struct Expected {
    /// The states before each step, with who and what each step was for.
    undo: Vec<(State, Origin, Option<RequestId>)>,
    redo: Vec<(State, Origin, Option<RequestId>)>,
}

type State = (String, Revision);

#[test]
fn thousands_of_random_steps_follow_the_snapshots() {
    const LIMIT: usize = 40;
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
                    let top = expected
                        .undo
                        .last()
                        .map(|(_, origin, for_)| (*origin, *for_));
                    let (request, joins) = match rng.below(3) {
                        0 => {
                            history.record(edit);
                            (None, false)
                        }
                        1 => {
                            history.record_merged(edit);
                            (None, top == Some((origin, None)))
                        }
                        _ => {
                            history.record_for(current, edit);
                            let same = top.is_some_and(|(_, for_)| for_ == Some(current));
                            (Some(current), same)
                        }
                    };
                    if empty {
                        assert_eq!(history.revision(), before.1);
                        continue;
                    }
                    assert_ne!(history.revision(), before.1);
                    expected.redo.clear();
                    if !joins {
                        expected.undo.push((before, origin, request));
                        if expected.undo.len() > LIMIT {
                            expected.undo.remove(0);
                        }
                    }
                }
                6 | 7 => {
                    let undone = history.undo(&mut content).unwrap();
                    assert_eq!(undone.is_some(), !expected.undo.is_empty());
                    if let Some((state, origin, request)) = expected.undo.pop() {
                        assert_eq!((&content, history.revision()), (&state.0, state.1));
                        expected.redo.push((before, origin, request));
                    }
                }
                8 => {
                    let redone = history.redo(&mut content).unwrap();
                    assert_eq!(redone.is_some(), !expected.redo.is_empty());
                    if let Some((state, origin, request)) = expected.redo.pop() {
                        assert_eq!((&content, history.revision()), (&state.0, state.1));
                        expected.undo.push((before, origin, request));
                    }
                }
                _ => {
                    let request = requests[rng.below(3)];
                    let of =
                        |(_, _, for_): &(State, Origin, Option<RequestId>)| *for_ == Some(request);
                    let made = expected.undo.iter().filter(|step| of(step)).count();
                    let ready = made == 1 && expected.undo.last().is_some_and(of);
                    let state = match (made, ready) {
                        (0, _) if expected.redo.iter().any(of) => RequestState::Undone,
                        (0, _) => RequestState::Absent,
                        (_, true) => RequestState::Ready,
                        _ => RequestState::Covered,
                    };
                    assert_eq!(history.request_state(request), state);
                    let taken = history.take_back(request, &mut content).unwrap();
                    assert_eq!(taken.is_some(), ready);
                    if ready && let Some((state, origin, for_)) = expected.undo.pop() {
                        assert_eq!((&content, history.revision()), (&state.0, state.1));
                        expected.redo.push((before, origin, for_));
                    }
                }
            }
            assert_eq!(history.can_undo(), !expected.undo.is_empty());
            assert_eq!(history.can_redo(), !expected.redo.is_empty());
            let top = expected.undo.last();
            assert_eq!(history.undo_origin(), top.map(|(_, origin, _)| *origin));
            assert_eq!(history.undo_request(), top.and_then(|(_, _, for_)| *for_));
        }
    }
}
