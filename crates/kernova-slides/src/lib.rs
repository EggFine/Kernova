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
//! failed edit leaves the presentation as it was. A presentation may have
//! no slides at all, as PowerPoint allows.
//!
//! [`Presentation::outline`] and [`Presentation::plain_text`] give the
//! presentation's text, for search and for AI tools.

mod error;
mod excerpt;
mod history;
mod id;
mod origin;
mod presentation;
mod shape;
mod slide;
mod text;
mod theme;
mod themed;
mod transaction;
mod transition;

pub use error::EditError;
pub use history::History;
pub use id::{ShapeId, SlideId};
pub use origin::FileOrigin;
pub use presentation::{
    EMU_PER_INCH, EMU_PER_PIXEL, EMU_PER_POINT, MAX_SLIDE_SIDE, MIN_SLIDE_SIDE, OutlineEntry,
    Presentation, PresentationBuilder, SlideSize,
};
pub use shape::{
    Adjustment, Crop, DEFAULT_TABLE_STYLE, Dash, Frame, Geometry, LineEnd, MAX_ADJUSTMENTS,
    MAX_COORDINATE, MAX_LINE_WIDTH, MAX_TABLE_SIZE, Outline, PRESET_GEOMETRIES, Picture,
    Placeholder, PlaceholderKind, Shape, ShapeKind, Table, TableCell, TableRow, is_guid,
    is_preset_geometry,
};
pub use slide::{Layout, PlaceholderTemplate, Slide, SlideProps};
pub use text::{
    Bullet, MAX_FONT_SIZE, MAX_LEVEL, MAX_NUMBER_START, MIN_FONT_SIZE, NUMBER_SCHEMES, RunFormat,
    Spacing, TextBody, TextParagraph, TextRun, VerticalAnchor,
};
pub use theme::{
    BAND_TINT, Background, BackgroundPicture, Gradient, GradientStop, LIGHT_BAND_TINT, LINE_SHADE,
    MAX_GRADIENT_STOPS, Recolor, Theme, shade, tint,
};
pub use transaction::{Step, Transaction, Tx, ZOrder};

// The types the model shares with Kernova's documents.
pub use kernova_document::{
    Alignment, Color, ImageData, ImageFormat, ImageId, Metadata, Origin, SourceFile, VerticalAlign,
};
// What the three kinds of file share for undo, and for themes.
pub use kernova_history::{RequestId, RequestState, Revision};
pub use kernova_theme::{
    DEFAULT_THEME_NAME, FontPair, Palette, Share, ThemeColor, ThemeColors, ThemeFonts, ThemeSlot,
};
pub use transition::{
    Advance, Effect, MAX_ADVANCE_SECONDS, MAX_TRANSITION_SECONDS, OtherEffect, Side, Transition,
    Way,
};
