//! PPTX (Office Open XML PresentationML) import and export for Kernova
//! presentations.
//!
//! [`export`] writes a small, self-contained package, with Kernova's own
//! theme, slide master and one slide layout for each
//! [`Layout`](kernova_slides::Layout), that Microsoft PowerPoint, WPS
//! Office and LibreOffice open without repair prompts. [`import`] reads
//! presentations written by those programs: slides in order, their shapes,
//! pictures, tables and text, placeholders that take their place from the
//! slide layout or master, groups (flattened into the shapes they hold),
//! speaker notes, solid backgrounds and hidden slides. What it has to drop
//! or approximate is reported as warnings, once for each kind of loss.
//!
//! The model keeps no slide master, and export writes Kernova's. So that
//! imported placeholder text keeps its look, import gives each paragraph
//! and run what the file's layout and master styles would give it (size,
//! fonts, colour, bold, italic, alignment, bullets) wherever Kernova's
//! master would give something else. A file Kernova wrote reads back
//! unchanged.

mod export;
mod import;
mod units;
mod vocab;

use kernova_ooxml::{OpcError, package, xml};
use kernova_slides::{Presentation, SourceFile};

/// A presentation read from a PPTX file, with notes on what could not be
/// carried over.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedPresentation {
    pub presentation: Presentation,
    /// One line per kind of content that Kernova shows otherwise than
    /// PowerPoint does, for showing to the user, in Chinese like the rest of
    /// the interface. Saving changes none of it in the file.
    pub warnings: Vec<String>,
    /// What the file holds that Kernova does not show, such as `图表 2 个`.
    /// It stays in the file.
    pub kept: Vec<String>,
}

/// Why a PPTX file could not be read or written.
///
/// The messages are written for the person using Kernova, in Chinese like
/// the rest of the interface. Details from the ZIP and XML readers follow on
/// a second line.
#[derive(Debug, thiserror::Error)]
pub enum PptxError {
    #[error("这个文件不是有效的 PowerPoint 演示文稿（.pptx），可能已经损坏。\n详细信息：{0}")]
    Zip(#[from] zip::result::ZipError),
    /// The package is not a PPTX presentation. The message is a whole
    /// sentence.
    #[error("{0}")]
    Invalid(String),
    #[error("PowerPoint 演示文稿中的 {part} 部分格式有误，文件可能已经损坏。\n详细信息：{message}")]
    Xml { part: String, message: String },
    #[error("PowerPoint 演示文稿中的 {0} 部分太大，Kernova 无法打开。")]
    TooLarge(String),
    #[error("读写 PowerPoint 演示文稿时出错：{0}")]
    Io(#[from] std::io::Error),
}

impl From<OpcError> for PptxError {
    fn from(error: OpcError) -> Self {
        match error {
            OpcError::Zip(error) => PptxError::Zip(error),
            OpcError::Xml { part, message } => PptxError::Xml { part, message },
            OpcError::TooLarge(part) => PptxError::TooLarge(part),
            OpcError::Io(error) => PptxError::Io(error),
        }
    }
}

/// Reads a PPTX file into a presentation.
///
/// Content the model cannot hold, such as charts, SmartArt, animations or
/// the slide master's own design, is dropped or approximated; each kind of
/// loss is reported once in [`ImportedPresentation::warnings`]. Slides and
/// shapes are numbered afresh from 1.
pub fn import(bytes: &[u8]) -> Result<ImportedPresentation, PptxError> {
    let read = import::import(&SourceFile::new(bytes.to_vec()))?;
    Ok(ImportedPresentation {
        presentation: read.presentation,
        warnings: read.warnings,
        kept: read.kept,
    })
}

/// Writes a presentation as a PPTX file. Picture data no shape shows is
/// left out.
pub fn export(presentation: &Presentation) -> Result<Vec<u8>, PptxError> {
    export::export(presentation)
}

#[cfg(test)]
mod tests {
    use super::PptxError;

    #[test]
    fn error_is_thread_safe() {
        fn assert_traits<E: std::error::Error + Send + Sync + 'static>() {}
        assert_traits::<PptxError>();
    }
}
