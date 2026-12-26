//! Laying out paragraphs into lines, and lines onto pages.
//!
//! Each paragraph is shaped once per stretch of text with one font size,
//! broken into lines by [`crate::breaking`], and the shaped text is split at
//! the line ends without being shaped again. A table cell's paragraphs are
//! laid out in the cell's width, with their lines moved to the cell's place
//! across the page.
//!
//! Lines are then placed on pages. What is on a page follows from where the
//! page starts and the text from there on, and from nothing before it. So
//! after an edit only the paragraphs it touched are laid out again, and only
//! the pages from there to the first one that starts where an old page did:
//! the rest are kept. [`DocumentLayout::update`] does that, told by the
//! edit's [`Changes`](kernova_document::Changes) where to look.
//!
//! A page has a paper of its own and is made of [`Region`]s, the parts of it
//! that text runs down: one per column, one below the other for sections
//! that share the page. Everything is placed from the page's top-left corner,
//! so only filling pages, and finding the text at a point, know of regions.
//!
//! Headers and footers are texts of their own, each laid out like a document
//! of one page that is as tall as it takes ([`PageStory`]).
//!
//! Where a text has tracked changes, its [`Look`] says how they show. All of
//! them are in the text as it is. To leave some out, the text as it is
//! without them is laid out instead, and [`places`] says where in the
//! document each of its characters is.
//!
//! Everything is laid out at 100% zoom, whatever the view shows, so lines
//! break the same at every zoom, on paper and in a PDF.

use gpui_kit::{Hsla, Pixels, SharedString, Size, px};
use kernova_document::{BlockId, Color, Styles, TableId};
use std::collections::HashMap;
use std::rc::Rc;

mod fields;
mod floating;
mod markup;
mod pages;
mod paragraph;
mod places;
mod sections;
mod shaped;
mod shown;
mod stories;
mod table;
mod update;

pub use floating::FloatingPicture;
pub(crate) use markup::AUTHOR_COLORS;
pub use markup::{AuthorColors, Look, Markup, Moves, author_color};
pub use pages::{Page, PageGeometry, PlacedLine, Region, RepeatedRows};
pub use paragraph::{
    ImageMark, LineLayout, Marker, ParagraphLayout, PlacedImage, TextPiece, text_metrics,
};
pub use places::{Caret, LineRef};
pub use shaped::Fragment;
pub(crate) use shaped::{char_xs, slice_runs};
pub use stories::PageStory;
pub use table::CellBox;
pub use update::Relaid;

/// Screen pixels per point at 100% zoom: 96 dpi, as Word on Windows shows.
pub const PX_PER_PT: f32 = 96.0 / 72.0;
/// Font size of text whose styles set none, in points.
pub const DEFAULT_FONT_SIZE_PT: f32 = 10.5;
/// Width drawn for a selected paragraph end, in points.
const PARAGRAPH_MARK_PT: f32 = 4.0;

/// Points as pixels at 100% zoom, which layouts are measured in.
pub fn pt(points: f32) -> Pixels {
    px(points * PX_PER_PT)
}

/// The whole document laid out on pages.
#[derive(Clone, Debug)]
pub struct DocumentLayout {
    /// At least one page, even of an empty document.
    pub pages: Vec<Rc<Page>>,
    /// How tall the pages before each one are together, by the same indices.
    tops: Vec<Pixels>,
    /// The width of the widest page.
    widest: Pixels,
    /// Whether pages can share a row without changing its height or width.
    pub(crate) uniform_paper: bool,
    /// Where each page starts and how far it looked, by the same indices.
    starts: Vec<pages::PageStart>,
    /// Which page of the document each one is, by the same indices.
    sheets: Vec<sections::Sheet>,
    /// Each block of the document, in order.
    blocks: Vec<BlockLayout>,
    /// The index in `blocks` of each block.
    index: HashMap<BlockId, usize>,
    tables: HashMap<TableId, Rc<table::TableLayout>>,
    sections: Vec<sections::SectionLayout>,
    different_even: bool,
    stories: stories::Stories,
    /// The styles this was laid out with, to see what a change to them
    /// touches.
    styles: Styles,
    look: Look,
    /// The text that is laid out, if the look leaves some of it out. The
    /// blocks are those of it then, and only [`places`] and who asks for it
    /// know that they are not the document's.
    shown: Option<shown::ShownText>,
}

/// A block laid out, and where it is.
#[derive(Clone, Debug)]
struct BlockLayout {
    id: BlockId,
    paragraph: Rc<ParagraphLayout>,
    /// The list item it is, and which one it is of those at its level.
    item: Option<crate::numbering::Item>,
    cell: Option<CellPlace>,
    /// The width of the text around it, and the most height a picture in it
    /// can take.
    room: Size<Pixels>,
    /// What each of its fields shows.
    fields: Vec<SharedString>,
    /// Its first line.
    first_line: LineRef,
    state: State,
}

/// Where in a table a block is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CellPlace {
    table: TableId,
    /// How many of the table's blocks are before it.
    offset: usize,
    /// The index of its cell in the table's layout.
    cell: usize,
    /// The left edge and the width its text was laid out in.
    left: Pixels,
    width: Pixels,
}

/// What an update has to do about a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    /// Nothing: it is as it was.
    Clean,
    /// Place it again: something about its place changed.
    Moved,
    /// Lay it out again and place it again.
    Stale,
}

pub fn to_hsla(color: Color) -> Hsla {
    let rgb = (u32::from(color.r) << 16) | (u32::from(color.g) << 8) | u32::from(color.b);
    gpui_kit::rgb(rgb).into()
}
