//! The tools an agent works on the open file with: what each is, and
//! checking a call against the file. MCP agents and the assistant in the
//! window have the same ones; see [`registry`] for how they are added.
//!
//! A call is answered in two parts. [`prepare`] reads the file, checks the
//! arguments and works out what to do; it never changes anything, so a bad
//! call is refused with a [`ToolError`] the agent can act on. A reading tool
//! is then done. An editing tool returns a [`PreparedEdit`], which the
//! window applies in one transaction right away, so the positions it worked
//! out still hold.

mod args;
mod document;
mod files;
mod presentation;
pub mod registry;
mod scope;
mod text;
mod workbook;

pub(crate) use args::Args;
pub use args::ToolError;
pub use document::part::{DocumentPart, GONE, OUTSIDE};
pub use files::{check_pdf_target, pdf_exported};
pub use presentation::PresentationSelection;
pub use presentation::part::PresentationPart;
pub use registry::{File, Open, Prepared, PreparedEdit, Reach, Tool, prepare, tools_for};
pub use scope::{Alone, Scope, prepare_within};
pub use workbook::WorkbookSelection;
pub use workbook::part::WorkbookPart;

use kernova_document::Document;
use serde_json::Value;

/// The tools in the form of MCP's `tools/list` answer. Only a document
/// window answers agents yet, so only documents' tools are among them.
pub fn definitions() -> Vec<Value> {
    tools_for::<Document>().map(Tool::definition).collect()
}

fn tool(name: &str) -> Option<&'static Tool<Document>> {
    tools_for().find(|tool| tool.name() == name)
}

/// Whether `name` is one of the tools in [`definitions`].
pub fn is_tool(name: &str) -> bool {
    tool(name).is_some()
}

/// Whether `name` is a tool that only reads, so that its answer shows what
/// the file holds.
pub fn is_read(name: &str) -> bool {
    tool(name).is_some_and(Tool::is_read)
}

/// What the tool called `name` touches.
pub fn reach(name: &str) -> Option<Reach> {
    tool(name).map(Tool::reach)
}
