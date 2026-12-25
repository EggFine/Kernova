//! The files `kernova mcp` keeps itself, for agents that work where no
//! Kernova window is open: on a server, in CI, or in a background task.
//!
//! There is one of each kind, a document, a workbook and a presentation, so
//! an agent can take figures from a workbook into a document. The same tools
//! read and edit them as edit the ones in the windows; on top of them,
//! `open_document`, `new_document` and `save_document`, and their like for
//! the other kinds, handle files, which in the window the person does.

mod on_disk;
#[cfg(test)]
mod tests;

use crate::agent;
use crate::tools::{self, Args, FileJob, Kind, Open, PdfMarks, Prepared, ToolError};
use kernova_document::Document;
use kernova_format::{FileKind, FileStamp};
use kernova_history::{History, Revision, Undoable};
use kernova_sheet::Workbook;
use kernova_slides::Presentation;
use on_disk::{OnDisk, Source};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The files a headless session works on.
pub(crate) struct HeadlessFiles {
    document: Worked<Document>,
    workbook: Worked<Workbook>,
    presentation: Worked<Presentation>,
    /// The kind of file each change was made to, one after the other: `undo`
    /// takes back the last.
    changed: Vec<Kind>,
    /// The kind of the file worked on last, which `export_pdf` writes.
    latest: Kind,
    /// Who works on them, as people know it.
    agent: String,
}

/// What a call did.
struct Done {
    answer: Value,
    did: Did,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Did {
    /// Nothing to the session's files.
    Read,
    /// A change `undo` takes back.
    Change,
    /// It took one back.
    Undo,
    /// Another file is open, or a new one.
    Replace,
    /// Something else that an agent does only to work on these files:
    /// saving one, or an edit that left it as it was.
    Work,
}

impl HeadlessFiles {
    pub(crate) fn new() -> Self {
        HeadlessFiles {
            document: Worked::new(),
            workbook: Worked::new(),
            presentation: Worked::new(),
            changed: Vec::new(),
            latest: Kind::Document,
            agent: agent::ASSISTANT.to_owned(),
        }
    }

    /// Takes the name of the agent, as it gave it when it connected.
    pub(crate) fn work_for(&mut self, client: &str) {
        if let Some(name) = agent::known_name(client) {
            self.agent = name;
        }
    }

    /// Answers a tool call. Also returns whether the call worked on the
    /// session's files, more than reading them, so a session that did not
    /// choose between the window and headless work knows it now works
    /// headless.
    pub(crate) fn call(&mut self, tool: &str, arguments: &Value) -> (Result<Value, String>, bool) {
        let kind = self.kind_for(tool);
        let done = match kind {
            Kind::Document => self.document.call(tool, arguments, &self.agent),
            Kind::Workbook => self.workbook.call(tool, arguments, &self.agent),
            Kind::Presentation => self.presentation.call(tool, arguments, &self.agent),
        };
        let Done { answer, did } = match done {
            Ok(done) => done,
            Err(message) => return (Err(message), false),
        };
        self.latest = kind;
        match did {
            Did::Change => self.changed.push(kind),
            Did::Undo => {
                self.changed.pop();
            }
            Did::Replace => self.changed.retain(|changed| *changed != kind),
            Did::Read | Did::Work => {}
        }
        (Ok(answer), did != Did::Read)
    }

    /// The kind of file a call is for: the one that has the tool, or, of
    /// those that all have it, the one changed last to undo and else the
    /// one worked on last.
    fn kind_for(&mut self, tool: &str) -> Kind {
        let mut having = Kind::ALL.into_iter().filter(|kind| kind.has(tool));
        if let (Some(kind), None) = (having.next(), having.next()) {
            return kind;
        }
        if tool != "undo" {
            return self.latest;
        }
        // A file remembers only so many of its changes.
        while let Some(kind) = self.changed.last().copied() {
            let can_undo = match kind {
                Kind::Document => self.document.history.can_undo(),
                Kind::Workbook => self.workbook.history.can_undo(),
                Kind::Presentation => self.presentation.history.can_undo(),
            };
            if can_undo {
                return kind;
            }
            self.changed.pop();
        }
        self.latest
    }
}

/// A file worked on, and where it is on disk.
struct Worked<F: OnDisk> {
    content: F,
    history: History<F::Transaction>,
    file: Option<OwnFile<F::Format>>,
    /// The state the file on disk holds; `None` if no file holds any.
    saved: Option<Revision>,
    /// What could not be read from the file, which saving over it would
    /// lose.
    dropped: Vec<String>,
    /// What the file holds that Kernova does not show, and keeps.
    not_shown: Vec<String>,
}

/// The file it came from or was saved to.
struct OwnFile<T> {
    path: PathBuf,
    format: T,
    /// The file as it was then.
    stamp: Option<FileStamp>,
}

impl<F: OnDisk> Worked<F> {
    fn new() -> Self {
        let history = History::default();
        Worked {
            content: F::blank(),
            saved: Some(history.revision()),
            history,
            file: None,
            dropped: Vec::new(),
            not_shown: Vec::new(),
        }
    }

    fn is_modified(&self) -> bool {
        self.saved != Some(self.history.revision())
    }

    fn call(&mut self, tool: &str, arguments: &Value, agent: &str) -> Result<Done, String> {
        match FileJob::of(tool, F::KIND) {
            Some(job) => self.handle_file(job, arguments),
            None => self.use_tool(tool, arguments, agent),
        }
    }

    /// Opens, starts or saves. The arguments are checked as the other tools
    /// check theirs: unknown ones and ones of the wrong type are refused,
    /// not ignored.
    fn handle_file(&mut self, job: FileJob, arguments: &Value) -> Result<Done, String> {
        let told = |error: ToolError| error.message().to_owned();
        let args = Args::new(arguments).map_err(told)?;
        let flag = |name: &str| args.bool(name).map_err(told).map(|on| on.unwrap_or(false));
        match job {
            FileJob::Open => {
                args.allow(&["path", "discard_changes"]).map_err(told)?;
                let path = args.required_str("path").map_err(told)?;
                self.check_discard(flag("discard_changes")?)?;
                self.open(resolve(path)?)
            }
            FileJob::New => {
                args.allow(&["discard_changes"]).map_err(told)?;
                self.check_discard(flag("discard_changes")?)?;
                *self = Worked::new();
                Ok(Done {
                    answer: json!({ "created": true }),
                    did: Did::Replace,
                })
            }
            FileJob::Save => {
                args.allow(&["path", "overwrite"]).map_err(told)?;
                let path = args.str("path").map_err(told)?;
                self.save(path, flag("overwrite")?)
            }
        }
    }

    fn use_tool(&mut self, tool: &str, arguments: &Value, agent: &str) -> Result<Done, String> {
        let file_name = self.file.as_ref().and_then(|file| {
            file.path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        });
        let open = Open::new(&self.content, self.content.selected())
            .file_name(file_name)
            .modified(self.is_modified())
            .headless(true)
            .agent(agent);
        let prepared =
            tools::prepare(tool, arguments, &open).map_err(|error| error.message().to_owned())?;
        let noun = F::KIND.noun();
        match prepared {
            Prepared::Read(answer) => Ok(Done {
                answer,
                did: Did::Read,
            }),
            Prepared::Edit(edit) => {
                let (answer, made) = self
                    .content
                    .edit_for_agent(edit, agent)
                    .map_err(|error| format!("The change could not be made: {error}."))?;
                let did = match made.is_empty() {
                    true => Did::Work,
                    false => Did::Change,
                };
                if did == Did::Change {
                    self.history.record(made);
                }
                Ok(Done { answer, did })
            }
            Prepared::ExportPdf { path, marks } => Ok(Done {
                answer: self.export_pdf(&path, marks)?,
                did: Did::Read,
            }),
            Prepared::Undo => match self.history.undo(&mut self.content) {
                Ok(Some(_)) => Ok(Done {
                    answer: json!({ "undone": true, "in": noun }),
                    did: Did::Undo,
                }),
                Ok(None) => Err("There is nothing to undo.".into()),
                Err(error) => Err(format!("The change could not be undone: {error}.")),
            },
        }
    }

    /// Writes the file as PDF with `kernova export-pdf`, since laying it out
    /// takes the text system of a window process.
    fn export_pdf(&self, path: &Path, marks: PdfMarks) -> Result<Value, String> {
        let program = std::env::current_exe()
            .map_err(|error| format!("Could not find Kernova to write the PDF: {error}"))?;
        let scratch = std::env::temp_dir().join(format!(
            "kernova-export-{}-{}.{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.as_nanos()),
            F::extension(F::NATIVE)
        ));
        self.content
            .write(&scratch, F::NATIVE)
            .map_err(|error| format!("Could not prepare the PDF: {error}"))?;
        let output = Command::new(program)
            .arg("export-pdf")
            .args((marks.comments == Some(true)).then_some("--comments"))
            .args((marks.changes == Some(true)).then_some("--changes"))
            .arg(&scratch)
            .arg(path)
            .stdin(Stdio::null())
            .output();
        let _ = std::fs::remove_file(&scratch);
        let output = output.map_err(|error| format!("Could not write the PDF: {error}"))?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(format!("Could not write the PDF: {reason}"));
        }
        let pages = String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|line| line.strip_prefix("pages: ")?.trim().parse().ok());
        let mut answer = tools::pdf_exported(path, pages);
        answer["of"] = json!(F::KIND.noun());
        if !self.not_shown.is_empty() {
            answer["not_shown"] = json!(self.not_shown);
        }
        Ok(answer)
    }

    fn check_discard(&self, discard: bool) -> Result<(), String> {
        if self.is_modified() && !discard {
            return Err(format!(
                "The {} has unsaved changes. Save it with {} first, or pass discard_changes: true to drop them.",
                F::KIND.noun(),
                FileJob::Save.tool(F::KIND)
            ));
        }
        Ok(())
    }

    fn open(&mut self, path: PathBuf) -> Result<Done, String> {
        if let Some(kind) = kind_of(&path).filter(|kind| *kind != F::KIND) {
            return Err(format!(
                "{} is a {}. Open it with {}.",
                path.display(),
                kind.noun(),
                FileJob::Open.tool(kind)
            ));
        }
        let stamp = FileStamp::of(&path);
        let read = F::read(&path)
            .map_err(|error| format!("Could not open {}: {error}", path.display()))?;
        self.content = read.content;
        self.history.clear();
        self.dropped = read.dropped;
        self.not_shown = read.not_shown;
        let (what, holds) = self.content.outline();
        let (extension, writable) = match read.source {
            Source::Writable(format) => (F::extension(format), Some(format)),
            Source::Imported(ext) => (ext, None),
        };
        let mut answer = json!({
            "opened": path.display().to_string(),
            "format": extension,
            what: holds,
            "warnings": read.warnings,
        });
        if !self.not_shown.is_empty() {
            answer["not_shown"] = json!(self.not_shown);
        }
        if let Some(note) = read.note {
            answer["note"] = json!(note);
        }
        // One without a file to save it to counts as changed, so that it is
        // not dropped unasked.
        self.saved = writable.map(|_| self.history.revision());
        self.file = writable.map(|format| OwnFile {
            path,
            format,
            stamp,
        });
        Ok(Done {
            answer,
            did: Did::Replace,
        })
    }

    fn save(&mut self, path: Option<&str>, overwrite: bool) -> Result<Done, String> {
        let noun = F::KIND.noun();
        let (path, format) = match (path, &self.file) {
            (Some(path), _) => {
                let path = resolve(path)?;
                let format = F::format_of(&path).ok_or_else(|| {
                    format!(
                        "Name the file with {}, so Kernova knows which format to save in.",
                        F::EXTENSIONS
                    )
                })?;
                (path, format)
            }
            (None, Some(file)) => (file.path.clone(), file.format),
            (None, None) => {
                return Err(format!(
                    "The {noun} has no file yet; give `path`, such as \"{}\".",
                    F::EXAMPLE
                ));
            }
        };
        let own = self.file.as_ref();
        let own = own.filter(|file| same_file(&file.path, &path));
        let shown = path.display();
        if !overwrite {
            let Some(own) = own else {
                if path.exists() {
                    return Err(format!(
                        "{shown} already exists. Pass overwrite: true to replace it, or choose another path."
                    ));
                }
                return self.write(path, format);
            };
            if own.stamp.as_ref().is_some_and(|it| it.is_outdated(&path)) {
                return Err(format!(
                    "Another program has changed {shown} since it was opened or saved here, and saving would undo that. Save to another path, or pass overwrite: true to replace it anyway."
                ));
            }
            if !self.dropped.is_empty() {
                return Err(format!(
                    "Saving over {shown} would lose what Kernova could not import when it opened it: {} Save to another path, or pass overwrite: true to replace it anyway.",
                    self.dropped.join(" ")
                ));
            }
        }
        self.write(path, format)
    }

    /// Saves to a file it may replace, which is its own from then on.
    fn write(&mut self, path: PathBuf, format: F::Format) -> Result<Done, String> {
        let notes = self
            .content
            .write(&path, format)
            .map_err(|error| format!("Could not save {}: {error}", path.display()))?;
        let mut answer = json!({
            "saved": path.display().to_string(),
            "format": F::extension(format),
        });
        if !notes.is_empty() {
            answer["note"] = json!(notes.join(" "));
        }
        self.file = Some(OwnFile {
            stamp: FileStamp::of(&path),
            path,
            format,
        });
        self.saved = Some(self.history.revision());
        self.dropped.clear();
        Ok(Done {
            answer,
            did: Did::Work,
        })
    }
}

/// The kind of file one on disk is, by its extension, or by its content if
/// that says nothing.
fn kind_of(path: &Path) -> Option<Kind> {
    let kind = FileKind::from_path(path).or_else(|| FileKind::sniff(&std::fs::read(path).ok()?))?;
    Some(match kind {
        FileKind::Document => Kind::Document,
        FileKind::Workbook => Kind::Workbook,
        FileKind::Presentation => Kind::Presentation,
    })
}

/// An absolute path for one an agent gave, taking a relative one from the
/// directory `kernova mcp` runs in.
fn resolve(path: &str) -> Result<PathBuf, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("`path` must not be empty.".into());
    }
    std::path::absolute(path).map_err(|error| format!("`{path}` is not a usable path: {error}"))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}
