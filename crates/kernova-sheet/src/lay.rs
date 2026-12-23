//! Where the cells of a sheet are, in EMU, and the objects over them.
//!
//! Columns and rows are as wide and tall as the grid shows them at 100%: a
//! whole number of pixels of 96 to the inch, which is also what Excel goes
//! by when it says where an object is.

use crate::object::{Anchor, Corner, Object};
use crate::sheet::{DEFAULT_COLUMN_WIDTH, DEFAULT_ROW_HEIGHT};
use crate::{CellRange, CellRef, MAX_COLS, MAX_ROWS, Sheet};
use kernova_shapes::Frame;
use std::collections::BTreeMap;

/// EMU to a pixel, of which there are 96 to the inch.
pub const EMU_PER_PIXEL: i64 = 9_525;

/// How wide a column is in pixels at 100%, by its width in characters: 7
/// pixels a digit of Calibri 11 and 5 of padding, as Excel draws it.
pub fn column_pixels(width: f64) -> i64 {
    if width <= 0.0 {
        0
    } else {
        (width * 7.0 + 5.0).round() as i64
    }
}

/// How tall a row is in pixels at 100%, by its height in points.
pub fn row_pixels(points: f64) -> i64 {
    (points * 96.0 / 72.0).round() as i64
}

/// The rows (or columns) of a sheet end to end: most of one size, some of
/// their own.
struct Line {
    usual: i64,
    own: BTreeMap<u32, i64>,
    count: u32,
}

impl Line {
    fn size(&self, index: u32) -> i64 {
        self.own.get(&index).copied().unwrap_or(self.usual)
    }

    /// Where one starts.
    fn start(&self, index: u32) -> i64 {
        let own = self.own.range(..index);
        let more: i64 = own.map(|(_, size)| size - self.usual).sum();
        i64::from(index) * self.usual + more
    }

    /// The one something is in, and how far into it. What lies past the
    /// last is at its end.
    fn at(&self, place: i64) -> (u32, i64) {
        let place = place.max(0);
        let (mut next, mut start) = (0u32, 0i64);
        let usual = |next: u32, start: i64| {
            let ahead = (place - start) / self.usual;
            (next + ahead as u32, place - start - ahead * self.usual)
        };
        for (&index, &size) in &self.own {
            let before = i64::from(index - next) * self.usual;
            if place < start + before {
                return usual(next, start);
            }
            start += before;
            if place < start + size {
                return (index, place - start);
            }
            start += size;
            next = index + 1;
        }
        if next < self.count {
            let end = start + i64::from(self.count - next) * self.usual;
            if place < end {
                return usual(next, start);
            }
        }
        (self.count - 1, self.size(self.count - 1))
    }
}

impl Sheet {
    fn columns(&self) -> Line {
        let own = self.props.columns.iter();
        Line {
            usual: column_pixels(DEFAULT_COLUMN_WIDTH) * EMU_PER_PIXEL,
            own: own
                .map(|(col, width)| (*col, column_pixels(*width) * EMU_PER_PIXEL))
                .collect(),
            count: MAX_COLS,
        }
    }

    fn rows(&self) -> Line {
        let own = self.props.rows.iter();
        let mut own: BTreeMap<u32, i64> = own
            .map(|(row, height)| (*row, row_pixels(*height) * EMU_PER_PIXEL))
            .collect();
        if let Some(filter) = &self.props.filter {
            own.extend(filter.hidden.iter().map(|row| (*row, 0)));
        }
        Line {
            usual: row_pixels(DEFAULT_ROW_HEIGHT) * EMU_PER_PIXEL,
            own,
            count: MAX_ROWS,
        }
    }

    /// Where a corner is, from the sheet's top left corner. What a file
    /// says is further into a cell than the cell is big ends at its edge.
    pub fn place_of(&self, corner: &Corner) -> (i64, i64) {
        let (columns, rows) = (self.columns(), self.rows());
        let CellRef { row, col } = corner.cell;
        (
            columns.start(col) + corner.x.min(columns.size(col)),
            rows.start(row) + corner.y.min(rows.size(row)),
        )
    }

    /// The cell a place of the sheet is in, and where in it.
    pub fn corner_at(&self, x: i64, y: i64) -> Corner {
        let ((col, x), (row, y)) = (self.columns().at(x), self.rows().at(y));
        Corner {
            cell: CellRef::new(row, col),
            x,
            y,
        }
    }

    /// Where an anchor holds an object, before it is turned: its left and
    /// top edge, its width and its height.
    pub fn frame_of(&self, anchor: &Anchor) -> Frame {
        match anchor {
            Anchor::Cells { from, to } => {
                let ((x, y), (right, bottom)) = (self.place_of(from), self.place_of(to));
                Frame::new(x, y, (right - x).max(0), (bottom - y).max(0))
            }
            Anchor::Cell {
                from,
                width,
                height,
            } => {
                let (x, y) = self.place_of(from);
                Frame::new(x, y, *width, *height)
            }
            Anchor::Page {
                x,
                y,
                width,
                height,
            } => Frame::new(*x, *y, *width, *height),
        }
    }

    /// Where an object is, and how it is turned.
    pub fn object_frame(&self, object: &Object) -> Frame {
        Frame {
            rotation: object.rotation,
            flip_h: object.flip_h,
            flip_v: object.flip_v,
            ..self.frame_of(&object.anchor)
        }
    }

    /// The anchor of the same kind as `like` that holds an object in
    /// another place.
    pub fn anchor_at(&self, like: &Anchor, frame: &Frame) -> Anchor {
        let (x, y) = (frame.x.max(0), frame.y.max(0));
        let (width, height) = (frame.width.max(0), frame.height.max(0));
        match like {
            Anchor::Cells { .. } => {
                let from = self.corner_at(x, y);
                let to = self.corner_at(x + width, y + height);
                Anchor::Cells { from, to }
            }
            Anchor::Cell { .. } => Anchor::Cell {
                from: self.corner_at(x, y),
                width,
                height,
            },
            Anchor::Page { .. } => Anchor::Page {
                x,
                y,
                width,
                height,
            },
        }
    }

    /// The cells an object covers a part of, before it is turned; `None`
    /// for one the cells do not hold.
    pub fn cells_under(&self, anchor: &Anchor) -> Option<CellRange> {
        let from = anchor.cell()?;
        let to = match anchor {
            Anchor::Cells { to, .. } => *to,
            _ => {
                let frame = self.frame_of(anchor);
                self.corner_at(frame.x + frame.width, frame.y + frame.height)
            }
        };
        // What ends on the line between two cells does not reach the next.
        let before = |index: u32, into: i64, first: u32| match into {
            0 => index.saturating_sub(1).max(first),
            _ => index.max(first),
        };
        let end = CellRef::new(
            before(to.cell.row, to.y, from.row),
            before(to.cell.col, to.x, from.col),
        );
        Some(CellRange::new(from, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AutoFilter, Origin, Workbook};

    const PIXEL: i64 = EMU_PER_PIXEL;

    fn at(cell: &str) -> CellRef {
        cell.parse().unwrap()
    }

    fn corner(cell: &str, x: i64, y: i64) -> Corner {
        Corner {
            cell: at(cell),
            x: x * PIXEL,
            y: y * PIXEL,
        }
    }

    fn book() -> Workbook {
        let mut book = Workbook::new();
        let sheet = book.active();
        book.edit(Origin::User, |tx| {
            tx.set_column_width(sheet, 1, Some(20.0))?;
            tx.set_column_width(sheet, 3, Some(0.0))?;
            tx.set_row_height(sheet, 2, Some(30.0))?;
            tx.set_auto_filter(sheet, Some("A1:C9".parse().unwrap()))
        })
        .unwrap();
        book
    }

    #[test]
    fn places_and_corners_go_both_ways() {
        let mut book = book();
        let mut filter = AutoFilter::new("A1:C9".parse().unwrap());
        filter.hidden = [4, 5].into();
        book.sheets[0].props.filter = Some(filter);
        let sheet = &book.sheets()[0];
        // 64 pixels to a column and 20 to a row, but B is 145 wide, D is
        // hidden, row 3 is 40 tall and rows 5 and 6 are filtered out.
        assert_eq!(
            sheet.place_of(&corner("C4", 3, 4)),
            ((64 + 145 + 3) * PIXEL, (20 + 20 + 40 + 4) * PIXEL)
        );
        assert_eq!(
            sheet.place_of(&corner("E8", 0, 0)),
            ((64 + 145 + 64) * PIXEL, (20 + 20 + 40 + 20 + 20) * PIXEL)
        );
        for (cell, x, y) in [
            ("A1", 0, 0),
            ("B3", 144, 39),
            ("C4", 3, 4),
            ("E7", 63, 19),
            ("Z90", 5, 6),
        ] {
            let corner = corner(cell, x, y);
            let (x, y) = sheet.place_of(&corner);
            assert_eq!(sheet.corner_at(x, y), corner, "{cell}");
        }
        // Further into a cell than it is big is its edge.
        assert_eq!(
            sheet.place_of(&corner("D5", 90, 90)),
            sheet.place_of(&corner("E7", 0, 0))
        );
        // Off the sheet at either end is the nearest that is on it.
        assert_eq!(sheet.corner_at(-5, -5), corner("A1", 0, 0));
        assert_eq!(
            sheet.corner_at(i64::MAX / 4, i64::MAX / 4),
            corner("XFD1048576", 64, 20)
        );
    }

    #[test]
    fn anchors_hold_the_same_place_each_in_its_way() {
        let book = book();
        let sheet = &book.sheets()[0];
        let frame = Frame::new(100 * PIXEL, 50 * PIXEL, 300 * PIXEL, 200 * PIXEL);
        let zero = Corner::default();
        let page = Anchor::Page {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
        let cells = Anchor::Cells {
            from: zero,
            to: zero,
        };
        let cell = Anchor::Cell {
            from: zero,
            width: 0,
            height: 0,
        };
        for like in [page, cells, cell] {
            let anchor = sheet.anchor_at(&like, &frame);
            assert_eq!(
                std::mem::discriminant(&anchor),
                std::mem::discriminant(&like)
            );
            assert_eq!(sheet.frame_of(&anchor), frame);
        }
        let under = |anchor: &Anchor| sheet.cells_under(anchor).map(|range| range.to_string());
        let held = sheet.anchor_at(&cells, &frame);
        assert_eq!(under(&held), Some("B3:F12".into()));
        assert_eq!(
            under(&sheet.anchor_at(&cell, &frame)),
            Some("B3:F12".into())
        );
        assert_eq!(under(&sheet.anchor_at(&page, &frame)), None);
        // One that fills its cells to the line covers those alone.
        let filling = Anchor::Cells {
            from: corner("B2", 0, 0),
            to: corner("C4", 0, 0),
        };
        assert_eq!(under(&filling), Some("B2:B3".into()));
    }
}
