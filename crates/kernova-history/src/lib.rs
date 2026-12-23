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

//!
//! For the transactions themselves it has what the kinds of file share:
//! settings that are changed one by one ([`Attribute`]), what differs between
//! two texts ([`text_changes`]), and what becomes of two edits made at once
//! ([`Meets`]), such as of the order of a list ([`merged_order`]).

mod attribute;
mod diff;
mod history;
mod meet;
mod order;
mod origin;
mod request;

pub use attribute::{Attribute, Change, changes_after, make, push_change};
pub use diff::{kept_text, text_changes};
pub use history::{History, Revision, Undoable};
pub use meet::{Clash, Meets, Met, Priority, Side, carry, meet, meet_or_drop};
pub use order::merged_order;
pub use origin::Origin;
pub use request::{RequestId, RequestState};
