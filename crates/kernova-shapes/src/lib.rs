//! The shapes Kernova's presentations and workbooks share: preset
//! geometries with their fill, line, effects and text, and pictures.
//!
//! What a shape looks like is [`kernova_drawing`]'s; this crate adds what
//! says something, the text, and how a file keeps it all. Each kind of file
//! adds where its shapes are: on a slide, or over a sheet's cells.
//!
//! Lengths are in EMU, as in Office Open XML: 914 400 to the inch and
//! 12 700 to the point. Font sizes are in points.

mod error;
mod geometry;
pub mod text;

pub use error::ShapeError;
pub use geometry::{
    Adjustment, Crop, Frame, Geometry, MAX_ADJUSTMENTS, MAX_COORDINATE, MAX_LINE_WIDTH,
    PRESET_GEOMETRIES, Picture, check_fill, image_of, is_preset_geometry, picture_fill,
};
