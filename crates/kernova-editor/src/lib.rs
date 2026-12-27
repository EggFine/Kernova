//! Kernova's document editor: a GPUI view that shows a document as pages,
//! like Word's print layout, and edits it with the keyboard, the mouse and
//! input methods.
//!
//! - [`breaking`] decides where lines may break in mixed Chinese and Latin
//!   text.
//! - [`layout`] lays paragraphs out into lines and pages.
//! - [`Editor`] holds the document, selection and undo history and handles
//!   commands; its element paints the pages.
//! - [`drawing`] draws shapes in windows and in PDFs.
//! - [`pdf`] writes documents as PDF, and [`slides_pdf`] presentations,
//!   with [`text_box`] laying out the text of their shapes and cells.
//! - [`slide_view`] draws slides in a window, [`sheet_view`] what lies over
//!   a sheet's cells, and [`chart_view`] charts that are in no file yet.

pub mod actions;
pub mod breaking;
pub mod card_stack;
pub mod chart_view;
pub mod drawing;
mod editor;
mod element;
pub mod fonts;
pub mod layout;
pub mod legible;
pub mod links;
pub mod numbering;
mod paint_text;
pub mod pdf;
mod shape_draw;
mod sheet_draw;
pub mod sheet_pdf;
pub mod sheet_view;
mod slide_draw;
pub mod slide_view;
pub mod slides_pdf;
pub mod slides_print;
pub mod style_preview;
mod style_sample;
mod table_style;
pub mod text_box;

pub use editor::pictures::{Arrange, PictureOrder, options as picture_menu};
pub use editor::{
    CardColumn, CaseChange, CommentAnchor, CommentPlaces, CopiedFormat, EditBy, Editor,
    EditorEvent, Formatting, MAX_FONT_SIZE, MAX_ZOOM, MIN_FONT_SIZE, MIN_ZOOM, NoteAnchor,
    PageScope, PageSettings, PageTextPlace, PictureOperation, Resolved, SCROLLBAR_WIDTH,
    SearchStatus, Selection, StyleLook, TableCommand, TablePlace, change_case, comment_text,
    count_words, goes_round, new_style_id, next_case, next_font_size, style_to_look,
};
pub use layout::{AuthorColors, Look, Markup, Moves, author_color};
pub use style_sample::style_sample;

/// Registers the editor's key bindings. Call once at startup.
pub fn init(cx: &mut gpui_kit::App) {
    actions::bind_keys(cx);
}
