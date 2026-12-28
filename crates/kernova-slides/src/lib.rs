//! Kernova's presentation model.
//!
//! A [`Presentation`] is a list of [`Slide`]s of one [`SlideSize`], each
//! holding [`Shape`]s from back to front: shapes drawn from a preset
//! geometry that may hold text (text boxes, rectangles, lines,
//! placeholders), pictures and simple tables. Slides and shapes have
//! stable ids ([`SlideId`], [`ShapeId`]), and the pictures' data is kept
//! once in [`Presentation::images`].
//!
//! Lengths are in EMU, as in Office Open XML: 914 400 to the inch and
//! 12 700 to the point. Font sizes are in points. Formatting left as
//! `None` is inherited from the slide master, as in PowerPoint.
//!
//! Every change goes through [`Presentation::edit`], which records a
//! [`Transaction`]; [`History`] undoes and redoes them exactly, and a
//! failed edit leaves the presentation as it was. What an edit did is
//! recorded setting by setting and letter by letter, so an earlier one can
//! be taken back under later ones, and two made at once both hold. A
//! presentation may have no slides at all, as PowerPoint allows.
//!
//! [`Presentation::outline`] and [`Presentation::plain_text`] give the
//! presentation's text, for search and for AI tools.

mod attribute;
mod builds;
mod objects;
pub use builds::{Entrance, Timeline};
pub use objects::{Binding, MAX_CLIP, clip_format, connected_frame};
mod comments;
mod error;
mod excerpt;
mod history;
mod id;
mod lines;
mod meet;
mod origin;
mod presentation;
mod shape;
mod slide;
mod step;
#[cfg(test)]
mod testing;
mod theme;
mod themed;
mod transaction;
mod transition;

pub use attribute::{MetaAttribute, ShapeAttribute, SlideAttribute, ThemeAttribute};
use kernova_shapes::text;

pub use comments::CommentPlace;
pub use error::EditError;
pub use history::History;
pub use id::{ShapeId, SlideId};
pub use lines::{LineChange, TableAxis, TableLine};
pub use origin::FileOrigin;
pub use presentation::{
    EMU_PER_INCH, EMU_PER_PIXEL, EMU_PER_POINT, MAX_SLIDE_SIDE, MIN_SLIDE_SIDE, OutlineEntry,
    Presentation, PresentationBuilder, SlideSize,
};
pub use shape::{
    DARK_TABLE_STYLE, DEFAULT_TABLE_STYLE, MAX_TABLE_SIZE, Placeholder, PlaceholderKind, Shape,
    ShapeKind, Table, TableCell, TableRow, is_guid,
};
pub use slide::{Layout, PlaceholderTemplate, Slide, SlideProps};
pub use step::{Listed, Step, TextPlace};
pub use theme::{BAND_TINT, LIGHT_BAND_TINT, LINE_SHADE, Theme, shade, tint};
pub use transaction::{Transaction, Tx, ZOrder};

// The types the model shares with Kernova's documents.
pub use kernova_document::{
    Alignment, Color, ImageData, ImageFormat, ImageId, Metadata, Origin, SourceFile, VerticalAlign,
};
// What the three kinds of file share for how shapes look, for undo, and for
// themes.
pub use kernova_drawing::custom::{CustomGeometry, Freeform};
pub use kernova_drawing::style::{
    Cap, Compound, Corner, Dash, Effects, EndSize, Fill, Glow, Gradient, GradientShape,
    InnerShadow, Insets, Join, LineEnd, LineEndKind, MAX_STOPS, Mirror, Outline, Pattern,
    PatternFill, PictureColors, PictureFill, PictureId, PictureMode, Recolor, Reflection, Shadow,
    Stop,
};
pub use kernova_history::{Attribute, Change, Priority, RequestId, RequestState, Revision};
pub use kernova_review::{Author, Comment, CommentChange, CommentId, Moment, Stamp, Thread};
pub use kernova_shapes::text::{
    Bullet, MAX_FONT_SIZE, MAX_LEVEL, MAX_NUMBER_START, MIN_FONT_SIZE, NUMBER_SCHEMES, RunFormat,
    Spacing, TextBody, TextParagraph, TextRun, VerticalAnchor,
};
pub use kernova_shapes::{
    Adjustment, BodyAttribute, Crop, Form, Frame, FrameAttribute, Geometry, GeometryAttribute,
    MAX_ADJUSTMENTS, MAX_COORDINATE, MAX_LINE_WIDTH, PRESET_GEOMETRIES, ParagraphAttribute,
    Picture, PictureAttribute, PictureLook, Piece, RunAttribute, TextDelta, TextOp, image_of,
    is_preset_geometry, picture_fill,
};
pub use kernova_theme::{
    DEFAULT_THEME_NAME, FontPair, Palette, Share, ThemeColor, ThemeColors, ThemeFonts, ThemeSlot,
};
pub use transition::{
    Advance, Effect, MAX_ADVANCE_SECONDS, MAX_TRANSITION_SECONDS, OtherEffect, Side, Transition,
    Way,
};
