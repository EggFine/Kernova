//! Markdown import and export for Kernova documents.
//!
//! Markdown covers a subset of the document model, so export drops what it
//! cannot express (fonts, colors, alignment, spacing) and import reports what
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
//! | table rows                     | `Normal` paragraphs, cells separated by `'\t'`, header bold (warns) |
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

use kernova_document::{Document, Imported};

/// Reads CommonMark with the GitHub extensions into a document.
pub fn import(text: &str) -> Imported {
    import::import(text)
}

/// Writes a document as CommonMark.
pub fn export(doc: &Document) -> String {
    export::export(doc)
}
