//! Shapes, as Office draws them: what the documents, workbooks and
//! presentations of Kernova share for everything that is drawn rather than
//! typed.

mod affine;
mod formula;
pub mod geometry;
mod path;
pub mod presets;

pub use affine::Affine;
pub use formula::FormulaError;
pub use path::{Path, Rect, Segment};
