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
mod package;
mod units;
mod vocab;
mod xml;

use kernova_document::{Document, Imported};

/// Why a DOCX file could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum DocxError {
    #[error("the file is not a valid ZIP package: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("the file is not a valid DOCX document: {0}")]
    Invalid(String),
    #[error("part {part} of the DOCX package is not well-formed XML: {message}")]
    Xml { part: String, message: String },
    #[error("part {0} of the DOCX package is too large")]
    TooLarge(String),
    #[error("could not read or write the DOCX package: {0}")]
    Io(#[from] std::io::Error),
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
