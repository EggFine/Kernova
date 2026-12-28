//! DOCX (Office Open XML WordprocessingML) import and export for Kernova
//! documents.
//!
//! [`export`] writes a small, self-contained package that Microsoft Word,
//! WPS Office and LibreOffice open without repair prompts. [`import`] reads
//! documents written by those programs, including the style ids and
//! localized style names that Chinese-locale Word and WPS write, and reports
//! what it had to drop or approximate as warnings.

mod anchor;
mod equation;
mod export;
mod figures;
mod groups;
mod import;
mod patch;
mod theme;
mod units;
mod vocab;

use kernova_document::{Document, Imported, SourceFile};
use kernova_ooxml::{OpcError, package, xml};

/// A drawing fragment for a picture whose relationship belongs to the
/// caller's package, used by the legacy Word converter.
pub fn picture_drawing(
    image: &kernova_document::InlineImage,
    rel: &str,
    name: &str,
    id: u32,
    outline: Option<&kernova_document::WrapPolygon>,
) -> String {
    let mut writer = xml::Writer::fragment();
    export::write_picture(&mut writer, image, rel, name, id, None, outline);
    writer.finish()
}

/// Emit a native numbering definition in the namespace of the caller's
/// numbering part. Used when repairing a converted Word binary document.
pub fn list_definition(list: &kernova_document::ListDef, id: usize) -> String {
    let mut w = xml::Writer::fragment();
    export::write_list(&mut w, list, id, 0x4B4E_0000 + (id & 0xffff));
    w.finish()
}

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
    /// A file made to take the place of the one it came from is not right.
    /// The message says where.
    #[error(
        "写出来的 Word 文件没有通过 Kernova 的自查，所以没有存，原来的文件没有动。请先另存为 .knd，免得丢掉这次的改动。\n详细信息：{0}"
    )]
    Check(String),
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

/// The kinds of file this crate writes, which say of themselves what they
/// are: Word refuses to open one whose name says something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// `.docx`, which holds no macros.
    Document,
    /// `.docm`, which may hold macros.
    MacroDocument,
    /// `.dotx`: opening it starts a new document.
    Template,
    /// `.dotm`, a template that may hold macros.
    MacroTemplate,
}

impl FileKind {
    pub(crate) fn content_type(self) -> &'static str {
        match self {
            FileKind::Document => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
            }
            FileKind::MacroDocument => "application/vnd.ms-word.document.macroEnabled.main+xml",
            FileKind::Template => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml"
            }
            FileKind::MacroTemplate => {
                "application/vnd.ms-word.template.macroEnabledTemplate.main+xml"
            }
        }
    }

    /// Whether a file of the kind may hold macros.
    pub fn has_macros(self) -> bool {
        matches!(self, FileKind::MacroDocument | FileKind::MacroTemplate)
    }
}

/// A document written as a file, and what happened to the file it came from.
#[derive(Clone, Debug)]
pub struct Exported {
    pub bytes: Vec<u8>,
    /// Whether a digital signature was taken off: it was for the file as
    /// it was.
    pub signature_removed: bool,
    /// Something of what the document sets looks otherwise in the file, though
    /// all that it says is there: what, and where, in the file's own terms.
    pub look_lost: Option<String>,
}

/// Reads a DOCX file into a document, which keeps the file as its
/// [source](Document::source).
///
/// Content the document model cannot hold, such as charts or footnotes,
/// does not show, or shows as a card in its place, and stays in the source for [`export`] to write back: see
/// [`Imported::kept`].
pub fn import(bytes: &[u8]) -> Result<Imported, DocxError> {
    let read = import::read(bytes, false)?;
    let mut document = read.document;
    document.set_source(Some(SourceFile::new(bytes.to_vec())));
    Ok(Imported {
        document,
        warnings: read.warnings,
        kept: read.kept,
    })
}

/// Writes a document as a DOCX file: into its [source](Document::source) if
/// it has one, so that everything Kernova does not show stays, except for
/// macros, which such a file cannot hold.
pub fn export(doc: &Document) -> Result<Vec<u8>, DocxError> {
    Ok(export_as(doc, FileKind::Document)?.bytes)
}

/// Writes a document as a file of a kind, as [`export`] does.
pub fn export_as(doc: &Document, kind: FileKind) -> Result<Exported, DocxError> {
    if let Some(source) = doc.source() {
        return Ok(patch::patch(doc, source, Some(kind))?.0);
    }
    Ok(Exported {
        bytes: export::export(doc, kind)?,
        signature_removed: false,
        look_lost: None,
    })
}

/// The document's [source](Document::source) with every edit since, for one
/// of Kernova's own files to keep what the document does not show, and the
/// numbers that its parts have in the document, for
/// [`SourceFile::with_ids`]. `None` for a document that did not come from a
/// Word file.
pub fn export_source(doc: &Document) -> Result<Option<(Exported, Vec<u64>)>, DocxError> {
    let Some(source) = doc.source() else {
        return Ok(None);
    };
    patch::patch(doc, source, None).map(Some)
}

/// How many tracked changes there are in the file a document came from that
/// Kernova has no place for, such as those to the cells of a table or the
/// settings of a section. They stay in the file as they are, so nobody can
/// accept or reject them here.
pub fn kept_changes(doc: &Document) -> usize {
    let read = doc
        .source()
        .map(|source| import::read(source.bytes(), false));
    read.map_or(0, |read| read.map_or(0, |read| read.kept_changes))
}

/// Whether the file a document came from holds macros.
pub fn has_macros(doc: &Document) -> bool {
    let package = doc
        .source()
        .and_then(|source| package::Package::open(source.bytes()).ok());
    package.is_some_and(|package| {
        let mut names = package.names().iter();
        names.any(|name| name.to_ascii_lowercase().ends_with("vbaproject.bin"))
    })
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
