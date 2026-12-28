//! Worksheets.

use crate::objects::Objects;
use crate::{AutoFilter, Cell, CellRange, CellRef, Cells, Comment, CommentId, Note};
use kernova_theme::Color;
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

/// A paper size of Excel's list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paper {
    #[default]
    A4,
    A3,
    A5,
    /// JIS B5, 18.2 cm by 25.7 cm, as Excel's B5 (JIS).
    B5,
    Letter,
    Legal,
}

impl Paper {
    pub const ALL: [Paper; 6] = [
        Paper::A4,
        Paper::A3,
        Paper::A5,
        Paper::B5,
        Paper::Letter,
        Paper::Legal,
    ];

    /// What Excel's list calls it.
    pub fn label(self) -> &'static str {
        match self {
            Paper::A4 => "A4（21 x 29.7 厘米）",
            Paper::A3 => "A3（29.7 x 42 厘米）",
            Paper::A5 => "A5（14.8 x 21 厘米）",
            Paper::B5 => "B5 (JIS)（18.2 x 25.7 厘米）",
            Paper::Letter => "Letter（21.59 x 27.94 厘米）",
            Paper::Legal => "Legal（21.59 x 35.56 厘米）",
        }
    }

    /// Width and height upright, in points.
    pub fn points(self) -> (f32, f32) {
        match self {
            Paper::A4 => (595.28, 841.89),
            Paper::A3 => (841.89, 1190.55),
            Paper::A5 => (419.53, 595.28),
            Paper::B5 => (515.91, 728.50),
            Paper::Letter => (612.0, 792.0),
            Paper::Legal => (612.0, 1008.0),
        }
    }

    /// The `paperSize` code of a `.xlsx` file.
    pub fn xlsx_code(self) -> u32 {
        match self {
            Paper::Letter => 1,
            Paper::Legal => 5,
            Paper::A3 => 8,
            Paper::A4 => 9,
            Paper::A5 => 11,
            Paper::B5 => 13,
        }
    }

    pub fn from_xlsx_code(code: u32) -> Option<Paper> {
        Paper::ALL
            .into_iter()
            .find(|paper| paper.xlsx_code() == code)
    }

    fn is_default(&self) -> bool {
        *self == Paper::default()
    }
}

/// How big a sheet prints (调整为合适大小): at a percentage of its size, or
/// shrunk to so many pages wide and tall, 0 leaving that way free.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PageScale {
    Percent(u16),
    FitTo { wide: u32, tall: u32 },
}

impl Default for PageScale {
    fn default() -> Self {
        PageScale::Percent(100)
    }
}

impl PageScale {
    fn is_default(&self) -> bool {
        *self == PageScale::default()
    }
}

/// How a sheet prints, as Excel's 页面设置 keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PageSetup {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub landscape: bool,
    #[serde(skip_serializing_if = "Paper::is_default")]
    pub paper: Paper,
    #[serde(skip_serializing_if = "PageScale::is_default")]
    pub scale: PageScale,
    /// What prints in place of everything the sheet uses (打印区域).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub print_area: Option<CellRange>,
    /// Whether the gridlines print.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gridlines: bool,
}

impl PageSetup {
    pub fn is_default(&self) -> bool {
        *self == PageSetup::default()
    }

    /// The paper's width and height as it lies, in points.
    pub fn page_points(&self) -> (f32, f32) {
        let (w, h) = self.paper.points();
        if self.landscape { (h, w) } else { (w, h) }
    }
}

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
    /// How the sheet prints.
    #[serde(skip_serializing_if = "PageSetup::is_default")]
    pub page: PageSetup,
    /// The lines between cells left off the screen (视图 → 网格线 off).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gridlines_hidden: bool,
    /// The row and column headings left off the screen (视图 → 标题 off).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub headings_hidden: bool,
    /// The zoom the sheet shows at, in percent from 10 to 400, where not
    /// 100%.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<u16>,
    /// 筛选: the range with the buttons on its headings, its conditions
    /// and the rows they hide.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<AutoFilter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub highlights: Vec<crate::analysis::Highlight>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub visuals: Vec<crate::analysis::VisualRule>,
    /// A pivot owned by this result sheet. Its visible values come from the
    /// dynamic formula at A1; native XLSX stores a real pivot cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pivot: Option<crate::analysis::Pivot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<crate::structured::Table>,
    /// 批注: what people say about cells and reply to that.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub comments: BTreeMap<CommentId, Comment<CellRef>>,
    /// 备注, by their cells.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub notes: BTreeMap<CellRef, Note>,
}

/// A worksheet: its id, name and layout, and its cells, kept sparsely.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub(crate) id: SheetId,
    pub(crate) props: SheetProps,
    #[serde(default, skip_serializing_if = "Cells::is_empty")]
    pub(crate) cells: Cells,
    /// What lies over the cells.
    #[serde(default, skip_serializing_if = "Objects::is_empty")]
    pub(crate) objects: Objects,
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
        self.cells.iter()
    }

    /// Those of a range, row by row.
    pub fn cells_in(&self, range: CellRange) -> impl Iterator<Item = (CellRef, &Cell)> {
        self.cells.range(range)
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
        if self.filtered_out(row) {
            return 0.0;
        }
        self.props
            .rows
            .get(&row)
            .copied()
            .unwrap_or(DEFAULT_ROW_HEIGHT)
    }

    /// Whether the sheet's 筛选 hides the row.
    pub fn filtered_out(&self, row: u32) -> bool {
        self.props
            .filter
            .as_ref()
            .is_some_and(|filter| filter.hidden.contains(&row))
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
        let merges = self.props.merges.iter().copied();
        self.cells
            .bounds()
            .into_iter()
            .chain(merges)
            .reduce(CellRange::around)
    }
}

/// The most characters a sheet's name has.
pub(crate) const MOST_SHEET_NAME: usize = 31;

/// Whether a sheet name is one Excel accepts: 1 to 31 characters, none of
/// `: \ / ? * [ ]`, not starting or ending with an apostrophe.
pub fn is_valid_sheet_name(name: &str) -> bool {
    let count = name.chars().count();
    (1..=MOST_SHEET_NAME).contains(&count)
        && !name.contains([':', '\\', '/', '?', '*', '[', ']'])
        && !name.starts_with('\'')
        && !name.ends_with('\'')
        && name.chars().all(|c| !c.is_control())
}

/// Whether two sheet names are the same to Excel, which ignores case.
pub fn same_sheet_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}
