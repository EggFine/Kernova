//! How tools are registered: each says what an agent reads about it, what
//! it may touch and what a call does, in the file that implements it.
//!
//! ```text
//! tools/document/tables.rs   const TOOLS: &[Tool<Document>] = &[ … ]
//! tools/document/mod.rs      GROUPS: every file's TOOLS
//! ```
//!
//! To add a tool, write it and its [`Tool`] into the file of its group; a
//! new group is a file of its own and one line in its kind's `GROUPS`. MCP
//! and the assistant in the window both take their tools from here.

use super::Kind;
use super::args::{Args, ToolError};
use crate::agent;
use serde_json::{Value, json};

/// A kind of file the tools work on: a document, a workbook or a
/// presentation.
pub trait File: Clone + 'static {
    const KIND: Kind;

    /// What the user has selected in it.
    type Selection: Clone + PartialEq;

    /// What an edit writes to.
    type Tx<'a>;
    /// Why an edit could not be made.
    type EditError: std::error::Error + 'static;

    /// Its tools, by group, in the order agents see them.
    const GROUPS: &'static [&'static [Tool<Self>]];

    /// The file as the tools see it, with the same selected, if that is not
    /// as it is.
    fn as_read(&self, _: &Self::Selection) -> Option<(Self, Self::Selection)> {
        None
    }

    /// Makes a prepared edit, as the assistant, and gives the tool's answer.
    fn make(&mut self, edit: PreparedEdit<Self>) -> Result<Value, Self::EditError>;
}

/// The open file as the tools see it: its content, the user's selection and
/// what is known of the file it belongs to.
pub struct Open<'a, F: File> {
    pub(super) content: &'a F,
    /// The file as it is, where the tools see it [another
    /// way](File::as_read).
    pub(super) whole: &'a F,
    pub(super) selection: F::Selection,
    pub(super) file_name: Option<String>,
    pub(super) modified: bool,
    pub(super) headless: bool,
    /// Who the tools sign with.
    pub(super) agent: String,
}

impl<'a, F: File> Open<'a, F> {
    /// A file with the given selection, not saved yet.
    pub fn new(content: &'a F, selection: F::Selection) -> Self {
        Open {
            content,
            whole: content,
            selection,
            file_name: None,
            modified: false,
            headless: false,
            agent: agent::ASSISTANT.to_owned(),
        }
    }

    /// The same file with something else selected.
    pub fn selecting(mut self, selection: F::Selection) -> Self {
        self.selection = selection;
        self
    }

    pub fn content(&self) -> &'a F {
        self.content
    }

    pub fn selection(&self) -> &F::Selection {
        &self.selection
    }

    /// Whether it is the headless one of `kernova mcp`, which no window
    /// shows, rather than the one open in the Kernova window.
    pub fn headless(mut self, headless: bool) -> Self {
        self.headless = headless;
        self
    }

    /// Who works on it, as the comments it writes are signed. The assistant
    /// in the window unless this says otherwise.
    pub fn agent(mut self, name: &str) -> Self {
        name.clone_into(&mut self.agent);
        self
    }

    /// The name of the file it was opened from or saved to.
    pub fn file_name(mut self, file_name: Option<String>) -> Self {
        self.file_name = file_name;
        self
    }

    /// Whether it has changes that are not saved yet.
    pub fn modified(mut self, modified: bool) -> Self {
        self.modified = modified;
        self
    }
}

/// A tool.
pub struct Tool<F: File> {
    /// The name it is called by, unlike any other's.
    pub(super) name: &'static str,
    /// What people read.
    pub(super) title: &'static str,
    /// What the agent reads: what it does, what it answers and when to use
    /// it.
    pub(super) description: &'static str,
    /// The JSON Schema of each argument. A call with any other is refused.
    pub(super) properties: fn() -> Value,
    /// The arguments it cannot do without.
    pub(super) required: &'static [&'static str],
    pub(super) hints: Hints,
    pub(super) reach: Reach,
    pub(super) run: Run<F>,
}

/// What a tool touches. The assistant in the window has only those that
/// stay in the open file, so that nothing written in a file can make it
/// read or write another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The open file only.
    OpenFile,
    /// It reads the file its `path` argument names. That is read where the
    /// agent runs, and comes to the tool as base64 in `data` in its place.
    ReadsFile,
    /// It writes the file its `path` argument names, made absolute where
    /// the agent runs.
    WritesFile,
    /// It opens, starts or saves files, which only `kernova mcp --headless`
    /// does: in the window that is the user's to do.
    Headless,
}

/// What a call does.
pub(super) enum Run<F: File> {
    /// Reads and answers.
    Read(fn(&Args<'_>, &Open<'_, F>) -> Result<Value, ToolError>),
    /// Works out an edit, which the window then makes.
    Edit(fn(&Args<'_>, &Open<'_, F>) -> Result<PreparedEdit<F>, ToolError>),
    /// The same whatever kind of file is open: see [`super::files`].
    Any(fn(&Args<'_>) -> Result<Prepared<F>, ToolError>),
}

/// A tool call checked against the open file.
pub enum Prepared<F: File> {
    /// The answer of a tool that only reads.
    Read(Value),
    /// The change an editing tool makes.
    Edit(PreparedEdit<F>),
    /// Undo the last change, if an agent made it.
    Undo,
    /// Write the file as PDF to `path`, which is absolute and free to
    /// write: [`super::check_pdf_target`] passed.
    ExportPdf {
        path: std::path::PathBuf,
        marks: PdfMarks,
    },
}

/// What a PDF of a document shows besides its text. `None` leaves it to what
/// shows in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PdfMarks {
    /// The comments, beside the pages.
    pub comments: Option<bool>,
    /// What of the text the tracked changes put in, took out or formatted.
    /// Without that it is as it is with all of them accepted.
    pub changes: Option<bool>,
}

type Apply<F> = Box<dyn FnOnce(&mut <F as File>::Tx<'_>) -> Result<Value, <F as File>::EditError>>;

/// An edit worked out by [`prepare`], waiting to be applied.
pub struct PreparedEdit<F: File>(Apply<F>);

impl<F: File> PreparedEdit<F> {
    pub(super) fn new(
        apply: impl FnOnce(&mut F::Tx<'_>) -> Result<Value, F::EditError> + 'static,
    ) -> Self {
        PreparedEdit(Box::new(apply))
    }

    /// Makes the edit and returns the tool's answer. Apply it to the file
    /// it was prepared against before anything else changes it.
    pub fn apply(self, tx: &mut F::Tx<'_>) -> Result<Value, F::EditError> {
        (self.0)(tx)
    }
}

/// MCP's hints about what a tool does to the file.
#[derive(Clone, Copy)]
pub(super) struct Hints {
    read_only: bool,
    destructive: bool,
    idempotent: bool,
}

impl Hints {
    pub(super) const READ: Hints = Hints {
        read_only: true,
        destructive: false,
        idempotent: true,
    };
    pub(super) const EDIT: Hints = Hints {
        read_only: false,
        destructive: false,
        idempotent: false,
    };
    pub(super) const IDEMPOTENT: Hints = Hints {
        read_only: false,
        destructive: false,
        idempotent: true,
    };
    pub(super) const DESTRUCTIVE: Hints = Hints {
        read_only: false,
        destructive: true,
        idempotent: false,
    };
}

impl<F: File> Tool<F> {
    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn title(&self) -> &'static str {
        self.title
    }

    pub fn description(&self) -> &'static str {
        self.description
    }

    pub fn reach(&self) -> Reach {
        self.reach
    }

    /// Whether it only reads, so that its answer shows what the file holds.
    pub fn is_read(&self) -> bool {
        self.hints.read_only
    }

    /// The JSON Schema of its arguments.
    pub fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": (self.properties)(),
            "required": self.required,
            "additionalProperties": false,
        })
    }

    /// The tool in the form of MCP's `tools/list` answer.
    pub fn definition(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": self.schema(),
            "annotations": {
                "title": self.title,
                "readOnlyHint": self.hints.read_only,
                "destructiveHint": self.hints.destructive,
                "idempotentHint": self.hints.idempotent,
                "openWorldHint": false,
            },
        })
    }

    /// Refuses arguments the tool does not take, which are usually typos.
    fn check_names(&self, args: &Args<'_>) -> Result<(), ToolError> {
        let properties = (self.properties)();
        let names: Vec<&str> = properties
            .as_object()
            .into_iter()
            .flat_map(|properties| properties.keys())
            .map(|name| match (self.reach, name.as_str()) {
                (Reach::ReadsFile, "path") => "data",
                (_, name) => name,
            })
            .collect();
        args.allow(&names)
    }
}

/// The tools for a kind of file.
pub fn tools_for<F: File>() -> impl Iterator<Item = &'static Tool<F>> {
    F::GROUPS.iter().flat_map(|group| group.iter())
}

/// Checks a call to `tool` against the open file and works out its answer
/// or its edit. Changes nothing.
pub fn prepare<F: File>(
    tool: &str,
    arguments: &Value,
    open: &Open<'_, F>,
) -> Result<Prepared<F>, ToolError> {
    let args = Args::new(arguments)?;
    let tool = tools_for::<F>()
        .find(|each| each.name == tool)
        .ok_or_else(|| ToolError::new(format!("There is no tool named `{tool}`.")))?;
    if tool.reach == Reach::Headless {
        return Err(ToolError::new(super::files::IN_WINDOW));
    }
    tool.check_names(&args)?;
    let seen = open.content.as_read(&open.selection);
    let seen = seen.as_ref().map(|(content, selection)| Open {
        content,
        whole: open.content,
        selection: selection.clone(),
        file_name: open.file_name.clone(),
        modified: open.modified,
        headless: open.headless,
        agent: open.agent.clone(),
    });
    let open = seen.as_ref().unwrap_or(open);
    match tool.run {
        Run::Read(read) => read(&args, open).map(Prepared::Read),
        Run::Edit(edit) => edit(&args, open).map(Prepared::Edit),
        Run::Any(run) => run(&args),
    }
}

#[cfg(test)]
mod tests {
    use super::super::files::Files;
    use super::*;
    use kernova_document::Document;
    use kernova_sheet::Workbook;
    use kernova_slides::Presentation;
    use std::collections::BTreeSet;

    /// What holds for every tool of `F`; gives back their names.
    fn check<F: File>() -> Vec<&'static str> {
        for tool in tools_for::<F>() {
            let name = tool.name;
            let schema = tool.schema();
            let properties = schema["properties"].as_object().expect(name);
            for required in tool.required {
                assert!(properties.contains_key(*required), "{name}: {required}");
            }
            for (argument, property) in properties {
                assert!(
                    property.get("type").is_some() || property.get("anyOf").is_some(),
                    "{name}: {argument} has no type"
                );
            }
            // A tool with a path touches other files and says so, which
            // keeps it from the assistant in the window.
            if properties.contains_key("path") {
                assert_ne!(tool.reach, Reach::OpenFile, "{name}");
            }
            let reads = matches!(tool.run, Run::Read(_));
            assert_eq!(reads, tool.is_read(), "{name}");
        }
        tools_for::<F>().map(Tool::name).collect()
    }

    #[test]
    fn every_tool_is_registered_whole() {
        // MCP may list the tools of every kind together, so only the ones
        // all of them have go by the same name.
        let shared: BTreeSet<_> = Files::<Document>::TOOLS.iter().map(Tool::name).collect();
        let mut taken = BTreeSet::new();
        for names in [
            check::<Document>(),
            check::<Workbook>(),
            check::<Presentation>(),
        ] {
            for name in &shared {
                assert!(names.contains(name), "{name} is not in {names:?}");
            }
            let different: BTreeSet<_> = names.iter().collect();
            assert_eq!(different.len(), names.len(), "{names:?}");
            for name in names {
                assert!(taken.insert(name) || shared.contains(name), "{name}");
            }
        }
    }
}
