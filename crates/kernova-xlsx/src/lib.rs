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
mod vocab;

use kernova_ooxml::OpcError;
use kernova_sheet::Workbook;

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

/// Reads an XLSX file (or an XLSM file, without its macros) into a
/// workbook.
///
/// Content the model cannot hold, such as charts, pictures, comments,
/// conditional formatting or pivot tables, is dropped; each kind of loss
/// is reported once in [`ImportedWorkbook::warnings`]. Sheets are numbered
/// afresh from `ws1`. Formulas Kernova cannot evaluate keep the values the
/// file had.
pub fn import(bytes: &[u8]) -> Result<ImportedWorkbook, XlsxError> {
    import::import(bytes)
}

/// Writes a workbook as an XLSX file.
pub fn export(workbook: &Workbook) -> Result<Vec<u8>, XlsxError> {
    export::export(workbook, false)
}

/// Writes a workbook as an XLSM file, the kind that may hold macros:
/// Excel only opens a file named `.xlsm` if its content says so too.
pub fn export_macro_enabled(workbook: &Workbook) -> Result<Vec<u8>, XlsxError> {
    export::export(workbook, true)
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
