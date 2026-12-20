//! Reading and writing Kernova documents: the native `.kn` format,
//! DOCX and Markdown.
//!
//! [`open`] and [`save`] pick the format from the file name; [`import`] and
//! [`export`] work on bytes in a given [`Format`].

pub mod native;

pub use kernova_document::Imported;
pub use kernova_docx::DocxError;
pub use native::NativeError;

use kernova_document::Document;
use std::fmt;
use std::fs;
use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};

/// A file format Kernova reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// Kernova's own format; keeps everything.
    Native,
    /// Word's Office Open XML format.
    Docx,
    /// CommonMark with the GitHub extensions; keeps structure and basic
    /// formatting.
    Markdown,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Native, Format::Docx, Format::Markdown];

    /// The extension new files get, without a dot.
    pub fn extension(self) -> &'static str {
        self.extensions()[0]
    }

    /// Every extension recognized as this format, without dots.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::Native => &["kn"],
            Format::Docx => &["docx"],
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

    /// The format of a file, judged by its content: a Kernova package, some
    /// other ZIP package with Office content types (DOCX), or UTF-8 text
    /// (Markdown).
    pub fn sniff(bytes: &[u8]) -> Option<Format> {
        if !bytes.starts_with(b"PK\x03\x04") {
            return std::str::from_utf8(bytes)
                .is_ok()
                .then_some(Format::Markdown);
        }
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
        if native::is_package(&mut archive) {
            Some(Format::Native)
        } else if archive.index_for_name("[Content_Types].xml").is_some() {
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
            Format::Markdown => "Markdown",
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            Format::Native => native::MIME_TYPE,
            Format::Docx => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
            }
            Format::Markdown => "text/markdown",
        }
    }

    /// Whether saving in this format keeps everything in the document.
    pub fn is_lossless(self) -> bool {
        self == Format::Native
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
    #[error(
        "Kernova 无法识别“{}”的格式。可以打开的有 Kernova 文档（.kn）、Word 文档（.docx）和 Markdown（.md）。",
        file_name(.0)
    )]
    UnknownFormat(PathBuf),
    #[error("{}", describe_io(.0))]
    Io(#[from] io::Error),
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

/// Reads a document from bytes in the given format.
pub fn import(format: Format, bytes: &[u8]) -> Result<Imported, FormatError> {
    match format {
        Format::Native => Ok(native::import(bytes)?),
        Format::Docx => Ok(kernova_docx::import(bytes)?),
        Format::Markdown => Ok(import_markdown(bytes, None)),
    }
}

/// Writes a document as bytes in the given format.
pub fn export(format: Format, doc: &Document) -> Result<Vec<u8>, FormatError> {
    match format {
        Format::Native => Ok(native::export(doc)?),
        Format::Docx => Ok(kernova_docx::export(doc)?),
        Format::Markdown => Ok(kernova_markdown::export(doc).into_bytes()),
    }
}

/// Opens a file, choosing the format by extension, or by content when the
/// extension is not one Kernova knows.
pub fn open(path: &Path) -> Result<(Format, Imported), FormatError> {
    let bytes = fs::read(path)?;
    let format = Format::from_path(path)
        .or_else(|| Format::sniff(&bytes))
        .ok_or_else(|| FormatError::UnknownFormat(path.to_owned()))?;
    // Markdown names its pictures by paths from its own folder.
    if format == Format::Markdown {
        return Ok((format, import_markdown(&bytes, path.parent())));
    }
    Ok((format, import(format, &bytes)?))
}

/// Saves a document in the given format. The file is written in full
/// beside the target and then moved over it, so a crash or full disk never
/// leaves a half-written document behind.
pub fn save(path: &Path, format: Format, doc: &Document) -> Result<(), FormatError> {
    let bytes = export(format, doc)?;
    write_atomically(path, &bytes)?;
    Ok(())
}

/// Reads Markdown, finding the pictures it names by relative paths in
/// `folder`.
fn import_markdown(bytes: &[u8], folder: Option<&Path>) -> Imported {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let load = |destination: &str| picture_file(folder?, destination);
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
fn picture_file(folder: &Path, destination: &str) -> Option<Vec<u8>> {
    /// Pictures larger than this are left out rather than read.
    const MAX_PICTURE: u64 = 64 * 1024 * 1024;
    if destination.contains("://") && !destination.starts_with("file://") {
        return None;
    }
    let destination = destination.strip_prefix("file://").unwrap_or(destination);
    let path = folder.join(percent_decode(destination));
    if fs::metadata(&path).ok()?.len() > MAX_PICTURE {
        return None;
    }
    fs::read(path).ok()
}

/// Undoes the `%20`-style escapes of a URL path.
fn percent_decode(text: &str) -> String {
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

fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "路径中没有文件名"))?;
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = dir.join(format!(
        ".{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let written = (|| {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{Origin, Paragraph};

    #[test]
    fn extensions() {
        assert_eq!(Format::from_extension("DOCX"), Some(Format::Docx));
        assert_eq!(Format::from_extension(".markdown"), Some(Format::Markdown));
        assert_eq!(Format::from_extension("KN"), Some(Format::Native));
        assert_eq!(Format::from_extension("kernova"), None);
        assert_eq!(Format::from_extension("doc"), None);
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
    fn sniffing() {
        let native = native::export(&Document::new()).unwrap();
        assert_eq!(Format::sniff(&native), Some(Format::Native));
        assert_eq!(Format::sniff("# 标题".as_bytes()), Some(Format::Markdown));
        assert_eq!(Format::sniff(b"\xFF\xFE\x00"), None);

        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            "[Content_Types].xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"<Types/>").unwrap();
        let docx_like = zip.finish().unwrap().into_inner();
        assert_eq!(Format::sniff(&docx_like), Some(Format::Docx));
    }

    #[test]
    fn save_and_open_native() {
        let dir = std::env::temp_dir().join(format!("kernova-format-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("测试.kn");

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
        let missing = std::env::temp_dir().join("kernova-format-no-such-file.kn");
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
