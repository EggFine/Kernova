//! Kernova's AI assistant without its window: the services it can ask with
//! a key of the user's own, their three APIs, and the conversation.
//!
//! The questions go straight from this computer to the service the user
//! chose, with no server of Kernova's in between. Nothing here knows of
//! documents: the window gives a [`Conversation`] its prompt and its
//! [`ToolSpec`]s, runs the [`ToolCall`]s an answer makes against the open
//! file, and gives the results back.
//!
//! ```text
//! window ──ask──▶ thread ──https──▶ service
//!    ▲              │
//!    └── Heard ◀────┘   pieces as they come, then the whole Reply
//! ```
//!
//! A [`Key`] prints as `（密钥）`; it is in the request's header and nowhere
//! else.

mod client;
mod conversation;
mod error;
pub mod http;
mod key;
mod service;
mod sse;
mod wire;

pub use client::{Asking, Heard, Model, Models, ask, models};
pub use conversation::{Conversation, Reply, Stop, ToolCall, ToolResult, ToolSpec, Turn};
pub use error::{AiError, ErrorKind};
pub use key::Key;
pub use service::{Address, AddressProblem, Endpoint, Service};
pub use wire::Piece;
