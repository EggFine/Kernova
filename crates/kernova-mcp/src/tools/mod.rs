//! The tools an agent works on an open file with: what each is, and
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
pub(crate) use document::agent_now;
pub use document::part::{DocumentPart, GONE, OUTSIDE};
pub use document::rows_of_change;
pub use files::{check_pdf_target, pdf_exported};
pub use presentation::PresentationSelection;
pub use presentation::part::PresentationPart;
pub use registry::{File, Open, PdfMarks, Prepared, PreparedEdit, Reach, Tool, prepare, tools_for};
pub use scope::{Alone, Scope, Untold, prepare_within};
pub use workbook::WorkbookSelection;
pub use workbook::part::WorkbookPart;

use kernova_document::Document;
use kernova_sheet::Workbook;
use kernova_slides::Presentation;
use serde_json::Value;

/// A kind of file Kernova opens in windows of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Document,
    Workbook,
    Presentation,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Document, Kind::Workbook, Kind::Presentation];

    /// What agents read of it.
    pub fn noun(self) -> &'static str {
        match self {
            Kind::Document => "document",
            Kind::Workbook => "workbook",
            Kind::Presentation => "presentation",
        }
    }

    /// The tool that tells what the open file of this kind is and holds.
    pub fn overview(self) -> &'static str {
        match self {
            Kind::Document => "get_document",
            Kind::Workbook => "get_workbook",
            Kind::Presentation => "get_presentation",
        }
    }

    /// Whether files of this kind have the tool called `name`.
    pub fn has(self, name: &str) -> bool {
        self.about(name).is_some()
    }

    fn about(self, name: &str) -> Option<About> {
        match self {
            Kind::Document => about::<Document>(name),
            Kind::Workbook => about::<Workbook>(name),
            Kind::Presentation => about::<Presentation>(name),
        }
    }
}

/// What holds of a tool whatever file it works on.
struct About {
    reads: bool,
    reach: Reach,
}

fn about<F: File>(name: &str) -> Option<About> {
    let tool = tools_for::<F>().find(|tool| tool.name() == name)?;
    Some(About {
        reads: tool.is_read(),
        reach: tool.reach(),
    })
}

fn about_any(name: &str) -> Option<About> {
    Kind::ALL.into_iter().find_map(|kind| kind.about(name))
}

/// The tools for every kind of file, in the form of MCP's `tools/list`
/// answer. The few that all kinds have are there once.
pub fn definitions() -> Vec<Value> {
    let documents = tools_for::<Document>().map(Tool::definition);
    let workbooks = tools_for::<Workbook>()
        .filter(|tool| !Kind::Document.has(tool.name()))
        .map(Tool::definition);
    let presentations = tools_for::<Presentation>()
        .filter(|tool| !Kind::Document.has(tool.name()))
        .map(Tool::definition);
    documents.chain(workbooks).chain(presentations).collect()
}

/// Whether `name` is one of the tools in [`definitions`].
pub fn is_tool(name: &str) -> bool {
    about_any(name).is_some()
}

/// Whether a tool asks what the user has in front of them, and so goes to
/// the window they used last. The others go on in the file an agent already
/// works on, wherever the user is by then.
pub fn follows_the_user(name: &str) -> bool {
    const SELECTIONS: [&str; 3] = ["get_selection", "get_selected_cells", "get_selected_slide"];
    SELECTIONS.contains(&name) || Kind::ALL.iter().any(|kind| kind.overview() == name)
}

/// Whether `name` is a tool that only reads, so that its answer shows what
/// the file holds.
pub fn is_read(name: &str) -> bool {
    about_any(name).is_some_and(|about| about.reads)
}

/// What the tool called `name` touches.
pub fn reach(name: &str) -> Option<Reach> {
    about_any(name).map(|about| about.reach)
}
