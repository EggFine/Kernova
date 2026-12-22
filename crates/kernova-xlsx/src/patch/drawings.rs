//! Charts, pictures and shapes, which float over the cells and are tied to
//! them by their corners.

use super::follow::Follow;
use kernova_ooxml::tree::Elem;
use kernova_sheet::{CellRange, CellRef, Change, MAX_COLS, MAX_ROWS, Sheet, SheetId};

/// English Metric Units in a pixel and in a point.
const PIXEL: i64 = 9_525;
const POINT: f64 = 12_700.0;

/// How big the cells of a sheet are.
pub(super) struct Geometry<'a> {
    sheet: Option<&'a Sheet>,
    /// Of columns and rows with no size of their own.
    width: i64,
    height: i64,
}

impl<'a> Geometry<'a> {
    /// `root` is the worksheet, for the sizes it gives cells that have
    /// none of their own.
    pub fn new(sheet: Option<&'a Sheet>, root: &Elem) -> Self {
        let format = root.child("x:sheetFormatPr");
        let number = |name: &str| format?.attr(name)?.parse::<f64>().ok();
        Geometry {
            sheet,
            width: column(number("defaultColWidth").unwrap_or(kernova_sheet::DEFAULT_COLUMN_WIDTH)),
            height: (number("defaultRowHeight").unwrap_or(kernova_sheet::DEFAULT_ROW_HEIGHT)
                * POINT) as i64,
        }
    }

    fn size(&self, row: bool, index: u32) -> i64 {
        let Some(sheet) = self.sheet else {
            return if row { self.height } else { self.width };
        };
        if row {
            if sheet.filtered_out(index) {
                return 0;
            }
            sheet
                .props()
                .rows
                .get(&index)
                .map_or(self.height, |height| (height * POINT) as i64)
        } else {
            sheet
                .props()
                .columns
                .get(&index)
                .map_or(self.width, |width| column(*width))
        }
    }

    /// How far it is from one place to another, along the rows or the
    /// columns.
    fn distance(&self, row: bool, from: (u32, i64), to: (u32, i64)) -> i64 {
        let cells: i64 = (from.0..to.0.max(from.0))
            .map(|index| self.size(row, index))
            .sum();
        cells + self.clamp(row, to) - self.clamp(row, from)
    }

    /// The offset into a cell, no more than its size.
    fn clamp(&self, row: bool, at: (u32, i64)) -> i64 {
        at.1.clamp(0, self.size(row, at.0))
    }

    /// The place `far` on from another.
    fn on(&self, row: bool, from: (u32, i64), far: i64) -> (u32, i64) {
        let last = if row { MAX_ROWS } else { MAX_COLS } - 1;
        let mut left = far + self.clamp(row, from);
        let mut index = from.0;
        while index < last {
            let size = self.size(row, index);
            if left <= size {
                break;
            }
            left -= size;
            index += 1;
        }
        (index, left)
    }
}

/// A column's width in characters, as wide as Excel makes it.
fn column(width: f64) -> i64 {
    // Seven pixels to a digit, as in the usual font.
    let pixels = ((256.0 * width + 18.0) / 256.0 * 7.0).trunc();
    pixels.max(0.0) as i64 * PIXEL
}

/// A corner: a column with an offset into it, and a row with one.
type Corner = ((u32, i64), (u32, i64));

/// What happens to something over the cells when they change.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tie {
    /// It moves and grows with them.
    Both,
    /// It moves with its first cell and keeps its size.
    Place,
    /// It stays where it is on the sheet.
    None,
}

/// Where a corner is after rows or columns went in or out: at the edge of
/// what was taken out if it was in it.
fn shifted(change: &Change, id: SheetId, row: bool, at: (u32, i64)) -> (u32, i64) {
    match change {
        Change::Shift {
            sheet,
            rows,
            at: from,
            count,
        } if *sheet == id && *rows == row => match change.line(id, row, at.0) {
            Some(index) => (index, at.1),
            None if *count < 0 => (*from, 0),
            None => at,
        },
        _ => at,
    }
}

/// Where both corners of a box are now, or `None` if they are where they
/// were.
pub(super) fn follow_box(
    follow: &Follow<'_>,
    id: SheetId,
    was: (Corner, Corner),
    tie: Tie,
    old: &Geometry<'_>,
    new: &Geometry<'_>,
) -> Option<(Corner, Corner)> {
    let (mut from, mut to) = was;
    for change in follow.trail() {
        if let Some((sheet, rows, cols)) = taken(change, id, from, to) {
            if sheet == id {
                let moved = |(index, offset): (u32, i64), by: i64| {
                    ((i64::from(index) + by).max(0) as u32, offset)
                };
                from = (moved(from.0, cols), moved(from.1, rows));
                to = (moved(to.0, cols), moved(to.1, rows));
            }
            continue;
        }
        if tie != Tie::None {
            from = (
                shifted(change, id, false, from.0),
                shifted(change, id, true, from.1),
            );
            to = (
                shifted(change, id, false, to.0),
                shifted(change, id, true, to.1),
            );
        }
    }
    let keep = |row: bool, was: ((u32, i64), (u32, i64)), now: ((u32, i64), (u32, i64))| {
        let origin = (0, 0);
        match tie {
            Tie::Both => now,
            Tie::Place => {
                let size = old.distance(row, was.0, was.1);
                if new.distance(row, now.0, now.1) == size {
                    now
                } else {
                    (now.0, new.on(row, now.0, size))
                }
            }
            Tie::None => {
                let near = old.distance(row, origin, now.0);
                let size = old.distance(row, was.0, was.1);
                if new.distance(row, origin, now.0) == near
                    && new.distance(row, now.0, now.1) == size
                {
                    now
                } else {
                    let start = new.on(row, origin, near);
                    (start, new.on(row, start, size))
                }
            }
        }
    };
    let columns = keep(false, (was.0.0, was.1.0), (from.0, to.0));
    let rows = keep(true, (was.0.1, was.1.1), (from.1, to.1));
    let now = ((columns.0, rows.0), (columns.1, rows.1));
    (now != was).then_some(now)
}

/// Whether a cut took the cells a box is over, all of them, and by how
/// far down and right.
fn taken(change: &Change, id: SheetId, from: Corner, to: Corner) -> Option<(SheetId, i64, i64)> {
    let Change::Move {
        from: sheet,
        range,
        to: other,
        at,
    } = change
    else {
        return None;
    };
    let over = CellRange {
        start: CellRef::new(from.1.0, from.0.0),
        // A box that ends where a cell starts is not over it.
        end: CellRef::new(
            to.1.0.saturating_sub(u32::from(to.1.1 == 0)).max(from.1.0),
            to.0.0.saturating_sub(u32::from(to.0.1 == 0)).max(from.0.0),
        ),
    };
    (*sheet == id && range.contains(over.start) && range.contains(over.end)).then(|| {
        (
            *other,
            i64::from(at.row) - i64::from(range.start.row),
            i64::from(at.col) - i64::from(range.start.col),
        )
    })
}

/// A corner as `xdr:from` and `xdr:to` give it.
fn corner(elem: &Elem) -> Option<Corner> {
    let number = |name: &str| elem.child(name)?.text().trim().parse::<i64>().ok();
    let index = |name: &str| number(name)?.try_into().ok();
    Some((
        (index("xdr:col")?, number("xdr:colOff").unwrap_or(0)),
        (index("xdr:row")?, number("xdr:rowOff").unwrap_or(0)),
    ))
}

fn set_corner(elem: &mut Elem, at: Corner) {
    for (name, value) in [
        ("xdr:col", i64::from(at.0.0)),
        ("xdr:colOff", at.0.1),
        ("xdr:row", i64::from(at.1.0)),
        ("xdr:rowOff", at.1.1),
    ] {
        if let Some(child) = elem.child_mut(name) {
            child.set_text(&value.to_string());
        }
    }
}

/// Follows the corners an element holds in its `from` and `to`.
pub(super) fn follow_corners(
    elem: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    tie: Tie,
    old: &Geometry<'_>,
    new: &Geometry<'_>,
) {
    // A worksheet's own list of controls writes them in its namespace.
    let (start, end) = if elem.child("x:from").is_some() {
        ("x:from", "x:to")
    } else {
        ("xdr:from", "xdr:to")
    };
    let Some(from) = elem.child(start).and_then(corner) else {
        return;
    };
    let to = elem.child(end).and_then(corner);
    let Some(now) = follow_box(follow, id, (from, to.unwrap_or(from)), tie, old, new) else {
        return;
    };
    if let Some(elem) = elem.child_mut(start) {
        set_corner(elem, now.0);
    }
    if to.is_some()
        && let Some(elem) = elem.child_mut(end)
    {
        set_corner(elem, now.1);
    }
}

/// Follows everything in a drawing part: where it is, and the cells that
/// text boxes show.
pub(super) fn follow_drawing(
    root: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    old: &Geometry<'_>,
    new: &Geometry<'_>,
) {
    for anchor in root.elements_mut() {
        let tie = match anchor.name() {
            "xdr:twoCellAnchor" => match anchor.attr("editAs") {
                Some("oneCell") => Tie::Place,
                Some("absolute") => Tie::None,
                _ => Tie::Both,
            },
            "xdr:oneCellAnchor" => Tie::Place,
            // One within a choice between ways to write it.
            _ => {
                for inner in anchor.elements_mut() {
                    for anchor in inner.elements_mut() {
                        if anchor.is("xdr:twoCellAnchor") {
                            follow_corners(anchor, follow, id, Tie::Both, old, new);
                        }
                    }
                }
                continue;
            }
        };
        follow_corners(anchor, follow, id, tie, old, new);
    }
    follow_text_links(root, follow, id);
}

/// The cells whose text shapes show.
pub(super) fn follow_text_links(root: &mut Elem, follow: &Follow<'_>, id: SheetId) {
    root.walk_mut(&mut |elem| {
        if let Some(link) = elem.attr("textlink").map(str::to_owned)
            && !link.is_empty()
        {
            let now = follow.formula(&link, id);
            if now != link {
                elem.set_attr("textlink", now);
            }
        }
    });
}

/// The controls and objects a worksheet lists with their places, and the
/// cells a control is tied to.
pub(super) fn follow_controls(
    root: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    old: &Geometry<'_>,
    new: &Geometry<'_>,
) {
    for list in ["x:oleObjects", "x:controls"] {
        let Some(list) = root.child_mut(list) else {
            continue;
        };
        list.walk_mut(&mut |elem| {
            for name in ["linkedCell", "listFillRange"] {
                follow_attribute(elem, name, follow, id);
            }
            if elem.is("x:anchor") {
                let on = |name: &str| matches!(elem.attr(name), Some("1" | "true"));
                let tie = match (on("moveWithCells"), on("sizeWithCells")) {
                    (_, true) => Tie::Both,
                    (true, false) => Tie::Place,
                    _ => Tie::None,
                };
                follow_corners(elem, follow, id, tie, old, new);
            }
        });
    }
}

/// Follows a formula in an attribute.
pub(super) fn follow_attribute(elem: &mut Elem, name: &str, follow: &Follow<'_>, id: SheetId) {
    if let Some(text) = elem.attr(name).map(str::to_owned) {
        let now = follow.formula(&text, id);
        if now != text {
            elem.set_attr(name, now);
        }
    }
}
