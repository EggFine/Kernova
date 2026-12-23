//! Charts: their data and formatting as Office files have them, laid out
//! and drawn on any surface.

mod attribute;
mod axes;
pub mod combo;
mod data;
pub mod dates;
mod dense;
pub mod elements;
pub mod kinds;
mod labels;
pub mod layout;
mod legend;
mod look;
pub mod model;
pub mod numerals;
pub mod pick;
pub mod picture;
mod plot;
pub mod recommend;
mod restyle;
pub mod scale;
mod solid;
mod space;
pub mod stats;
mod table;
mod taken;
mod text;
mod visit;

pub use attribute::{
    AxesAttribute, AxisAttribute, ChartAttribute, DataTableAttribute, GroupAttribute,
    LegendAttribute, Listing, LookAttribute, PartAttribute, PlotsAttribute, PointAttribute,
    SeriesAttribute, TextAttribute, TitleAttribute, WallsAttribute,
};
pub use kinds::{ChartKind, Family, Table};
pub use layout::{Env, Phrases};
pub use model::Chart;
pub use numerals::{Numerals, PlainNumerals};
pub use picture::{Mark, Part, Picture, SeriesAt};
