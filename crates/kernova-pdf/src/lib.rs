//! Reading the text of PDF files into Kernova documents.
//!
//! A PDF keeps where each glyph is drawn, not paragraphs, so [`import`]
//! reads the glyphs of every page with their places (through `hayro`, which
//! also understands CID fonts, CMaps and `ToUnicode` maps, so Chinese text
//! comes out as text) and puts them back together: glyphs on one baseline
//! become a line, and lines become paragraphs where nothing says otherwise
//! (a line that ends well short of the text's width, a larger gap, another
//! font size, an indented or outdented line, a bullet). Chinese lines join
//! without a space and Latin lines with one; a Latin word hyphenated at a
//! line's end is joined again. Each page after the first starts with a
//! page break, and the title, author and subject come from the file's
//! Info dictionary.
//!
//! What a PDF has beyond its text (the layout, fonts, pictures, tables as
//! tables) is not read; [`Imported::warnings`] says so in Chinese, once for
//! each kind of loss. A PDF without text, such as a scan, gives a document
//! with one empty paragraph and a warning that says why.
//!
//! The parser runs on untrusted files: input is limited in size, pages and
//! characters, compressed streams are measured before they are decoded, and
//! a panic in the parser becomes [`PdfError::Damaged`].

mod extract;
mod layout;
mod text;

use kernova_document::Imported;

/// The largest PDF file [`import`] reads, in bytes.
pub const MAX_FILE_SIZE: usize = 256 * 1024 * 1024;
/// The most pages [`import`] reads; later pages are left out, with a
/// warning.
pub const MAX_PAGES: usize = 2000;
/// The most characters [`import`] reads; the rest are left out, with a
/// warning.
pub const MAX_CHARS: usize = 5_000_000;
/// The most bytes a stream other than a picture may decode to.
pub const MAX_STREAM_SIZE: usize = 64 * 1024 * 1024;
/// The most bytes all streams other than pictures may decode to together.
pub const MAX_DECODED_SIZE: usize = 512 * 1024 * 1024;

/// Why a PDF file could not be read.
///
/// The messages are written for the person using Kernova, in Chinese like
/// the rest of the interface.
#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    /// The file is not a PDF, or too damaged to read.
    #[error("这个文件不是有效的 PDF 文件，可能已经损坏。")]
    Invalid,
    /// The parser failed partway through the file.
    #[error("这个 PDF 文件已经损坏，Kernova 无法读取其中的文字。\n详细信息：{0}")]
    Damaged(String),
    /// The file is protected with a password needed to open it.
    #[error("这个 PDF 文件设置了打开密码，Kernova 暂时无法打开加了密码的 PDF。")]
    Encrypted,
    /// The file is encrypted in a way the parser does not know.
    #[error("这个 PDF 文件使用了 Kernova 不支持的加密方式，无法打开。")]
    UnsupportedEncryption,
    /// The file, or a stream in it, is larger than Kernova reads.
    #[error("这个 PDF 文件太大，Kernova 无法打开。\n详细信息：{0}")]
    TooLarge(String),
}

/// Reads the text of a PDF file into a document.
///
/// The document holds the text of each page in reading order as plain
/// paragraphs, with a page break before each page after the first; text
/// much larger than the rest becomes headings. Pictures, tables as tables,
/// fonts and the layout of the pages are not carried over; each kind of
/// loss is reported once in [`Imported::warnings`].
pub fn import(bytes: &[u8]) -> Result<Imported, PdfError> {
    if bytes.len() > MAX_FILE_SIZE {
        return Err(PdfError::TooLarge(format!(
            "文件有 {} MB，Kernova 最多读取 {} MB。",
            bytes.len() / (1024 * 1024),
            MAX_FILE_SIZE / (1024 * 1024)
        )));
    }
    // A PDF starts with `%PDF-`, though readers allow junk before it.
    let head = &bytes[..bytes.len().min(1024)];
    if !head.windows(5).any(|window| window == b"%PDF-") {
        return Err(PdfError::Invalid);
    }
    // The parser is written to cope with broken files, but a panic in it
    // must not take the program down.
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| extract::read(bytes)));
    let pages = match read {
        Ok(result) => result?,
        Err(panic) => {
            let message = panic
                .downcast_ref::<&str>()
                .map(|message| message.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "读取时出错".into());
            return Err(PdfError::Damaged(message));
        }
    };
    Ok(layout::build(pages))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_is_thread_safe() {
        fn assert_traits<E: std::error::Error + Send + Sync + 'static>() {}
        assert_traits::<PdfError>();
    }

    #[test]
    fn what_is_not_a_pdf_is_refused() {
        assert!(matches!(import(b""), Err(PdfError::Invalid)));
        assert!(matches!(
            import(b"PK\x03\x04 not a pdf"),
            Err(PdfError::Invalid)
        ));
        assert!(matches!(
            import(b"%PDF-1.7\nnothing else"),
            Err(PdfError::Invalid | PdfError::Damaged(_))
        ));
    }
}
