//! Shapes on a slide: their place, and what they show.

use crate::text::TextBody;
use crate::{EditError, ShapeId, Theme};
use kernova_document::{Color, ImageId};
use kernova_drawing::style::{Effects, Fill, Outline, PictureFill, PictureId};
use serde::{Deserialize, Serialize};

/// The largest coordinate or length, in EMU, that Office Open XML can hold.
pub const MAX_COORDINATE: i64 = 27_273_042_316_900;
/// The widest outline, in EMU (1584 points).
pub const MAX_LINE_WIDTH: i64 = 20_116_800;
/// The most rows, and the most columns, a table may have.
pub const MAX_TABLE_SIZE: usize = 1000;
/// The table style PowerPoint gives new tables, "Medium Style 2 - Accent 1".
pub const DEFAULT_TABLE_STYLE: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";
/// The table style Kernova gives new tables in a dark theme, PowerPoint's
/// "Dark Style 1": rows of the dark colour a little lighter, under light
/// text, where the default style's pale rows would glare on a dark slide.
pub const DARK_TABLE_STYLE: &str = "{E8034E78-7F5D-4C2E-B375-FC64B27BC917}";

/// The preset geometries of DrawingML (`a:prstGeom`), by the names
/// PresentationML uses.
pub const PRESET_GEOMETRIES: &[&str] = &[
    "line",
    "lineInv",
    "triangle",
    "rtTriangle",
    "rect",
    "diamond",
    "parallelogram",
    "trapezoid",
    "nonIsoscelesTrapezoid",
    "pentagon",
    "hexagon",
    "heptagon",
    "octagon",
    "decagon",
    "dodecagon",
    "star4",
    "star5",
    "star6",
    "star7",
    "star8",
    "star10",
    "star12",
    "star16",
    "star24",
    "star32",
    "roundRect",
    "round1Rect",
    "round2SameRect",
    "round2DiagRect",
    "snipRoundRect",
    "snip1Rect",
    "snip2SameRect",
    "snip2DiagRect",
    "plaque",
    "ellipse",
    "teardrop",
    "homePlate",
    "chevron",
    "pieWedge",
    "pie",
    "blockArc",
    "donut",
    "noSmoking",
    "rightArrow",
    "leftArrow",
    "upArrow",
    "downArrow",
    "stripedRightArrow",
    "notchedRightArrow",
    "bentUpArrow",
    "leftRightArrow",
    "upDownArrow",
    "leftUpArrow",
    "leftRightUpArrow",
    "quadArrow",
    "leftArrowCallout",
    "rightArrowCallout",
    "upArrowCallout",
    "downArrowCallout",
    "leftRightArrowCallout",
    "upDownArrowCallout",
    "quadArrowCallout",
    "bentArrow",
    "uturnArrow",
    "circularArrow",
    "leftCircularArrow",
    "leftRightCircularArrow",
    "curvedRightArrow",
    "curvedLeftArrow",
    "curvedUpArrow",
    "curvedDownArrow",
    "swooshArrow",
    "cube",
    "can",
    "lightningBolt",
    "heart",
    "sun",
    "moon",
    "smileyFace",
    "irregularSeal1",
    "irregularSeal2",
    "foldedCorner",
    "bevel",
    "frame",
    "halfFrame",
    "corner",
    "diagStripe",
    "chord",
    "arc",
    "leftBracket",
    "rightBracket",
    "leftBrace",
    "rightBrace",
    "bracketPair",
    "bracePair",
    "straightConnector1",
    "bentConnector2",
    "bentConnector3",
    "bentConnector4",
    "bentConnector5",
    "curvedConnector2",
    "curvedConnector3",
    "curvedConnector4",
    "curvedConnector5",
    "callout1",
    "callout2",
    "callout3",
    "accentCallout1",
    "accentCallout2",
    "accentCallout3",
    "borderCallout1",
    "borderCallout2",
    "borderCallout3",
    "accentBorderCallout1",
    "accentBorderCallout2",
    "accentBorderCallout3",
    "wedgeRectCallout",
    "wedgeRoundRectCallout",
    "wedgeEllipseCallout",
    "cloudCallout",
    "cloud",
    "ribbon",
    "ribbon2",
    "ellipseRibbon",
    "ellipseRibbon2",
    "leftRightRibbon",
    "verticalScroll",
    "horizontalScroll",
    "wave",
    "doubleWave",
    "plus",
    "flowChartProcess",
    "flowChartDecision",
    "flowChartInputOutput",
    "flowChartPredefinedProcess",
    "flowChartInternalStorage",
    "flowChartDocument",
    "flowChartMultidocument",
    "flowChartTerminator",
    "flowChartPreparation",
    "flowChartManualInput",
    "flowChartManualOperation",
    "flowChartConnector",
    "flowChartPunchedCard",
    "flowChartPunchedTape",
    "flowChartSummingJunction",
    "flowChartOr",
    "flowChartCollate",
    "flowChartSort",
    "flowChartExtract",
    "flowChartMerge",
    "flowChartOfflineStorage",
    "flowChartOnlineStorage",
    "flowChartMagneticTape",
    "flowChartMagneticDisk",
    "flowChartMagneticDrum",
    "flowChartDisplay",
    "flowChartDelay",
    "flowChartAlternateProcess",
    "flowChartOffpageConnector",
    "actionButtonBlank",
    "actionButtonHome",
    "actionButtonHelp",
    "actionButtonInformation",
    "actionButtonForwardNext",
    "actionButtonBackPrevious",
    "actionButtonEnd",
    "actionButtonBeginning",
    "actionButtonReturn",
    "actionButtonDocument",
    "actionButtonSound",
    "actionButtonMovie",
    "gear6",
    "gear9",
    "funnel",
    "mathPlus",
    "mathMinus",
    "mathMultiply",
    "mathDivide",
    "mathEqual",
    "mathNotEqual",
    "cornerTabs",
    "squareTabs",
    "plaqueTabs",
    "chartX",
    "chartStar",
    "chartPlus",
];

/// Whether `name` is one of the [`PRESET_GEOMETRIES`].
pub fn is_preset_geometry(name: &str) -> bool {
    PRESET_GEOMETRIES.contains(&name)
}

/// Where a shape is on its slide, in EMU (914 400 to the inch, 12 700 to
/// the point) from the slide's top left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Frame {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
    /// Clockwise rotation about the frame's centre, in degrees, from 0 up
    /// to 360. PPTX keeps it to 1/60000 of a degree.
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub rotation: f64,
    /// Mirrored left to right, before the rotation.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub flip_h: bool,
    /// Mirrored top to bottom, before the rotation.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub flip_v: bool,
}

fn is_zero_f64(value: &f64) -> bool {
    *value == 0.0
}

impl Frame {
    /// An unrotated frame.
    pub fn new(x: i64, y: i64, width: i64, height: i64) -> Self {
        Frame {
            x,
            y,
            width,
            height,
            ..Frame::default()
        }
    }

    /// Brings the rotation into `0..360`.
    pub fn normalize(&mut self) {
        if self.rotation.is_finite() {
            self.rotation = self.rotation.rem_euclid(360.0);
            if self.rotation >= 360.0 {
                self.rotation = 0.0;
            }
        }
    }

    pub(crate) fn check(&self) -> Result<(), EditError> {
        let coordinate = |v: i64| (-MAX_COORDINATE..=MAX_COORDINATE).contains(&v);
        let length = |v: i64| (0..=MAX_COORDINATE).contains(&v);
        if coordinate(self.x)
            && coordinate(self.y)
            && length(self.width)
            && length(self.height)
            && self.rotation.is_finite()
            && (0.0..360.0).contains(&self.rotation)
        {
            Ok(())
        } else {
            Err(EditError::InvalidFrame)
        }
    }

    pub(crate) fn repair(&mut self) {
        self.x = self.x.clamp(-MAX_COORDINATE, MAX_COORDINATE);
        self.y = self.y.clamp(-MAX_COORDINATE, MAX_COORDINATE);
        self.width = self.width.clamp(0, MAX_COORDINATE);
        self.height = self.height.clamp(0, MAX_COORDINATE);
        if !self.rotation.is_finite() {
            self.rotation = 0.0;
        }
        self.normalize();
    }
}

/// The kind of a placeholder: what the slide layout put it there for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaceholderKind {
    Title,
    /// The centred title of a title slide.
    CenterTitle,
    Subtitle,
    /// Text with the master's bullets.
    Body,
    /// Any content: text, a table, a picture. What "Title and Content"
    /// slides have.
    #[default]
    Object,
    Picture,
    Table,
    Chart,
    Diagram,
    Media,
    ClipArt,
    Date,
    Footer,
    SlideNumber,
    Header,
    /// The slide's picture on a notes page.
    SlideImage,
}

impl PlaceholderKind {
    /// Whether the placeholder holds a slide's title.
    pub fn is_title(self) -> bool {
        matches!(self, PlaceholderKind::Title | PlaceholderKind::CenterTitle)
    }
}

/// A shape's place in the slide's layout. The shape keeps its own frame
/// and text; what it leaves unset comes from the master's text styles for
/// its kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Placeholder {
    pub kind: PlaceholderKind,
    /// Tells apart placeholders of one kind, such as the two columns of a
    /// two-content slide. Titles have index 0.
    pub index: u32,
}

/// The most adjustment values a shape may have.
pub const MAX_ADJUSTMENTS: usize = 16;

/// A value that changes a preset geometry, such as how round a rounded
/// rectangle's corners are: DrawingML's `a:gd` with a `val` formula. What
/// a value means, and its usual range, depends on the preset; `adj` of a
/// `roundRect` is the corner radius in 1/100000 of the shorter side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adjustment {
    /// The guide's name, such as `adj` or `adj1`: 1 to 16 ASCII letters and
    /// digits.
    pub name: String,
    pub value: i32,
}

/// A shape drawn from a preset geometry, which may hold text: a text box, a
/// rectangle, an ellipse, a line, a placeholder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Geometry {
    /// One of the [`PRESET_GEOMETRIES`], such as `rect`, `roundRect`,
    /// `ellipse` or `line`.
    pub preset: String,
    /// Values that change the preset's shape; none keeps its defaults.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub adjustments: Vec<Adjustment>,
    #[serde(skip_serializing_if = "Fill::is_none")]
    pub fill: Fill,
    /// `None` is no line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    #[serde(skip_serializing_if = "Effects::is_none")]
    pub effects: Effects,
    pub text: TextBody,
    /// A text box, which PowerPoint grows to fit its text.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub text_box: bool,
}

impl Default for Geometry {
    fn default() -> Self {
        Geometry {
            preset: "rect".into(),
            adjustments: Vec::new(),
            fill: Fill::None,
            outline: None,
            effects: Effects::default(),
            text: TextBody::default(),
            text_box: false,
        }
    }
}

/// How much of a picture is cut off at each side, as a fraction of its
/// width or height; negative values add space instead. PPTX keeps them to
/// 1/100000.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Crop {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Crop {
    pub fn is_none(&self) -> bool {
        *self == Crop::default()
    }

    fn check(&self) -> Result<(), EditError> {
        let side = |v: f64| v.is_finite() && (-10.0..1.0).contains(&v);
        if side(self.left)
            && side(self.top)
            && side(self.right)
            && side(self.bottom)
            && self.left + self.right < 1.0
            && self.top + self.bottom < 1.0
        {
            Ok(())
        } else {
            Err(EditError::Invalid(
                "a crop must leave some of the picture and stay within ten times its size",
            ))
        }
    }
}

/// A picture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    /// The picture's data, in [`Presentation::images`](crate::Presentation::images).
    pub image: ImageId,
    #[serde(default, skip_serializing_if = "Crop::is_none")]
    pub crop: Crop,
}

/// A table: a grid of cells holding text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    /// The width of each column, in EMU.
    pub columns: Vec<i64>,
    pub rows: Vec<TableRow>,
    /// The table style's id, a GUID in braces such as
    /// [`DEFAULT_TABLE_STYLE`]; `None` draws no borders or fills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Whether the style marks the first row as a header.
    #[serde(default)]
    pub first_row: bool,
    /// Whether the style bands the rows.
    #[serde(default)]
    pub band_rows: bool,
}

/// A row of a table.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableRow {
    /// The least height of the row, in EMU; text may make it taller.
    pub height: i64,
    /// One cell for each column.
    pub cells: Vec<TableCell>,
}

/// A cell of a table. A cell spanning others covers them; a covered cell
/// keeps its own text, which is not shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TableCell {
    pub text: TextBody,
    /// `None` is what the table's style fills it with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Fill>,
    /// How many columns the cell spans, at least 1.
    #[serde(skip_serializing_if = "is_one")]
    pub column_span: u32,
    /// How many rows the cell spans, at least 1.
    #[serde(skip_serializing_if = "is_one")]
    pub row_span: u32,
}

fn is_one(value: &u32) -> bool {
    *value == 1
}

impl Default for TableCell {
    fn default() -> Self {
        TableCell {
            text: TextBody::default(),
            fill: None,
            column_span: 1,
            row_span: 1,
        }
    }
}

impl Table {
    /// An empty table of `rows` by `columns` sharing a frame's width and
    /// height, in PowerPoint's default style.
    pub fn new(rows: usize, columns: usize, width: i64, height: i64) -> Self {
        let rows = rows.clamp(1, MAX_TABLE_SIZE);
        let columns = columns.clamp(1, MAX_TABLE_SIZE);
        let column_width = (width / columns as i64).max(0);
        let row_height = (height / rows as i64).max(0);
        Table {
            columns: vec![column_width; columns],
            rows: (0..rows)
                .map(|_| TableRow {
                    height: row_height,
                    cells: vec![TableCell::default(); columns],
                })
                .collect(),
            style: Some(DEFAULT_TABLE_STYLE.into()),
            first_row: true,
            band_rows: true,
        }
    }

    /// The cell at a row and column, if both are in the table.
    pub fn cell(&self, row: usize, column: usize) -> Option<&TableCell> {
        self.rows.get(row)?.cells.get(column)
    }

    /// For each cell, whether another cell's span covers it, row by row.
    pub fn covered(&self) -> Vec<Vec<bool>> {
        let mut covered: Vec<Vec<bool>> = self
            .rows
            .iter()
            .map(|row| vec![false; row.cells.len()])
            .collect();
        for (r, row) in self.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                if covered[r][c] {
                    continue;
                }
                for (rr, line) in covered
                    .iter_mut()
                    .enumerate()
                    .skip(r)
                    .take(cell.row_span as usize)
                {
                    for (cc, flag) in line
                        .iter_mut()
                        .enumerate()
                        .skip(c)
                        .take(cell.column_span as usize)
                    {
                        if (rr, cc) != (r, c) {
                            *flag = true;
                        }
                    }
                }
            }
        }
        covered
    }

    /// The cell shown at a row and column: itself, or the cell whose span
    /// covers it. Outside the table, the nearest cell inside it.
    pub fn owner(&self, row: usize, column: usize) -> (usize, usize) {
        let row = row.min(self.rows.len().saturating_sub(1));
        let column = column.min(self.columns.len().saturating_sub(1));
        for (r, cells) in self.rows.iter().enumerate().take(row + 1) {
            for (c, cell) in cells.cells.iter().enumerate().take(column + 1) {
                let rows = r + cell.row_span.max(1) as usize;
                let columns = c + cell.column_span.max(1) as usize;
                if (cell.row_span > 1 || cell.column_span > 1)
                    && (r..rows).contains(&row)
                    && (c..columns).contains(&column)
                {
                    return (r, c);
                }
            }
        }
        (row, column)
    }

    /// The cells shown, row by row: every cell another's span does not
    /// cover.
    pub fn shown_cells(&self) -> Vec<(usize, usize)> {
        let covered = self.covered();
        let mut shown = Vec::new();
        for (r, flags) in covered.iter().enumerate() {
            for (c, flag) in flags.iter().enumerate() {
                if !flag {
                    shown.push((r, c));
                }
            }
        }
        shown
    }

    /// The table's text: cells separated by tabs, rows by line breaks.
    /// Covered cells are left out.
    pub fn plain_text(&self) -> String {
        let covered = self.covered();
        let mut lines = Vec::with_capacity(self.rows.len());
        for (row, flags) in self.rows.iter().zip(&covered) {
            let cells: Vec<String> = row
                .cells
                .iter()
                .zip(flags)
                .filter(|(_, covered)| !**covered)
                .map(|(cell, _)| cell.text.plain_text())
                .collect();
            lines.push(cells.join("\t"));
        }
        lines.join("\n")
    }

    fn check(&self) -> Result<(), EditError> {
        let size = |n: usize| (1..=MAX_TABLE_SIZE).contains(&n);
        if !size(self.columns.len()) || !size(self.rows.len()) {
            return Err(EditError::Invalid(
                "a table must have 1 to 1000 rows and 1 to 1000 columns",
            ));
        }
        let length = |v: i64| (0..=MAX_COORDINATE).contains(&v);
        if !self.columns.iter().all(|w| length(*w)) || !self.rows.iter().all(|r| length(r.height)) {
            return Err(EditError::Invalid(
                "a table's rows and columns must fit a slide",
            ));
        }
        if self
            .rows
            .iter()
            .any(|row| row.cells.len() != self.columns.len())
        {
            return Err(EditError::Invalid(
                "every row of a table must have one cell for each column",
            ));
        }
        if let Some(style) = &self.style
            && !is_guid(style)
        {
            return Err(EditError::Invalid("a table style must be a GUID in braces"));
        }
        // Spans stay in the table and do not overlap.
        let mut owner: Vec<Vec<bool>> = vec![vec![false; self.columns.len()]; self.rows.len()];
        for (r, row) in self.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                cell.text.check()?;
                cell.fill.iter().try_for_each(check_fill)?;
                if cell.row_span == 0 || cell.column_span == 0 {
                    return Err(EditError::Invalid(
                        "a cell must span at least one row and column",
                    ));
                }
                if owner[r][c] {
                    if cell.row_span != 1 || cell.column_span != 1 {
                        return Err(EditError::Invalid("a covered cell cannot span others"));
                    }
                    continue;
                }
                let rows = r + cell.row_span as usize;
                let columns = c + cell.column_span as usize;
                if rows > self.rows.len() || columns > self.columns.len() {
                    return Err(EditError::Invalid("a cell's span goes beyond the table"));
                }
                for line in &mut owner[r..rows] {
                    for flag in &mut line[c..columns] {
                        if *flag {
                            return Err(EditError::Invalid("the spans of two cells overlap"));
                        }
                        *flag = true;
                    }
                }
            }
        }
        Ok(())
    }

    fn repair(&mut self) {
        self.rows.truncate(MAX_TABLE_SIZE);
        self.columns.truncate(MAX_TABLE_SIZE);
        if self.columns.is_empty() {
            let cells = self.rows.iter().map(|r| r.cells.len()).max().unwrap_or(1);
            self.columns = vec![914_400; cells.clamp(1, MAX_TABLE_SIZE)];
        }
        if self.rows.is_empty() {
            self.rows.push(TableRow {
                height: 370_840,
                cells: Vec::new(),
            });
        }
        for width in &mut self.columns {
            *width = (*width).clamp(0, MAX_COORDINATE);
        }
        let columns = self.columns.len();
        for row in &mut self.rows {
            row.height = row.height.clamp(0, MAX_COORDINATE);
            row.cells.resize_with(columns, TableCell::default);
            for cell in &mut row.cells {
                cell.text.repair();
                cell.fill.iter_mut().for_each(Fill::repair);
            }
        }
        if self.style.as_deref().is_some_and(|s| !is_guid(s)) {
            self.style = None;
        }
        if self.check().is_err() {
            // What is left wrong is the spans: take them all apart.
            for cell in self.rows.iter_mut().flat_map(|row| &mut row.cells) {
                cell.row_span = 1;
                cell.column_span = 1;
            }
        }
    }
}

/// A picture over all of what it fills.
pub fn picture_fill(image: ImageId) -> PictureFill {
    PictureId(image.0).into()
}

/// The picture a fill shows, if it is one: its number in
/// [`Presentation::images`](crate::Presentation::images).
pub fn image_of(fill: &Fill) -> Option<ImageId> {
    fill.picture().map(|picture| ImageId(picture.0))
}

/// Checks a fill as an edit leaves it, but not whether its picture exists.
pub(crate) fn check_fill(fill: &Fill) -> Result<(), EditError> {
    match (fill.is_sound(), fill) {
        (true, _) => Ok(()),
        (false, Fill::Gradient(_)) => Err(EditError::Invalid(
            "a gradient needs 2 to 10 stops in order, at places from 0 to 1",
        )),
        (false, _) => Err(EditError::Invalid(
            "a picture filling a shape must keep some of itself, at a size above 0",
        )),
    }
}

/// Whether the text can name an adjustment guide.
fn is_guide_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Whether the text is a GUID in braces, as table style ids are.
pub fn is_guid(text: &str) -> bool {
    let Some(inner) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else {
        return false;
    };
    let groups: Vec<&str> = inner.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(group, len)| group.len() == len && group.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// What a shape shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
// Nearly every shape is a geometry, so the room it takes is not wasted.
#[allow(clippy::large_enum_variant)]
pub enum ShapeKind {
    Geometry(Geometry),
    Picture(Picture),
    Table(Table),
}

/// A shape on a slide.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shape {
    pub id: ShapeId,
    /// The name PowerPoint's selection pane shows, such as "Title 1".
    #[serde(default)]
    pub name: String,
    pub frame: Frame,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<Placeholder>,
    #[serde(flatten)]
    pub kind: ShapeKind,
}

impl Shape {
    /// A shape of the given kind. Edits that add shapes give them a new id,
    /// so `id` only matters when building a presentation by hand.
    pub fn new(id: ShapeId, name: impl Into<String>, frame: Frame, kind: ShapeKind) -> Self {
        Shape {
            id,
            name: name.into(),
            frame,
            placeholder: None,
            kind,
        }
    }

    /// The shape's text, for a shape that can hold text in one place.
    pub fn text(&self) -> Option<&TextBody> {
        match &self.kind {
            ShapeKind::Geometry(geometry) => Some(&geometry.text),
            _ => None,
        }
    }

    pub fn text_mut(&mut self) -> Option<&mut TextBody> {
        match &mut self.kind {
            ShapeKind::Geometry(geometry) => Some(&mut geometry.text),
            _ => None,
        }
    }

    /// The colour of its text that has none of its own, where the shape's
    /// fill settles it; `None` leaves it to the theme. A placeholder's text
    /// is as the master has it, whatever is behind it.
    pub fn text_color(&self, theme: &Theme) -> Option<Color> {
        match &self.kind {
            ShapeKind::Geometry(geometry) if self.placeholder.is_none() => {
                theme.text_color_on(&geometry.fill)
            }
            _ => None,
        }
    }

    /// Every piece of text the shape holds: its own, or its table's cells.
    pub fn text_bodies(&self) -> Vec<&TextBody> {
        match &self.kind {
            ShapeKind::Geometry(geometry) => vec![&geometry.text],
            ShapeKind::Table(table) => table
                .rows
                .iter()
                .flat_map(|row| row.cells.iter().map(|cell| &cell.text))
                .collect(),
            ShapeKind::Picture(_) => Vec::new(),
        }
    }

    pub(crate) fn text_bodies_mut(&mut self) -> Vec<&mut TextBody> {
        match &mut self.kind {
            ShapeKind::Geometry(geometry) => vec![&mut geometry.text],
            ShapeKind::Table(table) => table
                .rows
                .iter_mut()
                .flat_map(|row| row.cells.iter_mut().map(|cell| &mut cell.text))
                .collect(),
            ShapeKind::Picture(_) => Vec::new(),
        }
    }

    /// The shape's text as plain text; a table's cells are separated by
    /// tabs and its rows by line breaks.
    pub fn plain_text(&self) -> String {
        match &self.kind {
            ShapeKind::Geometry(geometry) => geometry.text.plain_text(),
            ShapeKind::Table(table) => table.plain_text(),
            ShapeKind::Picture(_) => String::new(),
        }
    }

    /// Whether the shape is the slide's title placeholder.
    pub fn is_title(&self) -> bool {
        self.placeholder.is_some_and(|p| p.kind.is_title())
    }

    /// Everything its surfaces are filled with: the shape, its line and its
    /// table's cells.
    pub fn fills(&self) -> Vec<&Fill> {
        match &self.kind {
            ShapeKind::Geometry(geometry) => std::iter::once(&geometry.fill)
                .chain(geometry.outline.as_ref().map(|outline| &outline.ink))
                .collect(),
            ShapeKind::Table(table) => {
                let cells = table.rows.iter().flat_map(|row| &row.cells);
                cells.filter_map(|cell| cell.fill.as_ref()).collect()
            }
            ShapeKind::Picture(_) => Vec::new(),
        }
    }

    pub(crate) fn fills_mut(&mut self) -> Vec<&mut Fill> {
        match &mut self.kind {
            ShapeKind::Geometry(geometry) => std::iter::once(&mut geometry.fill)
                .chain(geometry.outline.as_mut().map(|outline| &mut outline.ink))
                .collect(),
            ShapeKind::Table(table) => {
                let cells = table.rows.iter_mut().flat_map(|row| &mut row.cells);
                cells.filter_map(|cell| cell.fill.as_mut()).collect()
            }
            ShapeKind::Picture(_) => Vec::new(),
        }
    }

    /// Every picture the shape shows: the one it is, and those filling it.
    pub fn images(&self) -> Vec<ImageId> {
        let fills = self.fills().into_iter().filter_map(image_of);
        self.image().into_iter().chain(fills).collect()
    }

    /// The picture's data id, for a picture.
    pub fn image(&self) -> Option<ImageId> {
        match &self.kind {
            ShapeKind::Picture(picture) => Some(picture.image),
            _ => None,
        }
    }

    /// Puts the shape in canonical form: see [`Frame::normalize`] and
    /// [`TextBody::normalize`]. The name loses its control characters but
    /// tabs.
    pub fn normalize(&mut self) {
        self.name = crate::text::clean_plain_text(&self.name, false);
        self.frame.normalize();
        for text in self.text_bodies_mut() {
            text.normalize();
        }
    }

    /// Checks everything but whether a picture's data exists, which needs
    /// the presentation.
    pub(crate) fn check(&self) -> Result<(), EditError> {
        self.frame.check()?;
        match &self.kind {
            ShapeKind::Geometry(geometry) => {
                if !is_preset_geometry(&geometry.preset) {
                    return Err(EditError::UnknownGeometry(geometry.preset.clone()));
                }
                if geometry.adjustments.len() > MAX_ADJUSTMENTS
                    || !geometry.adjustments.iter().all(|a| is_guide_name(&a.name))
                {
                    return Err(EditError::Invalid(
                        "a shape may have 16 adjustments, named with 1 to 16 letters or digits",
                    ));
                }
                check_fill(&geometry.fill)?;
                if let Some(outline) = &geometry.outline {
                    if !(0..=MAX_LINE_WIDTH).contains(&outline.width) {
                        return Err(EditError::Invalid(
                            "an outline must be 0 to 1584 points wide",
                        ));
                    }
                    check_fill(&outline.ink)?;
                    if !outline.is_sound() {
                        return Err(EditError::Invalid(
                            "an outline's dashes and corners must be numbers from 0 to 1000",
                        ));
                    }
                }
                if !geometry.effects.is_sound() {
                    return Err(EditError::Invalid(
                        "a shape's effects must reach at most 2000 points and their shares be from 0 to 1",
                    ));
                }
                geometry.text.check()
            }
            ShapeKind::Picture(picture) => picture.crop.check(),
            ShapeKind::Table(table) => {
                if self.frame.rotation != 0.0 || self.frame.flip_h || self.frame.flip_v {
                    return Err(EditError::Invalid("a table cannot be turned or mirrored"));
                }
                table.check()
            }
        }
    }

    /// Makes [`Shape::check`] pass by clamping, defaulting or dropping what
    /// it would refuse.
    pub(crate) fn repair(&mut self) {
        self.frame.repair();
        match &mut self.kind {
            ShapeKind::Geometry(geometry) => {
                if !is_preset_geometry(&geometry.preset) {
                    geometry.preset = "rect".into();
                    geometry.adjustments.clear();
                }
                geometry.adjustments.retain(|a| is_guide_name(&a.name));
                geometry.adjustments.truncate(MAX_ADJUSTMENTS);
                geometry.fill.repair();
                if let Some(outline) = &mut geometry.outline {
                    outline.width = outline.width.clamp(0, MAX_LINE_WIDTH);
                    outline.repair();
                }
                geometry.effects.repair();
                geometry.text.repair();
            }
            ShapeKind::Picture(picture) => {
                if picture.crop.check().is_err() {
                    picture.crop = Crop::default();
                }
            }
            ShapeKind::Table(table) => {
                self.frame.rotation = 0.0;
                self.frame.flip_h = false;
                self.frame.flip_v = false;
                table.repair();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_is_brought_into_range() {
        let mut frame = Frame {
            rotation: -90.0,
            ..Frame::new(0, 0, 10, 10)
        };
        frame.normalize();
        assert_eq!(frame.rotation, 270.0);
        frame.rotation = 720.0;
        frame.normalize();
        assert_eq!(frame.rotation, 0.0);
        assert_eq!(frame.check(), Ok(()));
        frame.width = -1;
        assert_eq!(frame.check(), Err(EditError::InvalidFrame));
        frame.repair();
        assert_eq!(frame.width, 0);
        frame.rotation = f64::NAN;
        assert!(frame.check().is_err());
        frame.repair();
        assert_eq!(frame.check(), Ok(()));
    }

    #[test]
    fn table_spans_are_checked() {
        let mut table = Table::new(2, 3, 3_000_000, 1_000_000);
        assert_eq!(table.check(), Ok(()));
        table.rows[0].cells[0].column_span = 2;
        table.rows[0].cells[0].row_span = 2;
        assert_eq!(table.check(), Ok(()));
        assert_eq!(
            table.covered(),
            vec![vec![false, true, false], vec![true, true, false]]
        );
        table.rows[0].cells[1].column_span = 2;
        assert!(table.check().is_err());
        table.rows[0].cells[1].column_span = 1;
        table.rows[0].cells[2].row_span = 3;
        assert!(table.check().is_err());
        table.repair();
        assert_eq!(table.check(), Ok(()));
        assert!(table.rows[0].cells.iter().all(|c| c.row_span == 1));

        table.rows[1].cells.pop();
        assert!(table.check().is_err());
        table.repair();
        assert_eq!(table.rows[1].cells.len(), 3);
    }

    #[test]
    fn table_text_skips_covered_cells() {
        let mut table = Table::new(2, 2, 100, 100);
        table.rows[0].cells[0].text = TextBody::from_text("a");
        table.rows[0].cells[1].text = TextBody::from_text("hidden");
        table.rows[0].cells[0].column_span = 2;
        table.rows[1].cells[0].text = TextBody::from_text("c");
        table.rows[1].cells[1].text = TextBody::from_text("d");
        assert_eq!(table.plain_text(), "a\nc\td");
    }

    #[test]
    fn guids() {
        assert!(is_guid(DEFAULT_TABLE_STYLE));
        assert!(!is_guid("5C22544A-7EE6-4342-B048-85BDC9FD1C3A"));
        assert!(!is_guid("{5C22544A-7EE6-4342-B048-85BDC9FD1C3}"));
        assert!(!is_guid("{}"));
    }

    #[test]
    fn presets() {
        assert_eq!(PRESET_GEOMETRIES.len(), 187);
        assert!(is_preset_geometry("roundRect"));
        assert!(!is_preset_geometry("roundrect"));
        let mut names = PRESET_GEOMETRIES.to_vec();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), PRESET_GEOMETRIES.len());
    }

    #[test]
    fn shapes_serialize_with_their_kind() {
        let shape = Shape {
            placeholder: Some(Placeholder {
                kind: PlaceholderKind::Title,
                index: 0,
            }),
            ..Shape::new(
                ShapeId(4),
                "Title 1",
                Frame::new(1, 2, 3, 4),
                ShapeKind::Geometry(Geometry::default()),
            )
        };
        let json = serde_json::to_value(&shape).unwrap();
        assert_eq!(json["type"], "geometry");
        assert_eq!(json["id"], 4);
        assert_eq!(serde_json::from_value::<Shape>(json).unwrap(), shape);
    }
}
