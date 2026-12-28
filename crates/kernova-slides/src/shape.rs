//! Shapes on a slide: their place, and what they show.

use crate::{EditError, FileOrigin, ShapeId, Theme};
use kernova_document::{Color, ImageId};
use kernova_drawing::style::Fill;
use kernova_shapes::MAX_COORDINATE;
use kernova_shapes::text::{TextBody, clean_plain_text};
pub(crate) use kernova_shapes::{Crop, Frame, Geometry, Picture, check_fill, image_of};
use serde::{Deserialize, Serialize};

/// The most rows, and the most columns, a table may have.
pub const MAX_TABLE_SIZE: usize = 1000;
/// The table style PowerPoint gives new tables, "Medium Style 2 - Accent 1".
pub const DEFAULT_TABLE_STYLE: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";
/// The table style Kernova gives new tables in a dark theme, PowerPoint's
/// "Light Style 1 - Accent 1": text in the slide's text colour and banded
/// rows of the accent at a fifth of its strength, with no fill of its own,
/// so that on a dark slide the rows are a little lighter than the slide
/// under light text, in any program, where the default style's pale rows
/// would glare.
pub const DARK_TABLE_STYLE: &str = "{3B4B98B0-60AC-42C2-AFA5-B58CD77FA1E5}";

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<crate::Binding>,
    /// The shape of a PowerPoint file it was read from.
    #[serde(skip)]
    pub origin: FileOrigin,
}

impl Shape {
    /// A shape of the given kind. Edits that add shapes give them a new id,
    /// so `id` only matters when building a presentation by hand.
    pub fn new(id: ShapeId, name: impl Into<String>, frame: Frame, kind: ShapeKind) -> Self {
        Shape {
            id,
            name: name.into(),
            binding: None,
            frame,
            placeholder: None,
            kind,
            origin: FileOrigin::default(),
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
                let palette = theme.palette();
                let behind = geometry.fill.ground(theme.background_color(), &palette)?;
                Some(palette.shape_text_on(behind))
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

    /// Everything its surfaces are filled with: the shape or what is behind
    /// the picture, its line, and its table's cells.
    pub fn fills(&self) -> Vec<&Fill> {
        match &self.kind {
            ShapeKind::Geometry(geometry) => geometry.fills().collect(),
            ShapeKind::Table(table) => {
                let cells = table.rows.iter().flat_map(|row| &row.cells);
                cells.filter_map(|cell| cell.fill.as_ref()).collect()
            }
            ShapeKind::Picture(picture) => picture.look.fills().collect(),
        }
    }

    pub(crate) fn fills_mut(&mut self) -> Vec<&mut Fill> {
        match &mut self.kind {
            ShapeKind::Geometry(geometry) => geometry.fills_mut().collect(),
            ShapeKind::Table(table) => {
                let cells = table.rows.iter_mut().flat_map(|row| &mut row.cells);
                cells.filter_map(|cell| cell.fill.as_mut()).collect()
            }
            ShapeKind::Picture(picture) => picture.look.fills_mut().collect(),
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
        self.name = clean_plain_text(&self.name, false);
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
            ShapeKind::Geometry(geometry) => Ok(geometry.check()?),
            ShapeKind::Picture(picture) => Ok(picture.check()?),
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
            ShapeKind::Geometry(geometry) => geometry.repair(),
            ShapeKind::Picture(picture) => picture.repair(),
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
