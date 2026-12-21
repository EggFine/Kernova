//! Worksheets.

use crate::{Cell, CellRange, CellRef};
use kernova_document::Color;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

/// Stable identifier of a worksheet. Displayed and parsed as `ws<number>`,
/// for example `ws2`. Stable within a workbook and its native file; XLSX
/// does not keep it, so import numbers sheets afresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SheetId(pub u64);

impl fmt::Display for SheetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ws{}", self.0)
    }
}

impl FromStr for SheetId {
    type Err = std::num::ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.strip_prefix("ws").unwrap_or(s).parse().map(SheetId)
    }
}

/// Excel's default column width, in characters of the default font.
pub const DEFAULT_COLUMN_WIDTH: f64 = 8.43;
/// Excel's default row height, in points.
pub const DEFAULT_ROW_HEIGHT: f64 = 15.0;
/// The widest a column may be, in characters, as in Excel.
pub const MAX_COLUMN_WIDTH: f64 = 255.0;
/// The tallest a row may be, in points, as in Excel.
pub const MAX_ROW_HEIGHT: f64 = 409.0;

/// A sheet's name and layout: everything but its cells.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SheetProps {
    pub name: String,
    /// Column widths in characters of the default font, where not the
    /// default.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub columns: BTreeMap<u32, f64>,
    /// Row heights in points, where not the default.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub rows: BTreeMap<u32, f64>,
    /// Merged ranges, which do not overlap. The top left cell of each
    /// holds its content.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub merges: Vec<CellRange>,
    /// The top left cell that does not scroll: `B2` freezes the first row
    /// and the first column.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frozen: Option<CellRef>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_color: Option<Color>,
}

/// A worksheet: its id, name and layout, and its cells, kept sparsely.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub(crate) id: SheetId,
    pub(crate) props: SheetProps,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) cells: BTreeMap<CellRef, Cell>,
}

impl Sheet {
    pub fn id(&self) -> SheetId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.props.name
    }

    pub fn props(&self) -> &SheetProps {
        &self.props
    }

    pub fn hidden(&self) -> bool {
        self.props.hidden
    }

    pub fn cell(&self, at: CellRef) -> Option<&Cell> {
        self.cells.get(&at)
    }

    /// The cells that hold something or have a style, row by row.
    pub fn cells(&self) -> impl Iterator<Item = (CellRef, &Cell)> {
        self.cells.iter().map(|(at, cell)| (*at, cell))
    }

    pub fn cell_count(&self) -> usize {
        self.cells.len()
    }

    /// A column's width in characters.
    pub fn column_width(&self, col: u32) -> f64 {
        self.props
            .columns
            .get(&col)
            .copied()
            .unwrap_or(DEFAULT_COLUMN_WIDTH)
    }

    /// A row's height in points.
    pub fn row_height(&self, row: u32) -> f64 {
        self.props
            .rows
            .get(&row)
            .copied()
            .unwrap_or(DEFAULT_ROW_HEIGHT)
    }

    /// The merged range a cell is part of, if any.
    pub fn merge_at(&self, at: CellRef) -> Option<CellRange> {
        self.props
            .merges
            .iter()
            .copied()
            .find(|range| range.contains(at))
    }

    /// The smallest range holding every cell with content or a style, and
    /// every merge; `None` for an empty sheet.
    pub fn used_range(&self) -> Option<CellRange> {
        let mut bounds: Option<CellRange> = None;
        let mut add = |range: CellRange| {
            bounds = Some(match bounds {
                None => range,
                Some(b) => CellRange::new(
                    CellRef::new(
                        b.start.row.min(range.start.row),
                        b.start.col.min(range.start.col),
                    ),
                    CellRef::new(b.end.row.max(range.end.row), b.end.col.max(range.end.col)),
                ),
            });
        };
        for at in self.cells.keys() {
            add(CellRange::cell(*at));
        }
        for merge in &self.props.merges {
            add(*merge);
        }
        bounds
    }
}

/// Whether a sheet name is one Excel accepts: 1 to 31 characters, none of
/// `: \ / ? * [ ]`, not starting or ending with an apostrophe.
pub fn is_valid_sheet_name(name: &str) -> bool {
    let count = name.chars().count();
    (1..=31).contains(&count)
        && !name.contains([':', '\\', '/', '?', '*', '[', ']'])
        && !name.starts_with('\'')
        && !name.ends_with('\'')
        && name.chars().all(|c| !c.is_control())
}

/// Whether two sheet names are the same to Excel, which ignores case.
pub fn same_sheet_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}
