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

mod builds;
mod diagrams;
mod export;
mod import;
mod native;
mod patch;
mod transition;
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
    /// A file made to take the place of the one it came from is not right.
    /// The message says where.
    #[error(
        "写出来的 PowerPoint 文件没有通过 Kernova 的自查，所以没有存，原来的文件没有动。请先另存为 .knp，免得丢掉这次的改动。\n详细信息：{0}"
    )]
    Check(String),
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

/// The kinds of file this crate writes, which say of themselves what they
/// are: PowerPoint refuses to open one whose name says something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// `.pptx`, which holds no macros.
    Presentation,
    /// `.pptm`, which may hold macros.
    MacroPresentation,
    /// `.ppsx`: opening it starts the show.
    Show,
    /// `.ppsm`, a show that may hold macros.
    MacroShow,
}

impl FileKind {
    pub(crate) fn content_type(self) -> &'static str {
        match self {
            FileKind::Presentation => vocab::CT_PRESENTATION,
            FileKind::MacroPresentation => {
                "application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml"
            }
            FileKind::Show => {
                "application/vnd.openxmlformats-officedocument.presentationml.slideshow.main+xml"
            }
            FileKind::MacroShow => "application/vnd.ms-powerpoint.slideshow.macroEnabled.main+xml",
        }
    }

    /// Whether a file of the kind may hold macros.
    pub fn has_macros(self) -> bool {
        matches!(self, FileKind::MacroPresentation | FileKind::MacroShow)
    }
}

/// A presentation written as a file, and what happened to the file it came
/// from.
#[derive(Clone, Debug)]
pub struct Exported {
    pub bytes: Vec<u8>,
    /// Whether a digital signature was taken off: it was for the file as
    /// it was.
    pub signature_removed: bool,
    /// Something of what the presentation sets looks otherwise in the file, though
    /// all that it says is there: what, and where, in the file's own terms.
    pub look_lost: Option<String>,
}

/// Reads a PPTX file into a presentation, which keeps the file as its
/// [source](Presentation::source).
///
/// Content the model cannot hold, such as charts, animations or the slide
/// master's own design, does not show, or shows as a card in its place, and
/// stays in the source for [`export`] to write back: see
/// [`ImportedPresentation::kept`]. Slides and shapes are numbered afresh
/// from 1.
pub fn import(bytes: &[u8]) -> Result<ImportedPresentation, PptxError> {
    let read = import::import(&SourceFile::new(bytes.to_vec()))?;
    Ok(ImportedPresentation {
        presentation: read.presentation,
        warnings: read.warnings,
        kept: read.kept,
    })
}

/// Writes a presentation as a PPTX file: into its
/// [source](Presentation::source) if it has one, so that everything Kernova
/// does not show stays, except for macros, which such a file cannot hold.
/// Picture data no shape shows is left out.
pub fn export(presentation: &Presentation) -> Result<Vec<u8>, PptxError> {
    Ok(export_as(presentation, FileKind::Presentation)?.bytes)
}

/// Writes a presentation as a file of a kind, as [`export`] does.
pub fn export_as(presentation: &Presentation, kind: FileKind) -> Result<Exported, PptxError> {
    if let Some(source) = presentation.source() {
        return patch::patch(presentation, source, Some(kind));
    }
    Ok(Exported {
        bytes: export::export(presentation, kind)?,
        signature_removed: false,
        look_lost: None,
    })
}

/// The presentation's [source](Presentation::source) with every edit since,
/// for one of Kernova's own files to keep what the presentation does not
/// show. Its slides and shapes are those of the presentation, in order.
/// `None` for a presentation that did not come from a PowerPoint file.
pub fn export_source(presentation: &Presentation) -> Result<Option<Exported>, PptxError> {
    let source = presentation.source();
    source
        .map(|source| patch::patch(presentation, source, None))
        .transpose()
}

/// Whether the file a presentation came from holds macros.
pub fn has_macros(presentation: &Presentation) -> bool {
    let package = presentation
        .source()
        .and_then(|source| package::Package::open(source.bytes()).ok());
    package.is_some_and(|package| {
        package
            .names()
            .iter()
            .any(|name| name.to_ascii_lowercase().ends_with("vbaproject.bin"))
    })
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
