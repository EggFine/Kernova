use std::sync::atomic::{AtomicU64, Ordering};

/// One request to an assistant, such as a message sent in the sidebar. It
/// may make many edits, over some time, that the user thinks of as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(u64);

impl RequestId {
    /// A new id, different from every other of this run of the program.
    #[expect(clippy::new_without_default, reason = "each one is different")]
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        RequestId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// What has become of the changes a request made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestState {
    /// [`History::take_back`](crate::History::take_back) undoes them and
    /// leaves what was changed since.
    Ready,
    /// They cannot be undone on their own: something that was changed since
    /// would be lost with them, such as words typed into a paragraph they
    /// added, or nothing is left of them. Undoing step by step still reaches
    /// them.
    Covered,
    /// All of them are undone.
    Undone,
    /// There are none: the request changed nothing, or so long ago that the
    /// history no longer goes back there.
    Absent,
}
