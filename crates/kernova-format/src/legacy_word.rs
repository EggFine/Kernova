//! Read Word 97–2003 in memory. A new DOCX package lets the normal Word
//! importer handle paragraphs, formatting, tables and pictures. The binary
//! source is never used as the destination of a save.

use crate::{FormatError, Imported};
use std::io::Cursor;

const OLE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
const MAX_FILE_SIZE: u64 = 256 * 1024 * 1024;
const DAMAGED: FormatError =
    FormatError::LegacyWord("文件损坏或格式不受支持。请用原应用将它另存为 .docx 后重试。");

/// Excel and PowerPoint used the same container. Check its directory
/// without decoding the document just to identify an unnamed file.
pub(super) fn is_word(bytes: &[u8]) -> bool {
    bytes.starts_with(OLE)
        && bytes.len() as u64 <= MAX_FILE_SIZE
        && cfb::CompoundFile::open(Cursor::new(bytes))
            .is_ok_and(|file| file.is_stream("/WordDocument"))
}

pub(super) fn check_size(size: u64) -> Result<(), FormatError> {
    if size > MAX_FILE_SIZE {
        return Err(FormatError::LegacyWord("文件大小超过 256 MB。"));
    }
    Ok(())
}

/// rwml generates decimal lists without w:start. Its lists count from
/// one, but Word interprets a missing start as zero. Set it in the new
/// package so that the editor and the saved DOCX show the same numbers.
fn list_starts(package: Vec<u8>) -> Result<Vec<u8>, kernova_ooxml::OpcError> {
    const PART: &str = "word/numbering.xml";
    let mut editor = kernova_ooxml::edit::Editor::open(&package)?;
    let Some(mut tree) = editor.tree(PART, &[])? else {
        return Ok(package);
    };
    for list in tree.root.elements_mut().filter(|e| e.is("w:abstractNum")) {
        for level in list.elements_mut().filter(|e| e.is("w:lvl")) {
            if level.child("w:start").is_none()
                && level.child("w:numFmt").and_then(|e| e.attr("w:val")) == Some("decimal")
            {
                level
                    .child_or_insert("w:start", &["w:start", "w:numFmt"])
                    .set_attr("w:val", "1");
            }
        }
    }
    editor.put_tree(PART, &tree)?;
    Ok(editor.finish()?.bytes)
}

pub(super) fn import(bytes: &[u8]) -> Result<Imported, FormatError> {
    check_size(bytes.len() as u64)?;
    // Do not send a renamed ZIP through a second DOCX parser.
    if !bytes.starts_with(OLE) {
        return Err(FormatError::LegacyWord(
            "文件内容与 .doc 扩展名不符，请检查原文件格式。",
        ));
    }
    let package =
        std::panic::catch_unwind(|| rwml::Document::open(bytes).map(|document| document.to_docx()))
            .map_err(|_| DAMAGED)?
            .map_err(|error| match error {
                rwml::Error::Encrypted { .. } => {
                    FormatError::LegacyWord("文件已加密，请先在原应用中解密。")
                }
                rwml::Error::UnsupportedVersion(_) => {
                    FormatError::LegacyWord("暂不支持 Word 6.0/95，请先另存为 .docx。")
                }
                _ => DAMAGED,
            })?;
    let package = list_starts(package).map_err(|_| DAMAGED)?;
    let mut imported = kernova_docx::import(&package)?;
    imported.warnings.insert(
        0,
        "已导入旧版 Word 文档。复杂排版可能变化，宏不会保留。请另存为 .docx 或 .knd。".into(),
    );
    Ok(imported)
}
