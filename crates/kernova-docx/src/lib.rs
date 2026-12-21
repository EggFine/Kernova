//! DOCX (Office Open XML WordprocessingML) import and export for Kernova
//! documents.
//!
//! [`export`] writes a small, self-contained package that Microsoft Word,
//! WPS Office and LibreOffice open without repair prompts. [`import`] reads
//! documents written by those programs, including the style ids and
//! localized style names that Chinese-locale Word and WPS write, and reports
//! what it had to drop or approximate as warnings.

mod export;
mod import;
mod units;
mod vocab;

use kernova_document::{Document, Imported};
use kernova_ooxml::{OpcError, package, xml};

/// Why a DOCX file could not be read or written.
///
/// The messages are written for the person using Kernova, in Chinese like
/// the rest of the interface. Details from the ZIP and XML readers follow on
/// a second line.
#[derive(Debug, thiserror::Error)]
pub enum DocxError {
    #[error("这个文件不是有效的 Word 文档（.docx），可能已经损坏。\n详细信息：{0}")]
    Zip(#[from] zip::result::ZipError),
    /// The package is not a DOCX document. The message is a whole sentence.
    #[error("{0}")]
    Invalid(String),
    #[error("Word 文档中的 {part} 部分格式有误，文件可能已经损坏。\n详细信息：{message}")]
    Xml { part: String, message: String },
    #[error("Word 文档中的 {0} 部分太大，Kernova 无法打开。")]
    TooLarge(String),
    #[error("读写 Word 文档时出错：{0}")]
    Io(#[from] std::io::Error),
}

impl From<OpcError> for DocxError {
    fn from(error: OpcError) -> Self {
        match error {
            OpcError::Zip(error) => DocxError::Zip(error),
            OpcError::Xml { part, message } => DocxError::Xml { part, message },
            OpcError::TooLarge(part) => DocxError::TooLarge(part),
            OpcError::Io(error) => DocxError::Io(error),
        }
    }
}

/// Reads a DOCX file into a document.
///
/// Content the document model cannot hold, such as tables, images or
/// headers, is dropped or flattened; each kind of loss is reported once in
/// [`Imported::warnings`].
pub fn import(bytes: &[u8]) -> Result<Imported, DocxError> {
    import::import(bytes)
}

/// Writes a document as a DOCX file.
pub fn export(doc: &Document) -> Result<Vec<u8>, DocxError> {
    export::export(doc)
}

#[cfg(test)]
mod tests {
    use super::DocxError;

    #[test]
    fn error_is_thread_safe() {
        fn assert_traits<E: std::error::Error + Send + Sync + 'static>() {}
        assert_traits::<DocxError>();
    }
}
