//! The AI assistant: which service answers, with a key of the user's own.
//!
//! The choice of service and model is kept with the rest of Kernova's state
//! ([`prefs`]); the keys are in the system's credential store and nowhere
//! else ([`keys`]). One form sets them all ([`form`]), in 设置 → AI and in the
//! sidebar while there is no key.
//!
//! The sidebar ([`panel`]) is the same one in every kind of window. What it
//! needs of the window's file is a [`surface::Surface`], of which each kind of
//! window has its own ([`document`], [`workbook`], [`slides`]). [`sidebar`]
//! puts it into the window.
//!
//! Beside the file it may use the tools of servers the user added
//! ([`outside`]), one call at a time, as the user allows.

mod document;
mod form;
mod keys;
mod outside;
mod panel;
mod prefs;
mod review;
mod side;
mod sidebar;
mod slides;
mod surface;
#[cfg(test)]
pub(crate) mod tests;
mod workbook;

pub(crate) use document::DocumentSurface;
pub(crate) use form::ServiceForm;
pub(crate) use keys::Keys;
pub(crate) use outside::OutsideSettings;
pub(crate) use panel::{Assistant, Closed};
pub use prefs::AiPrefs;
pub(crate) use sidebar::{Sidebar, SidebarHost, ToggleAssistant, bind_keys};
pub(crate) use slides::PresentationSurface;
pub(crate) use surface::Surface;
pub(crate) use workbook::WorkbookSurface;

use gpui_kit::App;

/// Before any window: where the keys are kept.
pub(crate) fn init(keys: Keys, cx: &mut App) {
    cx.set_global(keys);
    outside::links::init(cx);
}
