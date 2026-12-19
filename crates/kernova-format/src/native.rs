//! Kernova's own file format, `.kn`.
//!
//! A file is a ZIP package, like DOCX and ODF, with these entries:
//!
//! - `mimetype`: the first entry, stored uncompressed, holding
//!   [`MIME_TYPE`]. Placed first so the type shows in the file's first bytes.
//! - `manifest.json`: `{"format": "kernova", "version": 1, "generator": ...}`.
//! - `document.json`: the document model, as serialized by
//!   `kernova-document`.
//!
//! Later versions add entries (images, comments, AI conversations and
//! suggestions) rather than change these, and readers skip entries they do
//! not know. The manifest's `version` goes up only when a reader of an older
//! version would misread the file; such a file is refused, not guessed at.

use kernova_document::{Document, Imported};
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read, Write};
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The media type in a package's `mimetype` entry.
pub const MIME_TYPE: &str = "application/vnd.kernova.document+zip";

/// The newest package version this build reads and the one it writes.
pub const FORMAT_VERSION: u32 = 1;

/// Entries bigger than this are refused, so a damaged or hostile file cannot
/// exhaust memory.
const MAX_ENTRY_SIZE: u64 = 512 * 1024 * 1024;

const FORMAT_NAME: &str = "kernova";

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generator: Option<String>,
}

/// Why a `.kn` file could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum NativeError {
    #[error("the file is not a valid Kernova package: {0}")]
    Zip(#[from] ZipError),
    #[error("the file is not a Kernova document: {0}")]
    NotKernova(String),
    #[error(
        "the file was saved by a newer version of Kernova \
         (format version {found}; this version reads up to {supported})"
    )]
    TooNew { found: u32, supported: u32 },
    #[error("the document data is damaged: {0}")]
    Damaged(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Writes a document as a `.kn` package. The output depends only on the
/// document, so saving an unchanged document gives the same bytes.
pub fn export(doc: &Document) -> Result<Vec<u8>, NativeError> {
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let manifest = Manifest {
        format: FORMAT_NAME.into(),
        version: FORMAT_VERSION,
        generator: Some(format!("Kernova {}", env!("CARGO_PKG_VERSION"))),
    };

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("mimetype", stored)?;
    zip.write_all(MIME_TYPE.as_bytes())?;
    zip.start_file("manifest.json", deflated)?;
    serde_json::to_writer_pretty(&mut zip, &manifest).map_err(damaged)?;
    zip.start_file("document.json", deflated)?;
    serde_json::to_writer(&mut zip, doc).map_err(damaged)?;
    Ok(zip.finish()?.into_inner())
}

/// Reads a `.kn` package.
pub fn import(bytes: &[u8]) -> Result<Imported, NativeError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;

    let mimetype = read_entry(&mut archive, "mimetype")?
        .ok_or_else(|| NativeError::NotKernova("it has no mimetype entry".into()))?;
    let mimetype = String::from_utf8_lossy(&mimetype);
    if mimetype.trim() != MIME_TYPE {
        return Err(NativeError::NotKernova(format!(
            "its type is {:?}",
            mimetype.trim()
        )));
    }

    let manifest = read_entry(&mut archive, "manifest.json")?
        .ok_or_else(|| NativeError::Damaged("manifest.json is missing".into()))?;
    let manifest: Manifest = serde_json::from_slice(&manifest).map_err(damaged)?;
    if manifest.format != FORMAT_NAME {
        return Err(NativeError::NotKernova(format!(
            "its manifest names the format {:?}",
            manifest.format
        )));
    }
    if manifest.version > FORMAT_VERSION {
        return Err(NativeError::TooNew {
            found: manifest.version,
            supported: FORMAT_VERSION,
        });
    }

    let document = read_entry(&mut archive, "document.json")?
        .ok_or_else(|| NativeError::Damaged("document.json is missing".into()))?;
    let document: Document = serde_json::from_slice(&document).map_err(damaged)?;
    Ok(Imported {
        document,
        warnings: Vec::new(),
    })
}

/// Whether a ZIP archive is a Kernova package, judged by its `mimetype`.
pub(crate) fn is_package<R: Read + std::io::Seek>(archive: &mut ZipArchive<R>) -> bool {
    matches!(
        read_entry(archive, "mimetype"),
        Ok(Some(mimetype)) if mimetype.trim_ascii() == MIME_TYPE.as_bytes()
    )
}

fn read_entry<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
) -> Result<Option<Vec<u8>>, NativeError> {
    let entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if entry.size() > MAX_ENTRY_SIZE {
        return Err(NativeError::Damaged(format!("{name} is too large")));
    }
    let mut bytes = Vec::new();
    entry.take(MAX_ENTRY_SIZE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_ENTRY_SIZE {
        return Err(NativeError::Damaged(format!("{name} is too large")));
    }
    Ok(Some(bytes))
}

fn damaged(error: serde_json::Error) -> NativeError {
    NativeError::Damaged(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{
        Color, LineSpacing, ListDef, ListRef, PageSetup, Paragraph, Run, RunProps, StyleId,
    };

    fn rich_document() -> Document {
        let mut builder = Document::builder();
        builder.meta.title = Some("季度报告".into());
        builder.meta.author = Some("Kernova".into());
        builder.page = PageSetup::letter().rotated();
        let list = builder.add_list(ListDef::ordered(3));
        let mut body = Paragraph::with_text("正文，").with_run(Run::styled(
            "加粗红字",
            RunProps {
                bold: Some(true),
                color: Some(Color::rgb(0xC0, 0, 0)),
                font_family_east_asia: Some("宋体".into()),
                font_size: Some(12.0),
                ..Default::default()
            },
        ));
        body.props.first_line_indent = Some(21.0);
        body.props.line_spacing = Some(LineSpacing::Exact(18.0));
        builder
            .push(Paragraph::with_text("标题").with_style(StyleId::heading(1)))
            .push(body)
            .push(Paragraph::with_text("第一项").with_list(ListRef { list, level: 0 }))
            .push(Paragraph::with_text("line\nbreak\ttab\u{c}page"));
        builder.build()
    }

    #[test]
    fn round_trip_keeps_everything() {
        let doc = rich_document();
        let bytes = export(&doc).unwrap();
        let imported = import(&bytes).unwrap();
        assert_eq!(imported.document, doc);
        assert!(imported.warnings.is_empty());
    }

    #[test]
    fn mimetype_comes_first_uncompressed() {
        let bytes = export(&Document::new()).unwrap();
        // Local file header: 30 fixed bytes, then the name, then the data.
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        assert_eq!(&bytes[30..38], b"mimetype");
        assert_eq!(&bytes[38..38 + MIME_TYPE.len()], MIME_TYPE.as_bytes());
    }

    #[test]
    fn export_is_deterministic() {
        let doc = rich_document();
        assert_eq!(export(&doc).unwrap(), export(&doc).unwrap());
    }

    fn package(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn refuses_newer_versions() {
        let bytes = package(&[
            ("mimetype", MIME_TYPE),
            ("manifest.json", r#"{"format":"kernova","version":99}"#),
            ("document.json", "{}"),
        ]);
        assert!(matches!(
            import(&bytes),
            Err(NativeError::TooNew {
                found: 99,
                supported: FORMAT_VERSION
            })
        ));
    }

    #[test]
    fn refuses_other_files() {
        assert!(matches!(import(b"not a zip"), Err(NativeError::Zip(_))));
        let docx_like = package(&[("[Content_Types].xml", "<Types/>")]);
        assert!(matches!(
            import(&docx_like),
            Err(NativeError::NotKernova(_))
        ));
        let wrong_type = package(&[("mimetype", "application/epub+zip")]);
        assert!(matches!(
            import(&wrong_type),
            Err(NativeError::NotKernova(_))
        ));
    }

    #[test]
    fn reports_damaged_documents() {
        let bytes = package(&[
            ("mimetype", MIME_TYPE),
            ("manifest.json", r#"{"format":"kernova","version":1}"#),
            ("document.json", r#"{"blocks":[]}"#),
        ]);
        assert!(matches!(import(&bytes), Err(NativeError::Damaged(_))));
        let missing = package(&[
            ("mimetype", MIME_TYPE),
            ("manifest.json", r#"{"format":"kernova","version":1}"#),
        ]);
        assert!(matches!(import(&missing), Err(NativeError::Damaged(_))));
    }

    #[test]
    fn ignores_unknown_entries() {
        let doc = Document::new();
        let json = serde_json::to_string(&doc).unwrap();
        let bytes = package(&[
            ("mimetype", MIME_TYPE),
            ("manifest.json", r#"{"format":"kernova","version":1}"#),
            ("document.json", &json),
            ("ai/conversations.json", "[]"),
        ]);
        assert_eq!(import(&bytes).unwrap().document, doc);
    }
}
