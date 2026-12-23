//! Connects Kernova's assistant to MCP servers the user added: services on
//! the web, and programs on this computer.
//!
//! ```text
//! window ──connect──▶ thread ──https, or a program's input──▶ server
//!    ▲                  │
//!    └── tools, answers ┘   cleaned, and no longer than they may be
//! ```
//!
//! What a server says is from outside, its description of its own tools
//! included. This crate takes out what nobody sees and the user's keys, and
//! holds it to a length. Whether a tool may be called, and with what, is
//! for the user to say, and for the window to ask.
//!
//! A server gets to ask nothing back: not the user, not their model, not
//! what folders there are. Pictures and links it gives are left alone.

mod connection;
mod pipe;
mod problem;
mod program;
mod protocol;
mod stop;
mod tool;
mod web;
pub mod words;

pub use connection::{Connected, Connection, Server, Waiting, connect};
pub use problem::{Problem, ProblemKind};
pub use program::{Program, command_line};
pub use tool::{Answer, LeftOut, MAX_ANSWER, Tool, fingerprint};
pub use web::Web;
