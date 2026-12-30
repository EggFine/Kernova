//! Reading and writing Kernova's files: documents in its own `.knd`
//! format, DOC, DOCX and Markdown, spreadsheets ([`workbook`]) in `.kns`, XLSX
//! and CSV, and presentations ([`presentation`]) in `.knp` and PPTX.
//! PDF text ([`import_pdf`]) can be imported.
//!
//! [`open`] and [`save`] pick a document's format from the file name;
//! [`import`] and [`export`] work on bytes in a given [`Format`].
//! [`FileKind::detect`] tells which of the three kinds a file holds.

mod legacy_word;
pub mod native;
pub mod presentation;
mod stamp;
pub mod workbook;

pub use kernova_document::Imported;
pub use kernova_docx::DocxError;
pub use kernova_pdf::PdfError;
pub use kernova_pptx::{ImportedPresentation, PptxError};
pub use kernova_sheet::csv::CsvError;
pub use kernova_xlsx::{Fault as XlsxFault, ImportedWorkbook, XlsxError};
pub use native::{NativeError, PackageKind};
pub use presentation::PresentationFormat;
pub use stamp::FileStamp;
pub use workbook::WorkbookFormat;

use kernova_document::{Document, View};
use kernova_markdown::ImageLink;
use kernova_ooxml::OfficeKind;
pub use kernova_ooxml::cards::Card;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// A document format Kernova reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// Kernova's own format; keeps everything.
    Native,
    /// Word's Office Open XML format. A `.docm` may hold macros, which are
    /// kept but never run, and `.dotx` and `.dotm` are templates.
    Docx,
    /// Binary Word 97–2003.
    Doc,
    /// CommonMark with the GitHub extensions; keeps structure and basic
    /// formatting.
    Markdown,
    /// Raw editor sessions only. Excluded from the document conversion formats.
    Text,
}

impl Format {
    pub const ALL: [Format; 4] = [Format::Native, Format::Docx, Format::Doc, Format::Markdown];

    /// Whether Kernova can write this format as well as read it.
    pub fn can_save(self) -> bool {
        true
    }

    /// The extension new files get, without a dot.
    pub fn extension(self) -> &'static str {
        self.extensions()[0]
    }

    /// Every extension recognized as this format, without dots.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::Native => &["knd"],
            Format::Docx => &["docx", "docm", "dotx", "dotm"],
            Format::Doc => &["doc"],
            Format::Text => &["txt"],
            Format::Markdown => &["md", "markdown"],
        }
    }

    /// The format with this extension, ignoring case and a leading dot.
    pub fn from_extension(extension: &str) -> Option<Format> {
        let extension = extension.strip_prefix('.').unwrap_or(extension);
        Format::ALL.into_iter().find(|format| {
            format
                .extensions()
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
    }

    /// The format of a file, judged by its extension.
    pub fn from_path(path: &Path) -> Option<Format> {
        Format::from_extension(path.extension()?.to_str()?)
    }

    /// The format of a file, judged by its content: a Kernova package, a
    /// Word file (DOCX or binary DOC), or UTF-8 text (Markdown). Excel
    /// workbooks and PowerPoint presentations are none of these.
    pub fn sniff(bytes: &[u8]) -> Option<Format> {
        if legacy_word::is_word(bytes) {
            return Some(Format::Doc);
        }
        if !bytes.starts_with(b"PK\x03\x04") {
            return std::str::from_utf8(bytes)
                .is_ok()
                .then_some(Format::Markdown);
        }
        if native::sniff(bytes) == Some(PackageKind::Document) {
            Some(Format::Native)
        } else if kernova_ooxml::office_kind(bytes) == Some(OfficeKind::Word) {
            Some(Format::Docx)
        } else {
            None
        }
    }

    /// The name shown to the user.
    pub fn name(self) -> &'static str {
        match self {
            Format::Native => "Kernova Document",
            Format::Docx => "Word Document",
            Format::Doc => "Word 97–2003 Document",
            Format::Text => "纯文本",
            Format::Markdown => "Markdown",
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            Format::Native => native::MIME_TYPE,
            Format::Doc => "application/msword",
            Format::Docx => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
            }
            Format::Text => "text/plain",
            Format::Markdown => "text/markdown",
        }
    }

    /// What saving over a file of this format loses of it, from what was
    /// told when it was read: a Word file takes along what Kernova does not
    /// show, Markdown and a damaged `.knd` do not.
    pub fn lost_on_saving(self, warnings: &[String]) -> Vec<String> {
        match self {
            Format::Docx => Vec::new(),
            Format::Native | Format::Text | Format::Markdown | Format::Doc => warnings.to_vec(),
        }
    }

    /// Whether saving in this format keeps everything in the document. What
    /// a Word file could not hold after all, [`save`] tells.
    pub fn is_lossless(self) -> bool {
        matches!(self, Format::Native | Format::Docx)
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Why a document could not be read or written. The messages are written
/// for the person using Kernova.
#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error(transparent)]
    Native(#[from] NativeError),
    #[error(transparent)]
    Docx(#[from] DocxError),
    #[error("无法导入 Word 97–2003 文档（.doc）。{0}")]
    LegacyWord(&'static str),
    #[error("无法写入 Word 97–2003 文档（.doc）。{0}")]
    WriteDoc(&'static str),
    #[error("保存格式和目标文件的扩展名不匹配。请用 .doc 保存 Word 97–2003 文档。")]
    WrongDocTarget,
    #[error("写入期间原文件已变化，请核对后再保存。")]
    Changed,
    #[error(transparent)]
    Xlsx(#[from] XlsxError),
    #[error(transparent)]
    Csv(#[from] CsvError),
    #[error(transparent)]
    Pptx(#[from] PptxError),
    #[error(transparent)]
    Pdf(#[from] PdfError),
    #[error(
        "Kernova 无法识别“{}”的格式。可以打开的有 Kernova 文档（.knd）、Word 文档（.docx、.doc）和 Markdown（.md）。",
        file_name(.0)
    )]
    UnknownFormat(PathBuf),
    /// A spreadsheet or a presentation, opened as a document.
    #[error(
        "“{}”是 {}，不是文档。可以作为文档打开的有 Kernova 文档（.knd）、Word 文档（.docx、.doc）和 Markdown（.md）。",
        file_name(.0),
        .1
    )]
    NotADocument(PathBuf, &'static str),
    /// A file that is not a spreadsheet, opened as one.
    #[error(
        "Kernova 无法把“{}”作为表格打开。可以打开的有 Kernova 表格（.kns）、Excel 工作簿（.xlsx）和 CSV（.csv）。",
        file_name(.0)
    )]
    NotAWorkbook(PathBuf),
    /// A file that is not a presentation, opened as one.
    #[error(
        "Kernova 无法把“{}”作为演示文稿打开。可以打开的有 Kernova 演示文稿（.knp）和 PowerPoint 演示文稿（.pptx）。",
        file_name(.0)
    )]
    NotAPresentation(PathBuf),
    /// The file to save over is read-only.
    #[error("“{}”是只读文件，Kernova 没有覆盖它。请另存为其他文件，或先取消它的只读属性。", file_name(.0))]
    ReadOnly(PathBuf),
    #[error("{}", describe_io(.0))]
    Io(#[from] io::Error),
}

/// Which of Kernova's three kinds of file a file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileKind {
    /// A document: `.knd`, `.docx`, `.doc`, `.md`, or the text of a PDF.
    Document,
    /// A spreadsheet: `.kns`, `.xlsx`, `.xlsm` or `.csv`.
    Workbook,
    /// A presentation: `.knp` or `.pptx`.
    Presentation,
}

impl FileKind {
    /// The kind of a file, judged by its extension, or by its content when
    /// the extension is not one Kernova knows. PDFs count as documents,
    /// since Kernova reads their text.
    pub fn detect(path: &Path, bytes: &[u8]) -> Option<FileKind> {
        FileKind::from_path(path).or_else(|| FileKind::sniff(bytes))
    }

    /// The kind of a file, judged by its extension.
    pub fn from_path(path: &Path) -> Option<FileKind> {
        let extension = path.extension()?.to_str()?;
        if Format::from_extension(extension).is_some() || extension.eq_ignore_ascii_case("pdf") {
            Some(FileKind::Document)
        } else if WorkbookFormat::from_extension(extension).is_some() {
            Some(FileKind::Workbook)
        } else if PresentationFormat::from_extension(extension).is_some() {
            Some(FileKind::Presentation)
        } else {
            None
        }
    }

    /// The kind of a file, judged by its content.
    pub fn sniff(bytes: &[u8]) -> Option<FileKind> {
        if let Some(kind) = native::sniff(bytes) {
            return Some(match kind {
                PackageKind::Document => FileKind::Document,
                PackageKind::Spreadsheet => FileKind::Workbook,
                PackageKind::Presentation => FileKind::Presentation,
            });
        }
        match kernova_ooxml::office_kind(bytes) {
            Some(OfficeKind::Word) => Some(FileKind::Document),
            Some(OfficeKind::Excel) => Some(FileKind::Workbook),
            Some(OfficeKind::PowerPoint) => Some(FileKind::Presentation),
            None if bytes.starts_with(b"%PDF-") => Some(FileKind::Document),
            None => Format::sniff(bytes).map(|_| FileKind::Document),
        }
    }

    /// The name shown to the user.
    pub fn name(self) -> &'static str {
        match self {
            FileKind::Document => "文档",
            FileKind::Workbook => "表格",
            FileKind::Presentation => "演示文稿",
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// What went wrong reading or writing a file, in Chinese whatever the
/// system's language.
fn describe_io(error: &io::Error) -> String {
    use io::ErrorKind;
    // Windows reports a file another program holds open as a sharing or
    // lock violation.
    if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) {
        return "文件正被其他程序使用，请关闭那个程序后再试。".into();
    }
    match error.kind() {
        ErrorKind::NotFound => "找不到这个文件，它可能已被移动或删除。".into(),
        ErrorKind::PermissionDenied => {
            "没有权限读写这个文件。它可能是只读的，或正被其他程序使用。".into()
        }
        ErrorKind::ResourceBusy => "文件正被其他程序使用，请关闭那个程序后再试。".into(),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "磁盘空间不足。".into(),
        ErrorKind::ReadOnlyFilesystem => "文件所在的位置是只读的，请换一个位置保存。".into(),
        ErrorKind::IsADirectory => "这是一个文件夹，不是文件。".into(),
        ErrorKind::InvalidFilename => "文件名无效，请换一个文件名。".into(),
        ErrorKind::FileTooLarge => "文件太大。".into(),
        _ => format!("读写文件时出错：{error}"),
    }
}

/// Reads the text of a PDF as a new document. Kernova does not write PDFs
/// back this way (the editor exports them), so the result has no format to
/// save in: callers treat it as a new, unsaved document.
pub fn import_pdf(bytes: &[u8]) -> Result<Imported, FormatError> {
    Ok(kernova_pdf::import(bytes)?)
}

/// Reads a document from bytes in the given format.
pub fn import(format: Format, bytes: &[u8]) -> Result<Imported, FormatError> {
    match format {
        Format::Native => Ok(native::import(bytes)?),
        Format::Docx => Ok(kernova_docx::import(bytes)?),
        Format::Doc => legacy_word::import(bytes),
        Format::Text => Err(io::Error::other("原文请使用文本编辑器读写").into()),
        Format::Markdown => Ok(import_markdown(bytes, None)),
    }
}

/// Writes a document as bytes in the given format.
pub fn export(format: Format, doc: &Document) -> Result<Vec<u8>, FormatError> {
    match format {
        Format::Native => Ok(native::export(doc)?),
        Format::Docx => Ok(kernova_docx::export(doc)?),
        Format::Doc => legacy_word::export(doc),
        Format::Text => Err(io::Error::other("原文请使用文本编辑器读写").into()),
        Format::Markdown => Ok(markdown(doc).into_bytes()),
    }
}

/// A document as Markdown, with its tracked changes made: Markdown has no way
/// to tell what was taken out from the rest. A card that stands for something of a Word file,
/// such as a chart, is no picture of it, and would only be in the way there.
fn markdown(doc: &Document) -> String {
    let doc = &doc.shown(View::Final);
    kernova_markdown::export_with(doc, &|image| {
        let picture = doc.image(image.image);
        let picture = picture.filter(|picture| Card::of(&picture.bytes).is_none());
        ImageLink {
            text: String::new(),
            to: kernova_markdown::data_url(picture),
        }
    })
}

/// Opens a file, choosing the format by extension, or by content when the
/// extension is not one Kernova knows.
///
/// A format judged by content comes with a warning that saving writes the
/// file in that format, which may not be what it was.
pub fn open(path: &Path) -> Result<(Format, Imported), FormatError> {
    check_document_size(path)?;
    open_impl(path, fs::read(path)?, false).map(|(format, file, _)| (format, file))
}

/// Open a document and retain the exact UTF-8 source for the Markdown
/// editor. Both views come from one read, even if the file changes on disk.
/// Invalid UTF-8 retains the usual lossy-import warning and overwrite guard.
pub fn open_with_source(path: &Path) -> Result<(Format, Imported, Option<String>), FormatError> {
    check_document_size(path)?;
    open_impl(path, fs::read(path)?, true)
}

/// The two views of an editor document and the version to check before
/// overwriting it. Source normalization also runs on the loading thread.
pub struct OpenedDocument {
    pub format: Format,
    pub imported: Imported,
    pub source: Option<kernova_markdown::writing::Source>,
    pub stamp: FileStamp,
}

pub fn open_for_editing(path: &Path) -> Result<OpenedDocument, FormatError> {
    check_document_size(path)?;
    let (stamp, bytes) = FileStamp::read(path)?;
    open_snapshot_for_editing(path, stamp, bytes)
}

/// Finish an editing open from the exact snapshot used for text detection.
/// Callers use `FileStamp::read` so content and stamp belong to the same read.
pub fn open_snapshot_for_editing(
    path: &Path,
    stamp: FileStamp,
    bytes: Vec<u8>,
) -> Result<OpenedDocument, FormatError> {
    let (format, imported, original) = open_impl(path, bytes, true)?;
    let source = original
        .as_deref()
        .map(kernova_markdown::writing::Source::new);
    Ok(OpenedDocument {
        format,
        imported,
        source,
        stamp,
    })
}

fn check_document_size(path: &Path) -> Result<(), FormatError> {
    if Format::from_path(path) == Some(Format::Doc) {
        legacy_word::check_size(fs::metadata(path)?.len())?;
    }
    Ok(())
}

fn open_impl(
    path: &Path,
    bytes: Vec<u8>,
    source: bool,
) -> Result<(Format, Imported, Option<String>), FormatError> {
    let extension = Format::from_path(path);
    let (format, guessed) = match extension {
        Some(format) => (format, false),
        None => match Format::sniff(&bytes) {
            Some(format) => (format, true),
            None => {
                return Err(match not_a_document(&bytes) {
                    Some(name) => FormatError::NotADocument(path.to_owned(), name),
                    None => FormatError::UnknownFormat(path.to_owned()),
                });
            }
        },
    };
    // An empty .knd is a blank document, saved back over it.
    if bytes.is_empty() && format == Format::Native && !guessed {
        return Ok((
            format,
            Imported {
                document: kernova_document::Document::new(),
                warnings: Vec::new(),
                kept: Vec::new(),
            },
            None,
        ));
    }
    // Markdown names its pictures by paths from its own folder.
    let mut imported = if format == Format::Markdown && !source {
        // Keep the path semantics of standalone document conversions,
        // including explicit file URLs and images in sibling folders.
        markdown_with_images(&bytes, |destination| {
            if destination.contains("://") && !destination.starts_with("file://") {
                return None;
            }
            let name = destination.strip_prefix("file://").unwrap_or(destination);
            picture_file(&path.parent()?.join(percent_decode(name)))
        })
    } else if format == Format::Markdown {
        import_markdown(&bytes, path.parent())
    } else {
        import(format, &bytes)?
    };
    if guessed && format.can_save() {
        imported.warnings.insert(
            0,
            format!(
                "Kernova 不认识这个文件的扩展名，已按内容作为“{0}”格式打开；保存时会写成“{0}”格式，文件原来的格式不会保留。",
                format_label(format)
            ),
        );
    }
    let original = (source && !guessed && format == Format::Markdown)
        .then(|| String::from_utf8(bytes).ok())
        .flatten();
    Ok((format, imported, original))
}

/// Save source verbatim through the same atomic replacement as other files.
pub fn save_markdown_source(path: &Path, source: &str) -> Result<Saved, FormatError> {
    save_source_bytes(path, source.as_bytes())
}

pub fn save_source_bytes(path: &Path, bytes: &[u8]) -> Result<Saved, FormatError> {
    save_source_bytes_checked(path, bytes, None)
}

/// Recheck the source after encoding and syncing the new file. The earlier
/// history check alone cannot detect changes made during these slower steps.
pub fn save_source_bytes_checked(
    path: &Path,
    bytes: &[u8],
    expected: Option<&FileStamp>,
) -> Result<Saved, FormatError> {
    save_as(path, false, expected, || Ok(bytes))?;
    Ok(Saved::default())
}

/// What there is to tell about a file that was saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    /// The file was digitally signed. The signature was for what it said
    /// before, so it is not in it any more.
    pub signature_removed: bool,
    /// Something will look otherwise when the file is opened again, though
    /// all that it says is there: what, and where, in the file's own terms.
    pub look_lost: Option<String>,
}

impl Saved {
    /// What to tell the person who saved the file about how it looks:
    /// `native` is the extension of the file that would keep it all.
    pub fn look_message(&self, native: &str) -> Option<String> {
        let what = self.look_lost.as_ref()?;
        Some(format!(
            "已经保存，内容都在，但有些格式没能照样写进去，再打开时会和现在看到的不一样。要完整保留，请另存为 .{native}。\n详细信息：{what}"
        ))
    }
}

/// What a spreadsheet or presentation file is called, if the bytes are one.
fn not_a_document(bytes: &[u8]) -> Option<&'static str> {
    match native::sniff(bytes) {
        Some(PackageKind::Document) => None,
        Some(kind) => Some(kind.name()),
        None => match kernova_ooxml::office_kind(bytes)? {
            OfficeKind::Word => None,
            OfficeKind::Excel => Some("Excel 工作簿"),
            OfficeKind::PowerPoint => Some("PowerPoint 演示文稿"),
        },
    }
}

/// The format's name in the interface's words.
fn format_label(format: Format) -> &'static str {
    match format {
        Format::Native => "Kernova 文档",
        Format::Docx => "Word 文档",
        Format::Doc => "Word 97–2003 文档",
        Format::Text => "纯文本",
        Format::Markdown => "Markdown",
    }
}

/// Saves a document in the given format. The file is written in full
/// beside the target and then moved over it, so a crash or full disk never
/// leaves a half-written document behind. Saving through a symbolic link
/// replaces the file it points to, the file keeps its permissions, and a
/// read-only file is not replaced.
///
/// A Word file says of itself what kind it is, and Word opens it only if
/// its name says the same, so the kind is that of the name.
pub fn save(path: &Path, format: Format, doc: &Document) -> Result<Saved, FormatError> {
    save_checked(path, format, doc, None)
}

/// Recheck the exact version the editor loaded after rendering the output.
pub fn save_checked(
    path: &Path,
    format: Format,
    doc: &Document,
    expected: Option<&FileStamp>,
) -> Result<Saved, FormatError> {
    let mut saved = Saved::default();
    save_as(path, format == Format::Doc, expected, || {
        if format != Format::Docx {
            return export(format, doc);
        }
        let file = kernova_docx::export_as(doc, word_kind(path))?;
        saved.signature_removed = file.signature_removed;
        saved.look_lost = file.look_lost;
        Ok(file.bytes)
    })?;
    Ok(saved)
}

/// Whether saving under this name leaves out macros of the Word file the
/// document came from: only `.docm` and `.dotm` may hold them.
pub fn loses_macros(path: &Path, format: Format, doc: &Document) -> bool {
    matches!(format, Format::Docx | Format::Doc)
        && !word_kind(path).has_macros()
        && kernova_docx::has_macros(doc)
}

/// Saves a document as a `.knd` file to read back after a crash; see
/// [`native::export_copy`].
pub fn save_copy(path: &Path, doc: &Document) -> Result<(), FormatError> {
    save_with(path, || Ok(native::export_copy(doc)?))
}

/// Writes a rendered PDF with the same protections as a regular save.
/// In particular, exporting must not overwrite an imported Word file.
pub fn save_pdf(path: &Path, bytes: Vec<u8>) -> Result<(), FormatError> {
    save_with(path, || Ok(bytes))
}

/// Save an embedded picture without re-encoding its original bytes.
pub fn save_picture(path: &Path, picture: &kernova_document::ImageData) -> Result<(), FormatError> {
    save_with(path, || Ok(picture.bytes.as_ref()))
}

/// The kind of Word file a name says a file is.
fn word_kind(path: &Path) -> kernova_docx::FileKind {
    let extension = path.extension().and_then(|extension| extension.to_str());
    match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("docm") => kernova_docx::FileKind::MacroDocument,
        Some("dotx") => kernova_docx::FileKind::Template,
        Some("dotm") => kernova_docx::FileKind::MacroTemplate,
        _ => kernova_docx::FileKind::Document,
    }
}

/// Saves the bytes `export` makes to `path` the way [`save`] does; shared
/// by documents, workbooks and presentations.
pub(crate) fn save_with<B: AsRef<[u8]>>(
    path: &Path,
    export: impl FnOnce() -> Result<B, FormatError>,
) -> Result<(), FormatError> {
    save_as(path, false, None, export)
}

fn save_as<B: AsRef<[u8]>>(
    path: &Path,
    binary_word: bool,
    expected: Option<&FileStamp>,
    export: impl FnOnce() -> Result<B, FormatError>,
) -> Result<(), FormatError> {
    let target = save_target(path);
    // The name and the link's destination must both match the bytes.
    for name in [path, &target] {
        if (Format::from_path(name) == Some(Format::Doc)) != binary_word {
            return Err(FormatError::WrongDocTarget);
        }
    }
    if fs::metadata(&target).is_ok_and(|meta| meta.is_file() && meta.permissions().readonly()) {
        return Err(FormatError::ReadOnly(path.to_owned()));
    }
    let bytes = export()?;
    write_atomically(&target, bytes.as_ref(), expected)?;
    Ok(())
}

/// The file saving to `path` writes: the one a symbolic link points to,
/// so that the link stays a link.
fn save_target(path: &Path) -> PathBuf {
    let is_link = fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink());
    if is_link && let Ok(target) = fs::canonicalize(path) {
        return target;
    }
    path.to_owned()
}

/// Reads Markdown, finding the pictures it names by relative paths in
/// `folder`.
pub fn import_markdown(bytes: &[u8], folder: Option<&Path>) -> Imported {
    markdown_with_images(bytes, |destination| {
        picture_file(&local_markdown_file(folder?, destination)?)
    })
}

fn markdown_with_images(bytes: &[u8], load: impl Fn(&str) -> Option<Vec<u8>>) -> Imported {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => kernova_markdown::import_with(text, &load),
        Err(_) => {
            let mut imported =
                kernova_markdown::import_with(&String::from_utf8_lossy(bytes), &load);
            imported.warnings.insert(
                0,
                "文件不是有效的 UTF-8 文本，无法识别的字符已被替换。".into(),
            );
            imported
        }
    }
}

/// The bytes of a picture a Markdown file names, if it is a local file.
const MAX_PICTURE: u64 = 64 * 1024 * 1024;
fn picture_file(path: &Path) -> Option<Vec<u8>> {
    let info = fs::metadata(path).ok()?;
    if !info.is_file() || info.len() > MAX_PICTURE {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    use std::io::Read;
    let mut bytes = Vec::new();
    file.take(MAX_PICTURE + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_PICTURE).then_some(bytes)
}

/// Resolve a local image or linked note for the Markdown editor. Never
/// contact a server or follow a symlink outside the document tree.
pub fn local_markdown_file(folder: &Path, destination: &str) -> Option<PathBuf> {
    let destination = percent_decode(destination.split(['?', '#']).next()?);
    if destination.is_empty()
        || destination.contains([':', '\0'])
        || destination.starts_with(['/', '\\'])
    {
        return None;
    }
    let root = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    }
    .canonicalize()
    .ok()?;
    let relative = Path::new(&destination);
    if relative
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let path = root.join(relative).canonicalize().ok()?;
    if !path.starts_with(&root) {
        return None;
    }
    let info = fs::metadata(&path).ok()?;
    (info.is_file() && info.len() <= MAX_PICTURE).then_some(path)
}

/// Undoes the `%20`-style escapes of a URL path.
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(Some(high)), Some(Some(low))) = (
                bytes.get(i + 1).map(|b| hex(*b)),
                bytes.get(i + 2).map(|b| hex(*b)),
            )
        {
            out.push((high * 16 + low) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn write_atomically(
    path: &Path,
    bytes: &[u8],
    expected: Option<&FileStamp>,
) -> Result<(), FormatError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    /// Tells apart the temporary files of saves running at once.
    static SAVES: AtomicU64 = AtomicU64::new(0);
    if path.file_name().is_none() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "路径中没有文件名").into());
    }
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // Short whatever the document's name, which may already be as long as
    // a file name can be.
    let temp = dir.join(format!(
        ".kn-{}-{}.tmp",
        std::process::id(),
        SAVES.fetch_add(1, Ordering::Relaxed)
    ));
    #[cfg(unix)]
    let permissions = fs::metadata(path).ok().map(|meta| meta.permissions());
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temp)?;
    let written = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        #[cfg(unix)]
        if let Some(permissions) = permissions {
            fs::set_permissions(&temp, permissions)?;
        }
        if let Some(stamp) = expected
            && (!path.try_exists()? || stamp.is_outdated(path))
        {
            return Err(FormatError::Changed);
        }
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{Moment, Origin, Paragraph, Position, Range, Stamp, Tx};

    #[test]
    fn checked_source_write_keeps_a_changed_original() {
        let dir = std::env::temp_dir().join(format!("kernova-recheck-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("配置.json");
        fs::write(&path, b"1").unwrap();
        let stamp = FileStamp::of(&path).unwrap();
        fs::write(&path, b"2").unwrap();
        assert!(save_source_bytes_checked(&path, b"3", Some(&stamp)).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"2");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let latest = FileStamp::of(&path).unwrap();
        save_source_bytes_checked(&path, b"3", Some(&latest)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"3");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn office_writes_recheck_deleted_and_replaced_destinations() {
        let dir = std::env::temp_dir().join(format!("kernova-commit-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for ext in ["docx", "kns", "knp"] {
            let p = dir.join(format!("file.{ext}"));
            fs::write(&p, b"initial").unwrap();
            let stamp = FileStamp::of(&p).unwrap();
            let save = || match ext {
                "docx" => save_checked(&p, Format::Docx, &Document::new(), Some(&stamp)).map(drop),
                "kns" => workbook::save_checked(
                    &p,
                    workbook::WorkbookFormat::Native,
                    &kernova_sheet::Workbook::new(),
                    Some(&stamp),
                )
                .map(drop),
                _ => presentation::save_checked(
                    &p,
                    presentation::PresentationFormat::Native,
                    &kernova_slides::Presentation::new(),
                    Some(&stamp),
                )
                .map(drop),
            };
            fs::write(&p, b"external revision").unwrap();
            assert!(matches!(save(), Err(FormatError::Changed)));
            assert_eq!(fs::read(&p).unwrap(), b"external revision");
            fs::remove_file(&p).unwrap();
            assert!(matches!(save(), Err(FormatError::Changed)));
            assert!(!p.exists());
        }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn extensions() {
        assert_eq!(Format::from_extension("DOCX"), Some(Format::Docx));
        assert_eq!(Format::from_extension(".markdown"), Some(Format::Markdown));
        assert_eq!(Format::from_extension("KND"), Some(Format::Native));
        assert_eq!(Format::from_extension("kn"), None);
        assert_eq!(Format::from_extension("kernova"), None);
        assert_eq!(Format::from_extension(".DoC"), Some(Format::Doc));
        assert_eq!(
            Format::from_path(Path::new("notes/报告.MD")),
            Some(Format::Markdown)
        );
        assert_eq!(Format::from_path(Path::new("README")), None);
        for format in Format::ALL {
            assert_eq!(Format::from_extension(format.extension()), Some(format));
        }
    }

    #[test]
    fn file_kinds() {
        for (name, kind) in [
            ("a.knd", FileKind::Document),
            ("a.DOCX", FileKind::Document),
            ("a.DOC", FileKind::Document),
            ("a.md", FileKind::Document),
            ("a.pdf", FileKind::Document),
            ("a.kns", FileKind::Workbook),
            ("a.xlsx", FileKind::Workbook),
            ("a.csv", FileKind::Workbook),
            ("a.knp", FileKind::Presentation),
            ("a.pptx", FileKind::Presentation),
        ] {
            assert_eq!(FileKind::from_path(Path::new(name)), Some(kind), "{name}");
        }
        assert_eq!(FileKind::from_path(Path::new("a.kn")), None);
        let workbook =
            workbook::export(WorkbookFormat::Native, &kernova_sheet::Workbook::new()).unwrap();
        assert_eq!(FileKind::sniff(&workbook), Some(FileKind::Workbook));
        let deck = presentation::export(
            PresentationFormat::Pptx,
            &kernova_slides::Presentation::new(),
        )
        .unwrap();
        assert_eq!(FileKind::sniff(&deck), Some(FileKind::Presentation));
        assert_eq!(FileKind::sniff(b"%PDF-1.7\n"), Some(FileKind::Document));
        assert_eq!(
            FileKind::sniff("# 标题".as_bytes()),
            Some(FileKind::Document)
        );
        assert_eq!(
            FileKind::detect(Path::new("无扩展名"), &workbook),
            Some(FileKind::Workbook)
        );
    }

    #[test]
    fn sniffing() {
        let native = native::export(&Document::new()).unwrap();
        assert_eq!(Format::sniff(&native), Some(Format::Native));
        assert_eq!(Format::sniff("# 标题".as_bytes()), Some(Format::Markdown));
        assert_eq!(Format::sniff(b"\xFF\xFE\x00"), None);

        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(
            "[Content_Types].xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"<Types/>").unwrap();
        let docx_like = zip.finish().unwrap().into_inner();
        assert_eq!(Format::sniff(&docx_like), None);
        assert_eq!(
            Format::sniff(&office("word/document.xml")),
            Some(Format::Docx)
        );
        // Excel and PowerPoint packages are not documents.
        assert_eq!(Format::sniff(&office("xl/workbook.xml")), None);
        assert_eq!(Format::sniff(&office("ppt/presentation.xml")), None);
    }

    /// An Office package whose main part is `main`.
    fn office(main: &str) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("[Content_Types].xml", options).unwrap();
        zip.write_all(b"<Types/>").unwrap();
        zip.start_file(main, options).unwrap();
        zip.write_all(b"<x/>").unwrap();
        zip.finish().unwrap().into_inner()
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kernova-format-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn workbooks_and_presentations_are_not_opened_as_documents() {
        let dir = scratch("office");
        for (name, main, kind) in [
            ("表格.xlsx", "xl/workbook.xml", "Excel 工作簿"),
            ("演示.pptx", "ppt/presentation.xml", "PowerPoint 演示文稿"),
        ] {
            let path = dir.join(name);
            fs::write(&path, office(main)).unwrap();
            let error = open(&path).unwrap_err();
            assert!(matches!(error, FormatError::NotADocument(..)), "{error}");
            assert!(
                error.to_string().starts_with(&format!("“{name}”是 {kind}")),
                "{error}"
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_format_judged_by_content_is_reported() {
        let dir = scratch("guessed");
        let path = dir.join("notes.txt");
        fs::write(&path, "# 标题\n").unwrap();
        let (format, imported) = open(&path).unwrap();
        assert_eq!(format, Format::Markdown);
        assert_eq!(imported.warnings.len(), 1);
        assert!(
            imported.warnings[0].contains("“Markdown”格式"),
            "{:?}",
            imported.warnings
        );
        // A known extension needs no warning.
        let path = dir.join("notes.md");
        fs::write(&path, "# 标题\n").unwrap();
        assert!(open(&path).unwrap().1.warnings.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_keeps_long_names_links_and_permissions() {
        let dir = scratch("save");
        let doc = Document::new();
        // As long as a name can be on most file systems: 255 bytes.
        let long = format!("{}.md", "长".repeat(84));
        assert_eq!(long.len(), 255);
        save(&dir.join(&long), Format::Markdown, &doc).unwrap();
        assert!(dir.join(&long).is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            let real = dir.join("real.md");
            fs::write(&real, "旧").unwrap();
            fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
            let link = dir.join("link.md");
            symlink(&real, &link).unwrap();
            save(&link, Format::Markdown, &Document::new()).unwrap();
            assert!(
                fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_ne!(fs::read_to_string(&real).unwrap(), "旧");
            let mode = fs::metadata(&real).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o640);
        }

        let locked = dir.join("只读.md");
        fs::write(&locked, "旧").unwrap();
        let mut permissions = fs::metadata(&locked).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&locked, permissions.clone()).unwrap();
        let error = save(&locked, Format::Markdown, &doc).unwrap_err();
        assert!(matches!(error, FormatError::ReadOnly(_)), "{error}");
        assert!(error.to_string().contains("只读文件"), "{error}");
        assert_eq!(fs::read_to_string(&locked).unwrap(), "旧");
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&locked, permissions).unwrap();

        let leftovers = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_and_open_native() {
        let dir = std::env::temp_dir().join(format!("kernova-format-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("测试.knd");

        let mut doc = Document::new();
        let start = doc.start();
        doc.edit(Origin::User, |tx| tx.insert_text(start, "保存我"))
            .unwrap();
        save(&path, Format::Native, &doc).unwrap();
        // Saving again replaces the file.
        doc.edit(Origin::User, |tx| {
            tx.insert_paragraphs(None, vec![Paragraph::with_text("第一段")])
        })
        .unwrap();
        save(&path, Format::Native, &doc).unwrap();

        let (format, imported) = open(&path).unwrap();
        assert_eq!(format, Format::Native);
        assert_eq!(imported.document, doc);
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Word refuses a file whose name and content type disagree.
    #[test]
    fn the_content_type_follows_the_extension() {
        use std::io::Read;
        let dir = std::env::temp_dir().join(format!("kernova-format-docm-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (name, marker) in [
            ("文档.docx", "wordprocessingml.document.main+xml"),
            ("文档.docm", "ms-word.document.macroEnabled.main+xml"),
            ("文档.DOTX", "wordprocessingml.template.main+xml"),
            (
                "文档.dotm",
                "ms-word.template.macroEnabledTemplate.main+xml",
            ),
        ] {
            let path = dir.join(name);
            assert_eq!(Format::from_path(&path), Some(Format::Docx));
            assert_eq!(FileKind::from_path(&path), Some(FileKind::Document));
            save(&path, Format::Docx, &Document::new()).unwrap();
            // Saved a second time from what was read, it is the same kind.
            let (format, imported) = open(&path).unwrap();
            assert_eq!((format, imported.warnings.len()), (Format::Docx, 0));
            assert!(!loses_macros(&path, format, &imported.document));
            save(&path, format, &imported.document).unwrap();
            let mut archive = zip::ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
            let mut types = String::new();
            archive
                .by_name("[Content_Types].xml")
                .unwrap()
                .read_to_string(&mut types)
                .unwrap();
            assert_eq!(types.matches(".main+xml").count(), 1, "{name}");
            assert!(types.contains(marker), "{name}: {types}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn open_reports_unknown_formats() {
        let dir =
            std::env::temp_dir().join(format!("kernova-format-unknown-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("binary.bin");
        fs::write(&path, b"\xFF\xFE\x00\x01").unwrap();
        let error = open(&path).unwrap_err();
        assert!(matches!(error, FormatError::UnknownFormat(_)));
        assert!(error.to_string().contains("“binary.bin”"), "{error}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn markdown_is_the_text_as_its_changes_leave_it() {
        let mut builder = Document::builder();
        builder.push(Paragraph::with_text("一二三"));
        let mut doc = builder.build();
        let block = doc.blocks()[0].id;
        let track = |tx: &mut Tx<'_>| tx.update_settings(|settings| settings.track_changes = true);
        doc.edit(Origin::User, track).unwrap();
        let by = Stamp::new("甲", Moment::new(0, 0));
        doc.edit_by(Origin::User, by, |tx| {
            tx.delete(Range::new(Position::new(block, 0), Position::new(block, 3)))?;
            tx.insert_text(Position::new(block, 9), "四")
        })
        .unwrap();
        let text = export(Format::Markdown, &doc).unwrap();
        assert_eq!(String::from_utf8(text).unwrap().trim(), "二三四");
    }

    #[test]
    fn markdown_source_is_only_used_for_explicit_utf8_markdown() {
        let dir = std::env::temp_dir().join(format!("kernova-md-source-{}", std::process::id()));
        fs::create_dir_all(dir.join("子目录")).unwrap();
        let path = dir.join("标题.markdown");
        let raw = "\u{feff}# 测试\r\n\r\n<!-- 注释 -->\r\n";
        save_markdown_source(&path, raw).unwrap();
        assert_eq!(open_with_source(&path).unwrap().2.as_deref(), Some(raw));
        let guessed = path.with_extension("other");
        fs::write(&guessed, raw).unwrap();
        assert!(open_with_source(&guessed).unwrap().2.is_none());
        fs::write(&path, b"# test\xff").unwrap();
        let (_, imported, source) = open_with_source(&path).unwrap();
        assert!(source.is_none());
        assert!(
            imported
                .warnings
                .iter()
                .any(|warning| warning.contains("UTF-8"))
        );
        let img = dir.join("子目录/a b.png");
        fs::write(&img, b"sample").unwrap();
        assert_eq!(
            local_markdown_file(&dir, "子目录/a%20b.png?raw=1#fragment"),
            img.canonicalize().ok()
        );
        for value in [
            "https://example.org/logo.png",
            "file:///tmp/a.png",
            "%2f%2fhost/a.png",
            r"\\host\a.png",
            "%2E%2e/标题.markdown",
            "C:/a.png",
            "子目录",
        ] {
            assert!(local_markdown_file(&dir, value).is_none(), "{value}");
        }
        assert!(local_markdown_file(&dir.join("子目录"), "%2E%2e/标题.markdown").is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&path, dir.join("子目录/跳出")).unwrap();
            assert!(local_markdown_file(&dir.join("子目录"), "跳出").is_none());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn markdown_finds_its_pictures_beside_it() {
        let dir = std::env::temp_dir().join(format!("kernova-format-md-{}", std::process::id()));
        fs::create_dir_all(dir.join("图片")).unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 0, 8, 0, 0, 0, 8, 8, 6, 0, 0, 0]);
        fs::write(dir.join("图片").join("a b.png"), &png).unwrap();
        fs::write(
            dir.join("说明.md"),
            "![](图片/a%20b.png)\n\n![](https://example.com/x.png)\n",
        )
        .unwrap();
        let (_, imported) = open(&dir.join("说明.md")).unwrap();
        assert_eq!(imported.document.images().len(), 1);
        // A picture on the web is not fetched; it keeps its alt text.
        assert_eq!(imported.warnings.len(), 1);
        assert_eq!(percent_decode("a%E4%B8%ADb%2"), "a中b%2");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn file_errors_are_explained_in_chinese() {
        let missing = std::env::temp_dir().join("kernova-format-no-such-file.knd");
        let error = open(&missing).unwrap_err();
        assert_eq!(error.to_string(), "找不到这个文件，它可能已被移动或删除。");

        let damaged = import(Format::Native, b"not a zip").unwrap_err();
        let message = damaged.to_string();
        assert!(
            message.starts_with("这个文件不是有效的 Kernova 文档"),
            "{message}"
        );
        assert!(message.contains("\n详细信息："), "{message}");
    }
}
