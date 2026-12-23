//! The tools every kind of file has: undoing and writing a PDF. Documents
//! have opening and saving too, which only `kernova mcp --headless` does.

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

    /// Opening and saving without a window, which `kernova mcp --headless`
    /// does for documents only so far.
    pub(super) const HEADLESS: &'static [Tool<F>] = &[
        Tool {
            name: "open_document",
            title: "Open a file",
            description: "Headless only: opens a .knd, .docx or .md file as the document these tools work on. A .pdf is read as text into a new, unsaved document, to save under a new name. Fails if the current document has unsaved changes, unless discard_changes is true. In the Kernova window the user opens files.",
            properties: || {
                json!({
                    "path": { "type": "string", "description": "The file to open. A relative path is taken from the directory kernova mcp runs in." },
                    "discard_changes": { "type": "boolean", "description": "Drop unsaved changes to the current document. Defaults to false." },
                })
            },
            required: &["path"],
            hints: Hints::EDIT,
            reach: Reach::Headless,
            run: Run::Any(|_| Err(ToolError::new(IN_WINDOW))),
        },
        Tool {
            name: "new_document",
            title: "New document",
            description: "Headless only: starts a new, empty document. Fails if the current one has unsaved changes, unless discard_changes is true.",
            properties: || {
                json!({
                    "discard_changes": { "type": "boolean", "description": "Drop unsaved changes to the current document. Defaults to false." },
                })
            },
            required: &[],
            hints: Hints::EDIT,
            reach: Reach::Headless,
            run: Run::Any(|_| Err(ToolError::new(IN_WINDOW))),
        },
        Tool {
            name: "save_document",
            title: "Save the document",
            description: "Headless only: saves the document, to its file or to `path`. The format follows the extension: .knd keeps everything; .docx, .docm, .dotx and .dotm keep what the Word file it came from holds, also what Kernova does not show, and only .docm and .dotm hold macros; .md drops much of the formatting. Unless overwrite is true, refuses to replace another existing file, or the document's own file when opening it lost content Kernova could not import or another program has changed it since. In the Kernova window the user saves.",
            properties: || {
                json!({
                    "path": { "type": "string", "description": "Where to save. Omit to save to the file the document came from." },
                    "overwrite": { "type": "boolean", "description": "Replace an existing file other than the document's own, or its own despite what is said above. Defaults to false." },
                })
            },
            required: &[],
            hints: Hints::DESTRUCTIVE,
            reach: Reach::Headless,
            run: Run::Any(|_| Err(ToolError::new(IN_WINDOW))),
        },
    ];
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
