//! The AI assistant: which service answers, with a key of the user's own.
//!
//! The choice of service and model is kept with the rest of Kernova's state
//! ([`prefs`]); the keys are in the system's credential store and nowhere
//! else ([`keys`]). One form sets them all ([`form`]), in 设置 → AI and in the
//! sidebar while there is no key.
//!
//! The sidebar ([`panel`]) is the same one in every kind of window. What it
//! needs of the window's file is a [`surface::Surface`]; [`document`] is the
//! document window's.

mod document;
mod form;
mod keys;
mod panel;
mod prefs;
mod surface;
#[cfg(test)]
mod tests;

pub(crate) use form::ServiceForm;
pub(crate) use keys::Keys;
pub(crate) use panel::{Assistant, Closed};
pub use prefs::AiPrefs;

use crate::workspace::Workspace;
use gpui_kit::{App, AppContext as _, Context, Entity, WeakEntity, Window};
use kernova_editor::Editor;

/// The document window's sidebar.
pub(crate) fn for_document(
    editor: Entity<Editor>,
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<Assistant> {
    let surface = document::DocumentSurface::new(editor, workspace);
    cx.new(|cx| Assistant::new(Box::new(surface), window, cx))
}

/// Before any window: where the keys are kept.
pub(crate) fn init(keys: Keys, cx: &mut App) {
    cx.set_global(keys);
}

/// How wide the sidebar was left, in logical pixels.
pub(crate) fn width(cx: &App) -> Option<f32> {
    prefs::current(cx).width()
}

pub(crate) fn set_width(width: f32, cx: &mut App) {
    prefs::update(cx, |prefs| prefs.set_width(width));
}
