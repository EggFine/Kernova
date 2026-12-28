//! Kernova's document model.
//!
//! A [`Document`] is a list of [`Block`]s, each with a stable [`BlockId`].
//! Paragraphs hold [`Run`]s of text with character formatting, a paragraph
//! style and direct paragraph formatting, at the level of detail DOCX needs.
//! Tables are paragraphs marked with their cell; see [`TableDef`]. Notes,
//! comments and other texts beside the body are stories; see [`StoryId`].
//! Markdown maps onto a subset of it.
//!
//! Every change goes through [`Document::edit`], which records a
//! [`Transaction`]. The editor, the AI assistant and MCP clients all use this
//! one path, so each of their changes can be undone with [`History`] and
//! carries the [`Origin`] that made it.
//!
//! Text offsets are byte offsets into a paragraph's text and must fall on
//! UTF-8 character boundaries. In run text, `'\n'` is a line break, `'\t'` a
//! tab and `'\u{c}'` (form feed) a page break.

mod attributes;
pub mod base64;
mod blocks;
mod changes;
mod comment;
pub mod compare;
mod diff;
mod document;
mod error;
mod excerpt;
mod field;
pub mod figure;
mod header_footer;
mod history;
mod id;
mod image;
mod join;
mod list;
mod number;
mod page;
mod paragraph;
pub mod photo;
pub mod scholar;
mod search;
mod section;
mod settle;
mod source;
mod step;
mod story;
mod style;
mod table;
#[cfg(test)]
mod testing;
mod themed;
mod tracked;
mod tracked_changes;
mod transaction;
mod transform;
mod tx;

pub use attributes::{
    ColumnAttribute, CommentAttribute, ListAttribute, MetaAttribute, PageAttribute,
    PageStoriesAttribute, ParagraphAttribute, ParagraphPropsAttribute, RowAttribute, RunAttribute,
    SectionAttribute, SettingsAttribute, StyleAttribute, TableAttribute, ThemeAttribute,
};
pub use changes::{BlocksReplaced, Changes};
pub use comment::{Comment, CommentMark, CommentMarks, CommentThread, CopiedThread};
pub use document::{
    Block, BlockContent, Document, DocumentBuilder, Imported, Metadata, Position, Range,
};
pub use error::EditError;
pub use field::{Field, FieldKind};
pub use header_footer::{FieldNames, PagePart, PageText};
pub use history::History;
pub use id::{BlockId, ListId, StyleId};
pub use image::{
    IMAGE_CHAR, ImageData, ImageFormat, ImageId, InlineImage, PictureOffset, PicturePlacement,
    PictureReference, PictureWrap, WrapPolygon, WrapSide,
};
pub use list::{ListDef, ListKind, ListLevel, ListRef, MAX_LIST_LEVEL};
pub use number::NumberFormat;
pub use page::{Margins, PageSetup, PaperSize};
pub use paragraph::{Paragraph, Run};
pub use search::find_in_text;
pub use section::{
    PageEdge, PageKind, PageStories, PaperDesign, Section, SectionId, SectionSpan, SectionStart,
    Settings, TextColumns, Watermark,
};
pub use source::SourceFile;
pub use step::{Lines, Part, Setting, Step, Stretch};
pub use story::{StoryId, StoryKind};
pub use style::Typography;
pub use style::{
    Alignment, LineSpacing, ParagraphProps, ResolvedParagraphStyle, RunProps, Style, StyleKind,
    StyleListing, Styles, VerticalAlign,
};
pub use table::{
    Area, AreaGrid, CellMerge, CellRef, LineId, MAX_TABLE_SIZE, MarginTable, TableColumn, TableDef,
    TableId, TableRow,
};
pub use tracked::{
    MoveId, NO_ONE, ParagraphFormat, ParagraphMark, ParagraphWas, Rare, RareAttribute, TextWas,
    TrackedEdit, TrackedParagraph, TrackedParagraphAttribute, TrackedRow, TrackedRowAttribute,
    TrackedText, TrackedTextAttribute,
};
pub use tracked_changes::{Shown, TrackedChange, TrackedKind, TrackedRange, View};
pub use transaction::Transaction;
pub use tx::Tx;

// What the three kinds of file share for undo, for comments, and for themes.
pub use kernova_history::{
    Attribute, Change, Origin, Priority, RequestId, RequestState, Revision, Side,
};
pub use kernova_review::{Author, Moment, Stamp};
pub use kernova_theme::{
    Color, FontPair, Palette, Share, Theme, ThemeColor, ThemeColors, ThemeFonts, ThemeSlot,
};

/// The line-break character in run text.
pub const LINE_BREAK: char = '\n';
/// The tab character in run text.
pub const TAB: char = '\t';
/// The page-break character in run text.
pub const PAGE_BREAK: char = '\u{c}';
/// The column-break character in run text.
pub const COLUMN_BREAK: char = '\u{e}';
