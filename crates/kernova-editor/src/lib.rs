//! Kernova's document editor: a GPUI view that shows a document as pages,
//! like Word's print layout, and edits it with the keyboard, the mouse and
//! input methods.
//!
//! - [`breaking`] decides where lines may break in mixed Chinese and Latin
//!   text.
//! - [`layout`] lays paragraphs out into lines and pages.
//! - [`Editor`] holds the document, selection and undo history and handles
//!   commands; its element paints the pages.

pub mod actions;
pub mod breaking;
mod editor;
mod element;
pub mod fonts;
pub mod layout;
pub mod links;
pub mod numbering;
pub mod pdf;

pub use editor::{
    Editor, EditorEvent, Formatting, MAX_ZOOM, MIN_ZOOM, PageTextKind, SearchStatus, Selection,
    TableCommand, TablePlace,
};

/// Registers the editor's key bindings. Call once at startup.
pub fn init(cx: &mut gpui_kit::App) {
    actions::bind_keys(cx);
}
