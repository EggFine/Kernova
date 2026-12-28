//! Markdown import and export for Kernova documents.
//!
//! Markdown covers a subset of the document model, so export drops what it
//! cannot express (fonts, colors, alignment, spacing, column widths) and import reports what
//! it had to approximate in [`Imported::warnings`].
//!
//! Import reads CommonMark with the GitHub extensions (tables, task lists,
//! strikethrough, footnotes) and YAML front matter. Export writes CommonMark
//! (plus `~~strikethrough~~`) that imports back to the same paragraphs: each
//! paragraph's inline Markdown is parsed again before it is written, and
//! formatting that would not survive is simplified until it does (see
//! `inline.rs`). Exporting an imported document therefore gives the same
//! Markdown again.
//!
//! # Mapping
//!
//! | Markdown                       | Document                                                |
//! |--------------------------------|---------------------------------------------------------|
//! | `#` … `######`, setext         | `Heading1` … `Heading6`; export writes any style with an outline level, and `Title` as `#` |
//! | paragraph                      | `Normal`                                                |
//! | `>` block quote                | `Quote`: nested quotes flatten, quoted headings become `Quote` paragraphs |
//! | fenced / indented code         | one `CodeBlock` paragraph, lines joined with `'\n'`     |
//! | `---`                          | an empty `HorizontalRule` paragraph                     |
//! | `-` / `1.` lists               | one [`ListId`](kernova_document::ListId) per Markdown list, level = nesting depth; later paragraphs of an item are indented instead |
//! | `- [ ]` / `- [x]`              | item text starting with `☐ ` / `☑ `                     |
//! | `*em*`, `**strong**`, `~~s~~`  | italic, bold, strikethrough                             |
//! | `` `code` ``                   | the `InlineCode` character style                        |
//! | `[text](url)`, `<url>`         | `link` plus the `Hyperlink` character style             |
//! | hard / soft line break         | `'\n'` / a space, or nothing between Chinese or Japanese characters |
//! | GFM tables                     | tables, the header a heading row; `<br>` separates a cell's paragraphs, column alignment aligns them; export writes the first row as the header |
//! | images, raw HTML, footnotes    | alt text, literal text, `[^label]` text (warns)         |
//! | front matter                   | [`Metadata`](kernova_document::Metadata)                |
//!
//! Export only writes a paragraph's direct run formatting, not what its style
//! adds (headings are bold through their style). It drops empty paragraphs
//! other than list items and rules, page breaks, and spaces and tabs at the
//! ends of lines, none of which Markdown can hold.

mod chars;
mod export;
mod front_matter;
mod import;
mod inline;
pub mod writing;

use kernova_document::{Document, ImageData, Imported, InlineImage};

/// Reads CommonMark with the GitHub extensions into a document. Images
/// given as `data:` URLs become pictures; others keep their alt text.
pub fn import(text: &str) -> Imported {
    import::import(text, &|_| None)
}

/// Reads Markdown as [`import`] does, asking `load` for the bytes of each
/// image that is not a `data:` URL, given its destination as written. An
/// image `load` does not find keeps its alt text.
pub fn import_with(text: &str, load: &dyn Fn(&str) -> Option<Vec<u8>>) -> Imported {
    import::import(text, load)
}

/// Writes a document as CommonMark, its images as `data:` URLs.
pub fn export(doc: &Document) -> String {
    export_with(doc, &|image| ImageLink {
        text: String::new(),
        to: data_url(doc.image(image.image)),
    })
}

/// How an image is written.
pub struct ImageLink {
    /// What it shows, in words.
    pub text: String,
    /// Where it is; an image that is nowhere is left out.
    pub to: String,
}

/// Writes a document as [`export`] does, with each image as `link` has it.
pub fn export_with(doc: &Document, link: &dyn Fn(&InlineImage) -> ImageLink) -> String {
    export::export(doc, link)
}

/// A picture as a `data:` URL, or nothing if there is no picture.
pub fn data_url(image: Option<&ImageData>) -> String {
    image.map_or_else(String::new, |image| {
        format!(
            "data:{};base64,{}",
            image.format.mime_type(),
            kernova_document::base64::encode(&image.bytes)
        )
    })
}
