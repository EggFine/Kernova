//! The AI assistant: which service answers, with a key of the user's own.
//!
//! The choice of service and model is kept with the rest of Kernova's state
//! ([`prefs`]); the keys are in the system's credential store and nowhere
//! else ([`keys`]). One form sets them all ([`form`]), in 设置 → AI.

mod form;
mod keys;
mod prefs;
#[cfg(test)]
mod tests;

pub(crate) use form::ServiceForm;
pub(crate) use keys::Keys;
pub use prefs::AiPrefs;

use gpui_kit::App;

/// Before any window: where the keys are kept.
pub(crate) fn init(keys: Keys, cx: &mut App) {
    cx.set_global(keys);
}
