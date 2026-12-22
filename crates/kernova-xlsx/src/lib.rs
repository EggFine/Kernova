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

mod export;
mod import;
mod patch;
mod vocab;

use kernova_ooxml::OpcError;
use kernova_sheet::{SheetId, SourceFile, StyleId, Workbook};
use std::collections::HashMap;

/// A workbook read from an XLSX file, with notes on what could not be
/// carried over.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedWorkbook {
    pub workbook: Workbook,
    /// One line per kind of content that was dropped or approximated, for
    /// showing to the user, in Chinese like the rest of the interface.
    pub warnings: Vec<String>,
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
    /// The file's cell format of each style that has one.
    pub formats: HashMap<StyleId, u32>,
    /// Whether a digital signature was taken off: it was for the file as
    /// it was.
    pub signature_removed: bool,
}

/// Reads an XLSX or XLSM file into a workbook, which keeps the file as its
/// [source](Workbook::source).
///
/// Content the model cannot hold, such as charts, pictures, comments,
/// conditional formatting or pivot tables, does not show, and stays in the
/// source for [`export`] to write back; each kind is reported once in
/// [`ImportedWorkbook::warnings`]. Sheets are numbered afresh from `ws1`.
/// Formulas Kernova cannot evaluate keep the values the file had.
pub fn import(bytes: &[u8]) -> Result<ImportedWorkbook, XlsxError> {
    let read = import::import(bytes)?;
    let mut workbook = read.workbook;
    workbook.set_source(Some(SourceFile::new(bytes.to_vec())));
    Ok(ImportedWorkbook {
        workbook,
        warnings: read.warnings,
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
        let patched = patch::patch(workbook, source, Some(kind))?;
        return Ok(Exported {
            bytes: patched.bytes,
            ids: patched.ids,
            formats: patched.formats,
            signature_removed: patched.signature_removed,
        });
    }
    Ok(Exported {
        bytes: export::export(workbook, kind == FileKind::MacroWorkbook)?,
        ids: workbook.sheets().iter().map(|sheet| sheet.id()).collect(),
        formats: HashMap::new(),
        signature_removed: false,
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
