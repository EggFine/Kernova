//! What is particular to each kind of file when `kernova mcp` opens, edits
//! and saves it without a window.

use crate::agent;
use crate::tools::{File, PreparedEdit, PresentationSelection, WorkbookSelection};
use kernova_document::{Document, Origin, Range};
use kernova_format::{
    Format, FormatError, PresentationFormat, WorkbookFormat, presentation, workbook,
};
use kernova_history::Undoable;
use kernova_sheet::Workbook;
use kernova_slides::Presentation;
use serde_json::{Value, json};
use std::io::Read as _;
use std::path::Path;

/// What a saved PowerPoint or Excel file no longer has.
const UNSIGNED: &str =
    "The file was digitally signed; the signature no longer holds and was removed.";

/// A kind of file that is opened and saved without a window.
pub(super) trait OnDisk: File {
    /// The formats it is saved in.
    type Format: Copy;
    /// A change to it, for undoing.
    type Transaction: Undoable<Content = Self, Error = Self::EditError>;

    /// The format that keeps everything.
    const NATIVE: Self::Format;
    /// The extensions an agent can save it under, as a message lists them.
    const EXTENSIONS: &'static str;
    /// A path such as an agent could give.
    const EXAMPLE: &'static str;

    /// A new one, as the window starts it.
    fn blank() -> Self;
    /// What the tools take for selected, there being nobody to select
    /// anything: the start.
    fn selected(&self) -> Self::Selection;
    /// What it holds, in a word and a value, for the answer that it is open.
    fn outline(&self) -> (&'static str, Value);
    /// Makes an edit of the agent of that name.
    fn edit_for_agent(
        &mut self,
        edit: PreparedEdit<Self>,
        agent: &str,
    ) -> Result<(Value, Self::Transaction), Self::EditError>;

    fn format_of(path: &Path) -> Option<Self::Format>;
    /// The extension a format is known by, without its dot.
    fn extension(format: Self::Format) -> &'static str;
    fn read(path: &Path) -> Result<Read<Self>, FormatError>;
    /// Saves it, and says what the agent should know the file does not hold.
    fn write(&self, path: &Path, format: Self::Format) -> Result<Vec<String>, FormatError>;
}

/// Keep the source extension for the client even if the document must
/// be saved under a new name.
pub(super) enum Source<T> {
    Writable(T),
    Imported(&'static str),
}

/// A file read from disk.
pub(super) struct Read<F: OnDisk> {
    pub(super) content: F,
    pub(super) source: Source<F::Format>,
    /// What is otherwise than in the file.
    pub(super) warnings: Vec<String>,
    /// Of that, what saving over the file would lose.
    pub(super) dropped: Vec<String>,
    /// What the file holds that Kernova does not show, and keeps.
    pub(super) not_shown: Vec<String>,
    pub(super) note: Option<&'static str>,
}

impl OnDisk for Document {
    type Format = Format;
    type Transaction = kernova_document::Transaction;

    const NATIVE: Format = Format::Native;
    const EXTENSIONS: &'static str = ".knd, .docx, .docm, .dotx, .dotm or .md";
    const EXAMPLE: &'static str = "report.docx";

    fn blank() -> Self {
        Document::new()
    }

    fn selected(&self) -> Range {
        Range::collapsed(self.start())
    }

    fn outline(&self) -> (&'static str, Value) {
        ("paragraphs", json!(self.blocks().len()))
    }

    fn edit_for_agent(
        &mut self,
        edit: PreparedEdit<Self>,
        agent: &str,
    ) -> Result<(Value, Self::Transaction), Self::EditError> {
        self.edit_by(Origin::Mcp, agent::stamp(agent), |tx| edit.apply(tx))
    }

    fn format_of(path: &Path) -> Option<Format> {
        Format::from_path(path).filter(|format| format.can_save())
    }

    fn extension(format: Format) -> &'static str {
        format.extension()
    }

    /// PDFs and binary Word files open as new, unsaved documents.
    fn read(path: &Path) -> Result<Read<Self>, FormatError> {
        let (format, imported) = if is_pdf(path) {
            (None, kernova_format::import_pdf(&std::fs::read(path)?)?)
        } else {
            let (format, imported) = kernova_format::open(path)?;
            (Some(format), imported)
        };
        let source = match format {
            None => Source::Imported("pdf"),
            Some(format) if !format.can_save() => Source::Imported(format.extension()),
            Some(format) => Source::Writable(format),
        };
        let dropped = match source {
            Source::Writable(format) => format.lost_on_saving(&imported.warnings),
            Source::Imported(_) => Vec::new(),
        };
        let note = match format {
            None => Some(
                "The PDF's text was read into a new, unsaved document. Save it with save_document and a .knd, .docx or .md path.",
            ),
            Some(Format::Doc) => Some(
                "Imported a Word 97–2003 document. Check the layout and save with a new .docx, .knd or .md path. Macros are not imported.",
            ),
            Some(_) if !imported.kept.is_empty() => Some(
                "What is listed in `not_shown` is in the file but not in this document. Saving as .docx or .knd keeps it.",
            ),
            Some(_) => None,
        };
        Ok(Read {
            content: imported.document,
            source,
            dropped,
            warnings: imported.warnings,
            not_shown: imported.kept,
            note,
        })
    }

    fn write(&self, path: &Path, format: Format) -> Result<Vec<String>, FormatError> {
        let loses_macros = kernova_format::loses_macros(path, format, self);
        let saved = kernova_format::save(path, format, self)?;
        let mut notes = Vec::new();
        if !format.is_lossless() {
            notes.push(
                "This format cannot hold all of Kernova's formatting; save as .knd to keep everything."
                    .to_owned(),
            );
        }
        if loses_macros {
            notes.push("The macros are left out: only .docm and .dotm files can hold them.".into());
        }
        if saved.signature_removed {
            notes.push(
                "The digital signature is left out: it was for the file before its changes.".into(),
            );
        }
        if let Some(what) = saved.look_lost {
            notes.push(format!(
                "All of the content is in the file, but some formatting will look different when it is opened again ({what}); save as .knd to keep everything."
            ));
        }
        Ok(notes)
    }
}

impl OnDisk for Workbook {
    type Format = WorkbookFormat;
    type Transaction = kernova_sheet::Transaction;

    const NATIVE: WorkbookFormat = WorkbookFormat::Native;
    const EXTENSIONS: &'static str = ".kns, .xlsx, .xlsm or .csv";
    const EXAMPLE: &'static str = "budget.xlsx";

    fn blank() -> Self {
        Workbook::new()
    }

    fn selected(&self) -> WorkbookSelection {
        WorkbookSelection::cell(self.active(), Default::default())
    }

    fn outline(&self) -> (&'static str, Value) {
        let names = self.sheets().iter().take(200).map(|sheet| sheet.name());
        ("sheets", json!(names.collect::<Vec<_>>()))
    }

    fn edit_for_agent(
        &mut self,
        edit: PreparedEdit<Self>,
        _: &str,
    ) -> Result<(Value, Self::Transaction), Self::EditError> {
        self.edit(Origin::Mcp, |tx| edit.apply(tx))
    }

    fn format_of(path: &Path) -> Option<WorkbookFormat> {
        WorkbookFormat::from_path(path)
    }

    fn extension(format: WorkbookFormat) -> &'static str {
        format.extension()
    }

    fn read(path: &Path) -> Result<Read<Self>, FormatError> {
        let (format, imported) = workbook::open(path)?;
        Ok(Read {
            content: imported.workbook,
            source: Source::Writable(format),
            dropped: guessed(WorkbookFormat::from_path(path), &imported.warnings),
            warnings: imported.warnings,
            not_shown: imported.kept,
            note: None,
        })
    }

    fn write(&self, path: &Path, format: WorkbookFormat) -> Result<Vec<String>, FormatError> {
        let saved = workbook::save(path, format, self)?;
        let mut notes = Vec::new();
        if format == WorkbookFormat::Csv && workbook::loses_in_csv(self) {
            let shown = self.sheet(self.active()).map(|sheet| sheet.name());
            notes.push(format!(
                "A CSV file holds only the values on one sheet, here {:?}: no formulas, formats or other sheets. Save as .xlsx or .kns too to keep them.",
                shown.unwrap_or_default()
            ));
        }
        if workbook::loses_macros(path, format, self) {
            notes.push(
                "The workbook has macros, which are not in this file; save as .xlsm to keep them."
                    .into(),
            );
        }
        if saved.signature_removed {
            notes.push(UNSIGNED.into());
        }
        Ok(notes)
    }
}

impl OnDisk for Presentation {
    type Format = PresentationFormat;
    type Transaction = kernova_slides::Transaction;

    const NATIVE: PresentationFormat = PresentationFormat::Native;
    const EXTENSIONS: &'static str = ".knp, .pptx, .pptm, .ppsx or .ppsm";
    const EXAMPLE: &'static str = "pitch.pptx";

    fn blank() -> Self {
        presentation::blank()
    }

    fn selected(&self) -> PresentationSelection {
        let first = self.slides().first().map(|slide| slide.id);
        PresentationSelection::new(first, Vec::new())
    }

    fn outline(&self) -> (&'static str, Value) {
        ("slides", json!(self.slides().len()))
    }

    fn edit_for_agent(
        &mut self,
        edit: PreparedEdit<Self>,
        _: &str,
    ) -> Result<(Value, Self::Transaction), Self::EditError> {
        self.edit(Origin::Mcp, |tx| edit.apply(tx))
    }

    fn format_of(path: &Path) -> Option<PresentationFormat> {
        PresentationFormat::from_path(path)
    }

    fn extension(format: PresentationFormat) -> &'static str {
        format.extension()
    }

    fn read(path: &Path) -> Result<Read<Self>, FormatError> {
        let (format, imported) = presentation::open(path)?;
        Ok(Read {
            content: imported.presentation,
            source: Source::Writable(format),
            dropped: guessed(PresentationFormat::from_path(path), &imported.warnings),
            warnings: imported.warnings,
            not_shown: imported.kept,
            note: None,
        })
    }

    fn write(&self, path: &Path, format: PresentationFormat) -> Result<Vec<String>, FormatError> {
        let saved = presentation::save(path, format, self)?;
        let mut notes = Vec::new();
        if presentation::loses_macros(path, format, self) {
            notes.push(
                "The presentation has macros, which are not in this file; save as .pptm to keep them."
                    .into(),
            );
        }
        if saved.signature_removed {
            notes.push(UNSIGNED.into());
        }
        Ok(notes)
    }
}

/// What saving over a workbook's or a presentation's own file loses. They
/// take along all it holds, so that is only the format it was in, if that
/// had to be guessed: the first warning then.
fn guessed<T>(by_name: Option<T>, warnings: &[String]) -> Vec<String> {
    match by_name {
        Some(_) => Vec::new(),
        None => warnings.first().cloned().into_iter().collect(),
    }
}

/// Whether a file is a PDF, by its extension or its first bytes.
fn is_pdf(path: &Path) -> bool {
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
    {
        return true;
    }
    let mut start = [0; 5];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut start))
        .is_ok()
        && &start == b"%PDF-"
}
