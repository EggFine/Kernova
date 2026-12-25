//! The tools every kind of file has: undoing and writing a PDF, and those
//! that open, start and save a file, which only `kernova mcp --headless`
//! does.

use super::Kind;
use super::args::{Args, ToolError};
use super::registry::{File, Hints, PdfMarks, Prepared, Reach, Run, Tool};
use serde_json::{Value, json};
use std::marker::PhantomData;

/// Why the window refuses to open and save files for an agent.
pub(super) const IN_WINDOW: &str = "In the Kernova window the user opens and saves files; ask them to. To work on files without the window, start `kernova mcp --headless`.";

/// The tools of this file, for each kind of file.
pub(super) struct Files<F>(PhantomData<F>);

impl<F: File> Files<F> {
    /// What every kind of file has.
    pub(super) const TOOLS: &'static [Tool<F>] = &[
        Tool {
            name: "export_pdf",
            title: "Export as PDF",
            description: "Writes the open file as a PDF, its pages as Kernova lays them out to print: a document's with their header and footer, a workbook's sheets, a presentation's slides. The open file itself does not change. Refuses to replace an existing file unless overwrite is true. Returns the PDF's path and page count.",
            properties: || {
                let mut properties = json!({
                    "path": { "type": "string", "description": "The PDF file to write, ending in .pdf. A relative path is taken from the directory kernova mcp runs in." },
                    "overwrite": { "type": "boolean", "description": "Replace the file if it exists. Defaults to false." },
                });
                if F::KIND == Kind::Document {
                    properties["comments"] = json!({ "type": "boolean", "description": "Show the document's comments in a column beside its pages, which are made smaller for it. Defaults to whether they show in the Kernova window, and to false without one." });
                    properties["changes"] = json!({ "type": "boolean", "description": "Mark the document's tracked changes on its pages, instead of showing the text as it is with all of them accepted. Defaults to how they show in the Kernova window, and to false without one." });
                }
                properties
            },
            required: &["path"],
            hints: Hints::IDEMPOTENT,
            reach: Reach::WritesFile,
            run: Run::Any(export_pdf),
        },
        Tool {
            name: "undo",
            title: "Undo",
            description: "Undoes the last change made through these tools. In the Kernova window it only undoes a change an agent made, never the user's own typing.",
            properties: || json!({}),
            required: &[],
            hints: Hints::DESTRUCTIVE,
            reach: Reach::OpenFile,
            run: Run::Any(|_| Ok(Prepared::Undo)),
        },
    ];

    /// Opening, starting and saving a file without a window, which
    /// `kernova mcp --headless` does. Each kind has its own, so that a
    /// document and a workbook can be worked on side by side.
    pub(super) const HEADLESS: &'static [Tool<F>] = &[
        Tool {
            name: FileJob::Open.tool(F::KIND),
            title: match F::KIND {
                Kind::Document => "Open a document",
                Kind::Workbook => "Open a workbook",
                Kind::Presentation => "Open a presentation",
            },
            description: match F::KIND {
                Kind::Document => {
                    "Headless only: opens a .knd, .docx or .md file as the document these tools work on. Word 97–2003 .doc files and the text of PDFs open as new, unsaved documents. Save them to a new .docx, .knd or .md path. Fails if the current document has unsaved changes, unless discard_changes is true. In the Kernova window the user opens files."
                }
                Kind::Workbook => {
                    "Headless only: opens a .kns, .xlsx, .xlsm or .csv file as the workbook these tools work on. `not_shown` in the answer lists what the file holds that these tools do not show, which stays in it when it is saved. Fails if the current workbook has unsaved changes, unless discard_changes is true. In the Kernova window the user opens files."
                }
                Kind::Presentation => {
                    "Headless only: opens a .knp, .pptx, .pptm, .ppsx or .ppsm file as the presentation these tools work on. `not_shown` in the answer lists what the file holds that these tools do not show, which stays in it when it is saved. Fails if the current presentation has unsaved changes, unless discard_changes is true. In the Kernova window the user opens files."
                }
            },
            properties: || {
                json!({
                    "path": { "type": "string", "description": "The file to open. A relative path is taken from the directory kernova mcp runs in." },
                    "discard_changes": discard_changes(F::KIND),
                })
            },
            required: &["path"],
            hints: Hints::EDIT,
            reach: Reach::Headless,
            run: Run::Any(|_| Err(ToolError::new(IN_WINDOW))),
        },
        Tool {
            name: FileJob::New.tool(F::KIND),
            title: match F::KIND {
                Kind::Document => "New document",
                Kind::Workbook => "New workbook",
                Kind::Presentation => "New presentation",
            },
            description: match F::KIND {
                Kind::Document => {
                    "Headless only: starts a new, empty document. Fails if the current one has unsaved changes, unless discard_changes is true."
                }
                Kind::Workbook => {
                    "Headless only: starts a new workbook with one empty sheet. Fails if the current one has unsaved changes, unless discard_changes is true."
                }
                Kind::Presentation => {
                    "Headless only: starts a new presentation with one empty title slide. Fails if the current one has unsaved changes, unless discard_changes is true."
                }
            },
            properties: || json!({ "discard_changes": discard_changes(F::KIND) }),
            required: &[],
            hints: Hints::EDIT,
            reach: Reach::Headless,
            run: Run::Any(|_| Err(ToolError::new(IN_WINDOW))),
        },
        Tool {
            name: FileJob::Save.tool(F::KIND),
            title: match F::KIND {
                Kind::Document => "Save the document",
                Kind::Workbook => "Save the workbook",
                Kind::Presentation => "Save the presentation",
            },
            description: match F::KIND {
                Kind::Document => {
                    "Headless only: saves the document, to its file or to `path`. The format follows the extension: .knd keeps everything; .docx, .docm, .dotx and .dotm keep what the Word file it came from holds, also what Kernova does not show, and only .docm and .dotm hold macros; .md drops much of the formatting. Unless overwrite is true, refuses to replace another existing file, or the document's own file when opening it lost content Kernova could not import or another program has changed it since. In the Kernova window the user saves."
                }
                Kind::Workbook => {
                    "Headless only: saves the workbook, to its file or to `path`. The format follows the extension: .kns, .xlsx, .xlsm, which alone keeps the macros of an .xlsm, or .csv, which holds only the values on one sheet. Unless overwrite is true, refuses to replace another existing file, or the workbook's own file when another program has changed it since. In the Kernova window the user saves."
                }
                Kind::Presentation => {
                    "Headless only: saves the presentation, to its file or to `path`. The format follows the extension: .knp, .pptx, .ppsx, or .pptm and .ppsm, which alone keep macros. Unless overwrite is true, refuses to replace another existing file, or the presentation's own file when another program has changed it since. In the Kernova window the user saves."
                }
            },
            properties: || {
                let noun = F::KIND.noun();
                json!({
                    "path": { "type": "string", "description": format!("Where to save. Omit to save to the file the {noun} came from.") },
                    "overwrite": { "type": "boolean", "description": format!("Replace an existing file other than the {noun}'s own, or its own despite what is said above. Defaults to false.") },
                })
            },
            required: &[],
            hints: Hints::DESTRUCTIVE,
            reach: Reach::Headless,
            run: Run::Any(|_| Err(ToolError::new(IN_WINDOW))),
        },
    ];
}

fn discard_changes(kind: Kind) -> Value {
    json!({
        "type": "boolean",
        "description": format!("Drop unsaved changes to the current {}. Defaults to false.", kind.noun()),
    })
}

/// What one of the tools in [`Files::HEADLESS`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileJob {
    Open,
    New,
    Save,
}

impl FileJob {
    /// The tool that does this for a kind of file.
    pub(crate) const fn tool(self, kind: Kind) -> &'static str {
        match (self, kind) {
            (FileJob::Open, Kind::Document) => "open_document",
            (FileJob::Open, Kind::Workbook) => "open_workbook",
            (FileJob::Open, Kind::Presentation) => "open_presentation",
            (FileJob::New, Kind::Document) => "new_document",
            (FileJob::New, Kind::Workbook) => "new_workbook",
            (FileJob::New, Kind::Presentation) => "new_presentation",
            (FileJob::Save, Kind::Document) => "save_document",
            (FileJob::Save, Kind::Workbook) => "save_workbook",
            (FileJob::Save, Kind::Presentation) => "save_presentation",
        }
    }

    /// What the tool called `name` does to files of a kind, if it is one of
    /// these.
    pub(crate) fn of(name: &str, kind: Kind) -> Option<FileJob> {
        let jobs = [FileJob::Open, FileJob::New, FileJob::Save];
        jobs.into_iter().find(|job| job.tool(kind) == name)
    }
}

fn export_pdf<F: File>(args: &Args<'_>) -> Result<Prepared<F>, ToolError> {
    let path = std::path::PathBuf::from(args.required_str("path")?.trim());
    check_pdf_target(&path, args.bool("overwrite")?.unwrap_or(false))?;
    let marks = match F::KIND {
        Kind::Document => PdfMarks {
            comments: args.bool("comments")?,
            changes: args.bool("changes")?,
        },
        _ => PdfMarks::default(),
    };
    Ok(Prepared::ExportPdf { path, marks })
}

/// Refuses a PDF path that is not absolute, does not end in .pdf, or names a
/// file already there when `overwrite` is false.
pub fn check_pdf_target(path: &std::path::Path, overwrite: bool) -> Result<(), ToolError> {
    let is_pdf = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
    if !is_pdf {
        return Err(ToolError::new("`path` must end in .pdf."));
    }
    if !path.is_absolute() {
        return Err(ToolError::new(format!(
            "{} is not an absolute path.",
            path.display()
        )));
    }
    if path.exists() && !overwrite {
        return Err(ToolError::new(format!(
            "{} already exists. Pass overwrite: true to replace it.",
            path.display()
        )));
    }
    Ok(())
}

/// The answer of `export_pdf` once the file is written.
pub fn pdf_exported(path: &std::path::Path, pages: Option<usize>) -> Value {
    match pages {
        Some(pages) => json!({ "exported": path.display().to_string(), "pages": pages }),
        None => json!({ "exported": path.display().to_string() }),
    }
}
