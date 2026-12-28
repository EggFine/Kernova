//! XLSX (Office Open XML SpreadsheetML) import and export for Kernova
//! workbooks.
//!
//! [`export`] writes a small, self-contained package that Microsoft Excel,
//! WPS Office and LibreOffice open without repair prompts: every sheet
//! with its cells, formulas (with the values Kernova calculated, and
//! `fullCalcOnLoad` so the reader recalculates), styles, merges, column
//! widths, row heights, frozen panes, hidden sheets and tab colours.
//! [`import`] reads workbooks written by those programs; what it has to
//! drop or approximate is reported as warnings, once for each kind of
//! loss. A workbook Kernova wrote reads back unchanged.

mod arrays;
mod chart_objects;
mod colors;
mod export;
mod import;
mod patch;
mod pivots;
mod table_objects;
mod visuals;
mod vocab;
mod xstring;

use kernova_ooxml::{OpcError, Package};
use kernova_sheet::{CellRef, SheetId, SourceFile, StyleId, Workbook};
use std::collections::HashMap;

/// A workbook read from an XLSX file, with notes on what is otherwise than
/// in the file.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedWorkbook {
    pub workbook: Workbook,
    /// One line per kind of content that Kernova shows otherwise than Excel
    /// does, for showing to the user, in Chinese like the rest of the
    /// interface. Saving changes none of it in the file.
    pub warnings: Vec<String>,
    /// What the file holds that Kernova does not show, such as `图表 2 个`.
    /// It stays in the file.
    pub kept: Vec<String>,
}

/// Why an XLSX file could not be read or written.
///
/// The messages are written for the person using Kernova, in Chinese like
/// the rest of the interface. Details from the ZIP and XML readers follow on
/// a second line.
#[derive(Debug, thiserror::Error)]
pub enum XlsxError {
    #[error("这个文件不是有效的 Excel 工作簿（.xlsx），可能已经损坏。\n详细信息：{0}")]
    Zip(#[from] zip::result::ZipError),
    /// The package is not an XLSX workbook. The message is a whole
    /// sentence.
    #[error("{0}")]
    Invalid(String),
    #[error("Excel 工作簿中的 {part} 部分格式有误，文件可能已经损坏。\n详细信息：{message}")]
    Xml { part: String, message: String },
    #[error("Excel 工作簿中的 {0} 部分太大，Kernova 无法打开。")]
    TooLarge(String),
    #[error("读写 Excel 工作簿时出错：{0}")]
    Io(#[from] std::io::Error),
    /// A file made to take the place of the one it came from is not right.
    #[error(
        "写出来的 Excel 文件没有通过 Kernova 的自查{}，所以没有存，原来的文件没有动。请先另存为 .kns，免得丢掉这次的改动。\n详细信息：{}",
        .0.told(),
        .0.detail
    )]
    Check(Fault),
}

/// What is wrong with a file that was not saved for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// The name of the sheet it is on, if it is on one.
    pub sheet: Option<String>,
    /// The first cell that says something else in the file.
    pub cell: Option<CellRef>,
    /// The part of the file, or what was found, for whoever looks into it.
    pub detail: String,
}

impl Fault {
    /// Where it is, to go on with after a sentence's subject.
    fn told(&self) -> String {
        match (&self.sheet, self.cell) {
            (Some(sheet), Some(cell)) => format!("：工作表“{sheet}”的 {cell} 读回来不一样"),
            (Some(sheet), None) => format!("：工作表“{sheet}”读回来不一样"),
            _ => String::new(),
        }
    }
}

impl From<OpcError> for XlsxError {
    fn from(error: OpcError) -> Self {
        match error {
            OpcError::Zip(error) => XlsxError::Zip(error),
            OpcError::Xml { part, message } => XlsxError::Xml { part, message },
            OpcError::TooLarge(part) => XlsxError::TooLarge(part),
            OpcError::Io(error) => XlsxError::Io(error),
        }
    }
}

/// The kinds of file this crate writes, which say of themselves what they
/// are: Excel refuses to open one whose name says something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// `.xlsx`, which holds no macros.
    Workbook,
    /// `.xlsm`, which may hold macros.
    MacroWorkbook,
}

/// A workbook written as a file, and what is needed to keep the file in
/// one of Kernova's own.
#[derive(Clone, Debug)]
pub struct Exported {
    pub bytes: Vec<u8>,
    /// The ids of the file's worksheets in the workbook, in its order.
    pub ids: Vec<SheetId>,
    /// The file's cell format of each style of which the file says more
    /// than the workbook, for [`Workbook::set_file_formats`].
    pub formats: HashMap<StyleId, u32>,
    /// The same for single cells: the file says more of one than its style
    /// is known to.
    pub cells: Vec<(SheetId, CellRef, u32)>,
    /// Whether a digital signature was taken off: it was for the file as
    /// it was.
    pub signature_removed: bool,
    /// The formulas whose values came out otherwise when the file was read
    /// back, though not for telling the time or going round in circles.
    /// The file shows what the workbook does, and Excel calculates it again
    /// when it opens it.
    pub unsettled: Vec<(SheetId, CellRef)>,
}

/// Reads an XLSX or XLSM file into a workbook, which keeps the file as its
/// [source](Workbook::source).
///
/// Content the model cannot hold, such as charts, pictures, comments,
/// conditional formatting or pivot tables, does not show, and stays in the
/// source for [`export`] to write back: see [`ImportedWorkbook::kept`]. Sheets are numbered afresh from `ws1`.
/// Formulas Kernova cannot evaluate keep the values the file had.
pub fn import(bytes: &[u8]) -> Result<ImportedWorkbook, XlsxError> {
    let read = import::import(bytes)?;
    let mut workbook = read.workbook;
    workbook.set_source(Some(SourceFile::new(bytes.to_vec())));
    Ok(ImportedWorkbook {
        workbook,
        warnings: read.warnings,
        kept: read.kept,
    })
}

/// Writes a workbook as an XLSX file: into its [source](Workbook::source)
/// if it has one, so that everything Kernova does not show stays, except
/// for macros, which such a file cannot hold.
pub fn export(workbook: &Workbook) -> Result<Vec<u8>, XlsxError> {
    Ok(export_as(workbook, FileKind::Workbook)?.bytes)
}

/// Writes a workbook as a file of a kind, as [`export`] does.
pub fn export_as(workbook: &Workbook, kind: FileKind) -> Result<Exported, XlsxError> {
    if let Some(source) = workbook.source() {
        return patch::patch(workbook, source, Some(kind));
    }
    Ok(Exported {
        bytes: chart_objects::fresh(
            workbook,
            export::export(workbook, kind == FileKind::MacroWorkbook)?,
        )?,
        ids: workbook.sheets().iter().map(|sheet| sheet.id()).collect(),
        formats: HashMap::new(),
        cells: Vec::new(),
        signature_removed: false,
        unsettled: Vec::new(),
    })
}

/// The workbook's [source](Workbook::source) with every edit since, for
/// one of Kernova's own files to keep what the workbook does not show.
/// `None` for a workbook that did not come from an Excel file.
pub fn export_source(workbook: &Workbook) -> Result<Option<Exported>, XlsxError> {
    let source = workbook.source();
    source
        .map(|source| patch::patch(workbook, source, None))
        .transpose()
}

/// Whether the file a workbook came from holds macros.
pub fn has_macros(workbook: &Workbook) -> bool {
    let Some(package) = workbook
        .source()
        .and_then(|source| Package::open(source.bytes()).ok())
    else {
        return false;
    };
    package.names().iter().any(|name| {
        let name = name.to_ascii_lowercase();
        name.ends_with("vbaproject.bin") || name.starts_with("xl/macrosheets/")
    })
}

/// Writes a workbook as an XLSM file, the kind that may hold macros; the
/// source's stay in it.
pub fn export_macro_enabled(workbook: &Workbook) -> Result<Vec<u8>, XlsxError> {
    Ok(export_as(workbook, FileKind::MacroWorkbook)?.bytes)
}

#[cfg(test)]
mod tests {
    use super::XlsxError;

    #[test]
    fn error_is_thread_safe() {
        fn assert_traits<E: std::error::Error + Send + Sync + 'static>() {}
        assert_traits::<XlsxError>();
    }
}
