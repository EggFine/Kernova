//! What lies over a sheet's cells: charts, shapes and pictures.
//!
//! An object is held by the cells under it, by one of them, or by the sheet
//! as it scrolls: see [`Anchor`]. Rows and columns put in or taken out move
//! it as [`Object::follow`] says, and the formulas that say where a chart's
//! data is follow the cells as every other formula does.

use crate::trail::Change;
use crate::{CellRef, MAX_COLS, MAX_ROWS, SheetId};
use kernova_chart::Chart;
use kernova_document::ImageId;
use kernova_drawing::style::{Fill, PictureId};
use kernova_shapes::{Frame, Geometry, MAX_COORDINATE, Picture, ShapeError, image_of};
use kernova_theme::Color;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

/// Stable identifier of an object, unique in the whole workbook. Displayed
/// and parsed as `ob<number>`, for example `ob4`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjectId(pub u64);

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ob{}", self.0)
    }
}

impl FromStr for ObjectId {
    type Err = std::num::ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.strip_prefix("ob").unwrap_or(s).parse().map(ObjectId)
    }
}

/// A point of the sheet, told from the cell it is in: so far right of the
/// cell's left edge and below its top, in EMU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Corner {
    pub cell: CellRef,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub x: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub y: i64,
}

fn is_zero(length: &i64) -> bool {
    *length == 0
}

/// What holds an object in its place (属性: 对象位置), before it is turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Anchor {
    /// 随单元格改变位置和大小.
    Cells { from: Corner, to: Corner },
    /// 随单元格改变位置，但不改变大小.
    Cell {
        from: Corner,
        width: i64,
        height: i64,
    },
    /// 不随单元格改变位置和大小.
    Page {
        x: i64,
        y: i64,
        width: i64,
        height: i64,
    },
}

/// A chart, a shape or a picture over the cells of a sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Object {
    pub id: ObjectId,
    /// The name the 选择窗格 shows, such as `图表 1`.
    #[serde(default)]
    pub name: String,
    /// 替换文字: what it shows, for people who cannot see it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub anchor: Anchor,
    /// Clockwise rotation about its middle, in degrees from 0 up to 360.
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub rotation: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip_h: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip_v: bool,
    /// How far to the front it is: those with more cover those with less,
    /// and of two with the same, the one put in later.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub layer: i64,
    /// Not shown (选择窗格: the eye closed).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// 打印对象 off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unprinted: bool,
    /// 锁定 off: it can be changed on a protected sheet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlocked: bool,
    #[serde(flatten)]
    pub kind: ObjectKind,
}

fn is_zero_f64(value: &f64) -> bool {
    *value == 0.0
}

/// What an object is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ObjectKind {
    /// A chart. What it shows of the cells of the workbook is not kept:
    /// see [`Workbook::chart`](crate::Workbook::chart).
    Chart(Box<Chart>),
    Shape(Box<SheetShape>),
    Picture(Box<Picture>),
}

/// A shape or a text box.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetShape {
    #[serde(flatten)]
    pub geometry: Geometry,
    /// The cell its text comes from, as a formula without its `=`:
    /// `Sheet1!$A$1`. Empty for text of its own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text_from: String,
}

impl Object {
    /// An object of the given kind. Edits that add objects give them a new
    /// id and put them in front.
    pub fn new(name: impl Into<String>, anchor: Anchor, kind: ObjectKind) -> Self {
        Object {
            id: ObjectId(0),
            name: name.into(),
            description: String::new(),
            anchor,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            layer: 0,
            hidden: false,
            unprinted: false,
            unlocked: false,
            kind,
        }
    }

    pub fn chart(&self) -> Option<&Chart> {
        match &self.kind {
            ObjectKind::Chart(chart) => Some(chart),
            _ => None,
        }
    }

    pub fn shape(&self) -> Option<&SheetShape> {
        match &self.kind {
            ObjectKind::Shape(shape) => Some(shape),
            _ => None,
        }
    }

    pub fn picture(&self) -> Option<&Picture> {
        match &self.kind {
            ObjectKind::Picture(picture) => Some(picture),
            _ => None,
        }
    }

    /// Every picture it shows: the one it is, and those filling it.
    pub fn images(&self) -> Vec<ImageId> {
        match &self.kind {
            ObjectKind::Picture(picture) => picture.images().collect(),
            ObjectKind::Shape(shape) => shape.geometry.fills().filter_map(image_of).collect(),
            ObjectKind::Chart(chart) => {
                let pictures = chart.pictures().into_iter();
                pictures.map(|picture| ImageId(picture.0)).collect()
            }
        }
    }

    /// Has it show other pictures: `ids` gives the new one of each it had.
    pub fn swap_images(&mut self, ids: &HashMap<ImageId, ImageId>) {
        if let ObjectKind::Picture(picture) = &mut self.kind
            && let Some(id) = ids.get(&picture.image)
        {
            picture.image = *id;
        }
        self.each_fill(&mut |fill| {
            if let Fill::Picture(picture) = fill
                && let Some(id) = ids.get(&ImageId(picture.picture.0))
            {
                picture.picture = PictureId(id.0);
            }
        });
    }

    /// Cuts it off from the cells it shows, for a workbook that does not
    /// have them: a chart keeps the values it has been filled with, and a
    /// shape its text.
    pub fn detach(&mut self) {
        self.each_formula(&mut String::clear);
    }

    /// Goes through every formula that says where something it shows is:
    /// a chart's data, the cell a shape's text comes from.
    pub(crate) fn each_formula(&mut self, f: &mut dyn FnMut(&mut String)) {
        match &mut self.kind {
            ObjectKind::Chart(chart) => chart.each_source(&mut |mut part| f(part.formula_mut())),
            ObjectKind::Shape(shape) if !shape.text_from.is_empty() => f(&mut shape.text_from),
            ObjectKind::Shape(_) | ObjectKind::Picture(_) => {}
        }
    }

    pub(crate) fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        match &mut self.kind {
            ObjectKind::Chart(chart) => chart.each_color(f),
            ObjectKind::Shape(shape) => shape.geometry.each_color(f),
            ObjectKind::Picture(picture) => picture.look.each_color(f),
        }
    }

    /// Goes through everything its surfaces are filled with.
    pub(crate) fn each_fill(&mut self, f: &mut dyn FnMut(&mut Fill)) {
        match &mut self.kind {
            ObjectKind::Chart(chart) => chart.each_fill(f),
            ObjectKind::Shape(shape) => shape.geometry.fills_mut().for_each(f),
            ObjectKind::Picture(picture) => picture.look.fills_mut().for_each(f),
        }
    }

    /// Joins and cleans the text of a shape, as the steps that change it
    /// count on.
    pub(crate) fn normalize(&mut self) {
        if let ObjectKind::Shape(shape) = &mut self.kind {
            shape.geometry.text.normalize();
        }
    }

    pub(crate) fn check(&self) -> Result<(), ShapeError> {
        self.anchor.check()?;
        if !self.rotation.is_finite() || !(0.0..360.0).contains(&self.rotation) {
            return Err(ShapeError::InvalidFrame);
        }
        match &self.kind {
            ObjectKind::Chart(_) if self.rotation != 0.0 || self.flip_h || self.flip_v => {
                Err(ShapeError::Invalid("a chart cannot be turned or mirrored"))
            }
            ObjectKind::Chart(chart) if !chart.has_own_ids() => Err(ShapeError::Invalid(
                "two series or two axes of a chart have the same id",
            )),
            ObjectKind::Chart(_) => Ok(()),
            ObjectKind::Shape(shape) => shape.geometry.check(),
            ObjectKind::Picture(picture) => picture.check(),
        }
    }

    /// Makes [`Object::check`] pass by clamping, defaulting or dropping what
    /// it would refuse.
    pub(crate) fn repair(&mut self) {
        self.anchor.repair();
        let mut turn = Frame {
            rotation: self.rotation,
            ..Frame::default()
        };
        turn.repair();
        self.rotation = turn.rotation;
        match &mut self.kind {
            ObjectKind::Chart(chart) => {
                chart.repair_ids();
                self.rotation = 0.0;
                self.flip_h = false;
                self.flip_v = false;
            }
            ObjectKind::Shape(shape) => shape.geometry.repair(),
            ObjectKind::Picture(picture) => picture.repair(),
        }
    }

    /// Where it is once cells have moved; `None` once every row (or column)
    /// under an object that is as big as its cells has gone. The formulas
    /// follow separately.
    pub(crate) fn follow(&self, sheet: SheetId, change: &Change) -> Option<Self> {
        let anchor = self.anchor.follow(sheet, change)?;
        Some(Object {
            anchor,
            ..self.clone()
        })
    }
}

impl Anchor {
    /// The cell its top left corner is in, unless the sheet holds it.
    pub fn cell(&self) -> Option<CellRef> {
        match self {
            Anchor::Cells { from, .. } | Anchor::Cell { from, .. } => Some(from.cell),
            Anchor::Page { .. } => None,
        }
    }

    pub(crate) fn check(&self) -> Result<(), ShapeError> {
        let length = |v: i64| (0..=MAX_COORDINATE).contains(&v);
        let corner =
            |corner: &Corner| corner.cell.is_valid() && length(corner.x) && length(corner.y);
        let sound = match self {
            Anchor::Cells { from, to } => {
                corner(from)
                    && corner(to)
                    && from.cell.row <= to.cell.row
                    && from.cell.col <= to.cell.col
            }
            Anchor::Cell {
                from,
                width,
                height,
            } => corner(from) && length(*width) && length(*height),
            Anchor::Page {
                x,
                y,
                width,
                height,
            } => [x, y, width, height].into_iter().all(|v| length(*v)),
        };
        if sound {
            Ok(())
        } else {
            Err(ShapeError::InvalidFrame)
        }
    }

    pub(crate) fn repair(&mut self) {
        let length = |v: &mut i64| *v = (*v).clamp(0, MAX_COORDINATE);
        let corner = |corner: &mut Corner| {
            corner.cell.row = corner.cell.row.min(MAX_ROWS - 1);
            corner.cell.col = corner.cell.col.min(MAX_COLS - 1);
            length(&mut corner.x);
            length(&mut corner.y);
        };
        match self {
            Anchor::Cells { from, to } => {
                corner(from);
                corner(to);
                to.cell.row = to.cell.row.max(from.cell.row);
                to.cell.col = to.cell.col.max(from.cell.col);
            }
            Anchor::Cell {
                from,
                width,
                height,
            } => {
                corner(from);
                length(width);
                length(height);
            }
            Anchor::Page {
                x,
                y,
                width,
                height,
            } => [x, y, width, height].into_iter().for_each(length),
        }
    }

    /// The place next to rows or columns that are taken out, for one on
    /// nothing but them.
    pub(crate) fn beside(&self, change: &Change) -> Self {
        let Change::Shift {
            rows, at, count, ..
        } = *change
        else {
            return *self;
        };
        let max = if rows { MAX_ROWS } else { MAX_COLS };
        let lines = Lines { rows, at, count };
        let gone = u32::try_from(count.unsigned_abs()).unwrap_or(max);
        let next = at.saturating_add(gone);
        let start = match self {
            Anchor::Cells { from, .. } | Anchor::Cell { from, .. } => lines.of(from).0,
            Anchor::Page { .. } => return *self,
        };
        let moved = |corner: &Corner| {
            let (index, into) = lines.of(corner);
            let into = if index == start { 0 } else { into };
            // After them, or before them at the end of the sheet.
            let index = match next < max {
                true => (next + (index - start)).min(max - 1),
                false => at.saturating_sub(1),
            };
            lines.put(corner, (index, into))
        };
        match self {
            Anchor::Cells { from, to } => Anchor::Cells {
                from: moved(from),
                to: moved(to),
            },
            Anchor::Cell {
                from,
                width,
                height,
            } => Anchor::Cell {
                from: moved(from),
                width: *width,
                height: *height,
            },
            Anchor::Page { .. } => *self,
        }
    }

    /// Where it is once rows or columns were put in or taken out, as Excel
    /// moves objects; a sort and a cut leave it to whoever makes them.
    fn follow(&self, sheet: SheetId, change: &Change) -> Option<Self> {
        let Change::Shift {
            sheet: own,
            rows,
            at,
            count,
        } = *change
        else {
            return Some(*self);
        };
        if own != sheet {
            return Some(*self);
        }
        let lines = Lines { rows, at, count };
        match self {
            Anchor::Cells { from, to } => {
                let (from, to) = lines.span(from, to)?;
                Some(Anchor::Cells { from, to })
            }
            Anchor::Cell {
                from,
                width,
                height,
            } => Some(Anchor::Cell {
                from: lines.start(from),
                width: *width,
                height: *height,
            }),
            Anchor::Page { .. } => Some(*self),
        }
    }
}

/// Rows (or columns) put in at `at`, or taken out for a `count` below zero.
#[derive(Clone, Copy)]
struct Lines {
    rows: bool,
    at: u32,
    count: i64,
}

impl Lines {
    /// The row (or column) a corner is in, and how far into it.
    fn of(&self, corner: &Corner) -> (u32, i64) {
        if self.rows {
            (corner.cell.row, corner.y)
        } else {
            (corner.cell.col, corner.x)
        }
    }

    fn put(&self, corner: &Corner, (index, into): (u32, i64)) -> Corner {
        let mut corner = *corner;
        if self.rows {
            (corner.cell.row, corner.y) = (index, into);
        } else {
            (corner.cell.col, corner.x) = (index, into);
        }
        corner
    }

    fn removes(&self, index: u32) -> bool {
        let index = i64::from(index);
        let at = i64::from(self.at);
        self.count < 0 && (at..at - self.count).contains(&index)
    }

    /// Where a row that stays goes. One pushed over the edge of the sheet
    /// stops there.
    fn moved(&self, index: u32) -> u32 {
        if index < self.at {
            return index;
        }
        let max = if self.rows { MAX_ROWS } else { MAX_COLS };
        (i64::from(index) + self.count).clamp(0, i64::from(max) - 1) as u32
    }

    /// Where an object starts: at the edge left by the rows it started in,
    /// if those go.
    fn start(&self, from: &Corner) -> Corner {
        let (index, into) = self.of(from);
        let now = if self.removes(index) {
            (self.at, 0)
        } else {
            (self.moved(index), into)
        };
        self.put(from, now)
    }

    fn span(&self, from: &Corner, to: &Corner) -> Option<(Corner, Corner)> {
        let (first, _) = self.of(from);
        let (end, into) = self.of(to);
        // What ends on the line between two rows goes with the one before.
        let on_line = into == 0 && end > first;
        let last = if on_line { end - 1 } else { end };
        if self.removes(first) && self.removes(last) {
            return None;
        }
        let max = if self.rows { MAX_ROWS } else { MAX_COLS };
        let now = if self.removes(last) {
            (self.at, 0)
        } else if on_line {
            ((self.moved(last) + 1).min(max - 1), 0)
        } else {
            (self.moved(last), into)
        };
        Some((self.start(from), self.put(to, now)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: SheetId = SheetId(1);

    fn corner(cell: &str, x: i64, y: i64) -> Corner {
        Corner {
            cell: cell.parse().unwrap(),
            x,
            y,
        }
    }

    fn shift(rows: bool, at: u32, count: i64) -> Change {
        Change::Shift {
            sheet: SHEET,
            rows,
            at,
            count,
        }
    }

    /// Where an object from B3 to E8 goes, by its two corners.
    fn follow(to: Corner, change: Change) -> Option<(Corner, Corner)> {
        let from = corner("B3", 100, 200);
        match (Anchor::Cells { from, to }).follow(SHEET, &change)? {
            Anchor::Cells { from, to } => Some((from, to)),
            _ => unreachable!(),
        }
    }

    #[test]
    fn rows_and_columns_push_stretch_and_cut_what_lies_on_them() {
        let from = corner("B3", 100, 200);
        let to = corner("E8", 300, 400);
        let went = |change| follow(to, change);
        // Above and to the left of it, it goes along; past its end, it stays.
        assert_eq!(
            went(shift(true, 0, 2)),
            Some((corner("B5", 100, 200), corner("E10", 300, 400)))
        );
        assert_eq!(
            went(shift(false, 1, 1)),
            Some((corner("C3", 100, 200), corner("F8", 300, 400)))
        );
        assert_eq!(went(shift(true, 8, 5)), Some((from, to)));
        // Among its rows it grows, and shrinks when some of them go.
        assert_eq!(
            went(shift(true, 5, 3)),
            Some((from, corner("E11", 300, 400)))
        );
        assert_eq!(
            went(shift(true, 4, -2)),
            Some((from, corner("E6", 300, 400)))
        );
        // Where the rows it starts or ends in go, it starts or ends on the
        // line they leave.
        assert_eq!(
            went(shift(true, 1, -3)),
            Some((corner("B2", 100, 0), corner("E5", 300, 400)))
        );
        assert_eq!(went(shift(true, 6, -9)), Some((from, corner("E7", 300, 0))));
        // With all of its rows it goes itself.
        assert_eq!(went(shift(true, 2, -6)), None);
        assert_eq!(went(shift(false, 0, -5)), None);
        assert_eq!(went(shift(false, 2, -5)).unwrap().1, corner("C8", 0, 400));
    }

    #[test]
    fn what_ends_on_a_line_ends_with_the_row_before_it() {
        let to = corner("E9", 300, 0);
        let went = |change| follow(to, change).unwrap().1;
        assert_eq!(went(shift(true, 8, 4)), to);
        assert_eq!(went(shift(true, 7, 4)), corner("E13", 300, 0));
        assert_eq!(went(shift(true, 8, -4)), to);
        assert_eq!(went(shift(true, 7, -1)), corner("E8", 300, 0));
        assert_eq!(follow(to, shift(true, 2, -6)), None);
    }

    #[test]
    fn objects_that_keep_their_size_or_place_do() {
        let held = Anchor::Cell {
            from: corner("B3", 100, 200),
            width: 5_000_000,
            height: 3_000_000,
        };
        assert_eq!(
            held.follow(SHEET, &shift(true, 0, -9)).unwrap().cell(),
            Some("B1".parse().unwrap())
        );
        let page = Anchor::Page {
            x: 1,
            y: 2,
            width: 3,
            height: 4,
        };
        assert_eq!(page.follow(SHEET, &shift(true, 0, 9)), Some(page));
        assert_eq!(held.follow(SheetId(2), &shift(true, 0, 9)), Some(held));
    }
}
