//! Kernova's spreadsheet model.
//!
//! A [`Workbook`] holds [`Sheet`]s, each a sparse grid of [`Cell`]s
//! addressed by [`CellRef`] (`A1`, zero-based inside), and a list of shared
//! [`CellStyle`]s that cells name by [`StyleId`]. A cell holds a [`Value`]
//! (empty, a number, text, a logical value or an error) or a formula with
//! the value it last gave. Sheets have stable ids ([`SheetId`], `ws1`).
//!
//! Formulas are read by [`formula::parse`] into a tree that prints back as
//! text, and evaluated with Excel's rules for the functions in
//! [`formula::FUNCTIONS`]. After each edit the workbook recalculates the
//! formulas that depend on what changed; a formula that refers to itself,
//! directly or through other cells, gives [`CellError::Circular`]. One that
//! gives an array spills it over the empty cells around it
//! ([`Workbook::spill_at`]). Formulas Kernova cannot evaluate (unknown
//! functions, table references) keep the value they had, as read from a
//! file.
//!
//! Every change goes through [`Workbook::edit`], which records a
//! [`Transaction`]; [`History`] undoes and redoes them exactly, and a
//! failed edit leaves the workbook as it was. Inserting or deleting rows
//! and columns, and renaming or deleting sheets, rewrite the references in
//! every sheet's formulas as Excel does.
//!
//! [`format`] shows values in Excel's General format and in common number
//! formats; [`csv`] reads and writes CSV.

pub mod analysis;
mod arrays;
mod attribute;
mod beside;
mod calc;
mod cell;
mod cells;
mod changes;
mod chart;
pub mod cleanup;
mod comments;
pub mod csv;
mod error;
mod excerpt;
pub mod format;
pub mod formula;
mod history;
mod inherit;
mod input;
mod lay;
mod meet;
mod object;
mod objects;
mod rearrange;
mod series;
mod settings;
mod sheet;
mod sort;
mod step;
pub mod structured;
mod style;
#[cfg(test)]
mod testing;
mod themed;
mod trail;
mod transaction;
mod workbook;

pub use attribute::{KindAttribute, ObjectAttribute};
pub use calc::Calculation;
pub use cell::{
    BadAddress, Cell, CellContent, CellError, CellRange, CellRef, Extent, MAX_COLS, MAX_ROWS,
    Value, column_name, parse_column,
};
pub use cells::Cells;
pub use changes::{Changes, SheetChanges};
pub use chart::{ChartRange, SeriesIn};
pub use comments::Note;
pub use error::{EditError, InvalidWorkbook};
pub use history::History;
pub use input::{Input, long_digits, parse_input, parse_input_in, parse_number, typed_text};
pub use lay::{EMU_PER_PIXEL, column_pixels, row_pixels};
pub use object::{Anchor, Corner, Object, ObjectId, ObjectKind, SheetShape};
pub use objects::Arrange;
pub use rearrange::{Rearrange, Reworded};
pub use series::{DateUnit, FillDirection, PasteOptions, PasteWhat, Series, SeriesType};
pub use settings::SheetSetting;
pub use sheet::{
    DEFAULT_COLUMN_WIDTH, DEFAULT_ROW_HEIGHT, MAX_COLUMN_WIDTH, MAX_ROW_HEIGHT, PageScale,
    PageSetup, Paper, Sheet, SheetId, SheetProps, is_valid_sheet_name, same_sheet_name,
};
pub use sort::{
    AutoFilter, ColumnFilter, Condition, FilterOp, SortKey, SortOptions, compare_values, sort_order,
};
pub use step::{CellChange, ContentChange, SheetList, Step};
pub use style::{
    BorderKind, BorderLine, Borders, CellStyle, DEFAULT_FONT, DEFAULT_FONT_SIZE, HAlign, StyleId,
    VAlign,
};
pub use trail::{Change, Placed};
pub use transaction::{CopiedCells, Transaction, Tx, is_evaluable, normalize_formula};
pub use workbook::{DefinedName, Workbook, WorkbookBuilder, is_valid_name};

// The types the model shares with Kernova's documents.
pub use kernova_chart::Chart;
pub use kernova_document::{ImageData, ImageFormat, ImageId, Metadata, Origin, SourceFile};
pub use kernova_review::{Author, Comment, CommentId, Moment, Stamp, Thread};
pub use kernova_shapes::{Crop, Form, Frame, Geometry, Picture, PictureLook, ShapeError};
pub use kernova_theme::{
    Color, FontPair, Palette, Share, Theme, ThemeColor, ThemeColors, ThemeFonts, ThemeSlot,
};
// What the three kinds of file share for undo.
pub use kernova_history::{Priority, RequestId, RequestState, Revision, Side};
