//! Shapes, as Office draws them: what the documents, workbooks and
//! presentations of Kernova share for everything that is drawn rather than
//! typed.
//!
//! A shape is a [`geometry`] worked out at a size, a [`style`] (its fill,
//! outline and effects) and a [`Frame`] it is placed in.
//! [`draw_shape`] draws it on a [`Canvas`]: the window, a PDF page, or a
//! picture in memory ([`raster`]). Nothing here knows of GPUI.

mod affine;
pub mod canvas;
mod color;
pub mod custom;
mod draw;
mod effects;
#[cfg(feature = "fonts")]
pub mod fonts;
mod formula;
mod frame;
pub mod geometry;
mod kept;
#[cfg(feature = "fonts")]
pub mod letters;
pub mod line;
mod path;
pub mod pattern;
mod picture;
pub mod presets;
pub mod raster;
mod recording;
pub mod style;

pub use affine::Affine;
pub use canvas::{Bitmap, Canvas, Paint};
pub use color::Rgba;
pub use draw::{NoPictures, Pictures, Scene, color_at, draw_shape, paint_of};
pub use effects::{Subject, draw_with_effects, look_key};
pub use formula::FormulaError;
pub use frame::{Frame, GroupFrame};
pub use kept::PictureCache;
pub use kernova_theme::{Color, Palette, Share, ThemeColor, ThemeColors, ThemeSlot};
pub use path::{Path, Rect, Segment};
pub use picture::{Adjustment, Form, PictureLook, draw_form, draw_picture, freeform_if_sound};
pub use recording::{LatePicture, Recording};
