//! Undo and redo, shared by documents, workbooks and presentations.
//!
//! Each kind of file has its own transactions, the reversible changes its
//! edits return. [`History`] keeps the ones made, whatever the kind: all it
//! asks of a transaction is [`Undoable`].
//!
//! Besides undoing the last step, a history knows
//!
//! - who made a change ([`Origin`]), so a window can say that undo would
//!   take back something an agent did;
//! - which request to an assistant a change was made for ([`RequestId`]), so
//!   that everything one request changed is one step, and can be taken back
//!   from the conversation as well as with Ctrl+Z;
//! - which state the content is in ([`Revision`]), so a window can tell
//!   whether it is as it was saved, also after undoing back to there.

mod history;
mod origin;
mod request;

pub use history::{History, Revision, Undoable};
pub use origin::Origin;
pub use request::{RequestId, RequestState};
