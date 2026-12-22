//! Adjusting references when rows, columns or sheets change, and when a
//! formula is copied.

use super::ast::{Addr, Area, Expr, Line, Reference, write_sheet};
use super::tokens::{Named, references};
use crate::cell::{MAX_COLS, MAX_ROWS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    Rows,
    Cols,
}

/// Rows or columns inserted (`count` > 0) or deleted (`count` < 0) at
/// `at` on a sheet.
#[derive(Clone, Debug)]
pub(crate) struct Shift {
    pub axis: Axis,
    pub at: u32,
    pub count: i64,
}

impl Shift {
    fn max(&self) -> u32 {
        match self.axis {
            Axis::Rows => MAX_ROWS,
            Axis::Cols => MAX_COLS,
        }
    }

    /// Where a span of rows or columns goes: `None` if it is deleted.
    pub(crate) fn pair(&self, lo: u32, hi: u32) -> Option<(u32, u32)> {
        let max = self.max();
        if self.count > 0 {
            let n = self.count as u64;
            let lo2 = if lo >= self.at {
                u64::from(lo) + n
            } else {
                u64::from(lo)
            };
            let hi2 = if hi >= self.at {
                u64::from(hi) + n
            } else {
                u64::from(hi)
            };
            if lo2 >= u64::from(max) {
                return None;
            }
            Some((lo2 as u32, hi2.min(u64::from(max) - 1) as u32))
        } else {
            let n = (-self.count) as u32;
            let end = self.at.saturating_add(n);
            if lo >= self.at && hi < end {
                return None;
            }
            let lo2 = if lo < self.at {
                lo
            } else if lo < end {
                self.at
            } else {
                lo - n
            };
            let hi2 = if hi < self.at {
                hi
            } else if hi < end {
                self.at - 1
            } else {
                hi - n
            };
            Some((lo2, hi2))
        }
    }

    /// Where one row or column goes.
    pub(crate) fn one(&self, index: u32) -> Option<u32> {
        self.pair(index, index).map(|(i, _)| i)
    }

    pub(crate) fn area(&self, area: Area) -> Option<Area> {
        let rows = self.axis == Axis::Rows;
        let get = |a: &Addr| if rows { a.row } else { a.col };
        let set = |a: &mut Addr, v: u32| {
            if rows { a.row = v } else { a.col = v }
        };
        Some(match area {
            Area::Cell(mut a) => {
                let moved = self.one(get(&a))?;
                set(&mut a, moved);
                Area::Cell(a)
            }
            Area::Range(mut a, mut b) => {
                let (lo, hi) = (get(&a).min(get(&b)), get(&a).max(get(&b)));
                let (lo2, hi2) = self.pair(lo, hi)?;
                if get(&a) <= get(&b) {
                    set(&mut a, lo2);
                    set(&mut b, hi2);
                } else {
                    set(&mut a, hi2);
                    set(&mut b, lo2);
                }
                Area::Range(a, b)
            }
            Area::Rows(a, b) if rows => {
                let (lo, hi) = self.pair(a.index.min(b.index), a.index.max(b.index))?;
                Area::Rows(Line { index: lo, ..a }, Line { index: hi, ..b })
            }
            Area::Cols(a, b) if !rows => {
                let (lo, hi) = self.pair(a.index.min(b.index), a.index.max(b.index))?;
                Area::Cols(Line { index: lo, ..a }, Line { index: hi, ..b })
            }
            other => other,
        })
    }
}

/// Applies `f` to the references found in any formula text, giving the new
/// text if anything changed. A reference to a run of sheets
/// (`一月:三月!A1`) keeps its cells, as in Excel, and follows the names of
/// its first and last sheet.
pub(crate) fn rewrite_tokens(
    text: &str,
    mut f: impl FnMut(&Reference) -> Option<Reference>,
) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    let mut changed = false;
    for found in references(text) {
        let area = found.area;
        let mut written = String::new();
        let same = match &found.sheet {
            Named::Own | Named::One(_) => {
                let sheet = match &found.sheet {
                    Named::One(name) => Some(name.clone()),
                    _ => None,
                };
                let old = Reference { sheet, area };
                let new = f(&old);
                match &new {
                    Some(new) => new.write(&mut written),
                    None => written.push_str("#REF!"),
                }
                new.as_ref() == Some(&old)
            }
            Named::Run(first, last) => {
                // Asked with the whole sheet, which only a change to the
                // sheet itself changes.
                let line = |index| Line { index, abs: true };
                let mut end = |name: &str| {
                    f(&Reference {
                        sheet: Some(name.to_owned()),
                        area: Area::Cols(line(0), line(MAX_COLS - 1)),
                    })
                    .and_then(|new| new.sheet)
                };
                let ends = (end(first), end(last));
                let same = ends.0.as_ref() == Some(first) && ends.1.as_ref() == Some(last);
                match ends {
                    (Some(a), Some(b)) => write_run(&mut written, &a, &b, area),
                    _ => written.push_str("#REF!"),
                }
                same
            }
        };
        if !same {
            out.push_str(&text[from..found.span.start]);
            out.push_str(&written);
            from = found.span.end;
            changed = true;
        }
    }
    out.push_str(&text[from..]);
    changed.then_some(out)
}

/// Writes a reference to a run of sheets.
pub(crate) fn write_run(out: &mut String, first: &str, last: &str, area: Area) {
    if super::ast::needs_quotes(first) || super::ast::needs_quotes(last) {
        write_sheet(out, &format!("{first}:{last}"));
    } else {
        out.push_str(&format!("{first}:{last}!"));
    }
    area.write(out);
}

/// What a formula copied `rows` down and `cols` right refers to in place of
/// `area`: relative ends move with it. `None` if that leaves the sheet.
pub(crate) fn offset_area(area: Area, rows: i64, cols: i64) -> Option<Area> {
    let shift = |value: u32, by: i64, abs: bool, max: u32| -> Option<u32> {
        if abs {
            return Some(value);
        }
        let moved = i64::from(value) + by;
        (0..i64::from(max)).contains(&moved).then_some(moved as u32)
    };
    let addr = |a: Addr| -> Option<Addr> {
        Some(Addr {
            row: shift(a.row, rows, a.row_abs, MAX_ROWS)?,
            col: shift(a.col, cols, a.col_abs, MAX_COLS)?,
            ..a
        })
    };
    Some(match area {
        Area::Cell(a) => Area::Cell(addr(a)?),
        Area::Range(a, b) => Area::Range(addr(a)?, addr(b)?),
        Area::Rows(a, b) => Area::Rows(
            Line {
                index: shift(a.index, rows, a.abs, MAX_ROWS)?,
                ..a
            },
            Line {
                index: shift(b.index, rows, b.abs, MAX_ROWS)?,
                ..b
            },
        ),
        Area::Cols(a, b) => Area::Cols(
            Line {
                index: shift(a.index, cols, a.abs, MAX_COLS)?,
                ..a
            },
            Line {
                index: shift(b.index, cols, b.abs, MAX_COLS)?,
                ..b
            },
        ),
    })
}

/// A formula copied `rows` down and `cols` right: relative references move
/// with it, and those that would leave the sheet become `#REF!`.
pub(crate) fn offset_formula(expr: &mut Expr, rows: i64, cols: i64) -> bool {
    expr.map_refs(&mut |reference| {
        Some(Reference {
            sheet: reference.sheet.clone(),
            area: offset_area(reference.area, rows, cols)?,
        })
    })
}

/// A formula pasted with rows and columns swapped (转置), from the cell
/// `at` to `target`, both `(row, column)`: a relative reference keeps its
/// distance from the cell with the two swapped, so one to the cell on the
/// left points to the cell above; an absolute one stays.
pub(crate) fn transpose_formula(expr: &mut Expr, at: (u32, u32), target: (u32, u32)) -> bool {
    let addr = |a: Addr| -> Option<Addr> {
        let down = i64::from(a.row) - i64::from(at.0);
        let right = i64::from(a.col) - i64::from(at.1);
        let row = if a.row_abs {
            i64::from(a.row)
        } else {
            i64::from(target.0) + right
        };
        let col = if a.col_abs {
            i64::from(a.col)
        } else {
            i64::from(target.1) + down
        };
        ((0..i64::from(MAX_ROWS)).contains(&row) && (0..i64::from(MAX_COLS)).contains(&col))
            .then_some(Addr {
                row: row as u32,
                col: col as u32,
                ..a
            })
    };
    expr.map_refs(&mut |reference| {
        let area = match reference.area {
            Area::Cell(a) => Area::Cell(addr(a)?),
            Area::Range(a, b) => Area::Range(addr(a)?, addr(b)?),
            other => other,
        };
        Some(Reference {
            sheet: reference.sheet.clone(),
            area,
        })
    })
}

/// A block of cells moved, as Excel's cut and paste moves them: from rows
/// `top..=bottom` and columns `left..=right` of sheet `from`, by `rows`
/// down and `cols` right, onto sheet `to`.
#[derive(Clone, Debug)]
pub(crate) struct Move {
    pub top: u32,
    pub left: u32,
    pub bottom: u32,
    pub right: u32,
    pub rows: i64,
    pub cols: i64,
}

impl Move {
    pub(crate) fn in_source(&self, a: Addr) -> bool {
        (self.top..=self.bottom).contains(&a.row) && (self.left..=self.right).contains(&a.col)
    }

    pub(crate) fn in_destination(&self, a: Addr) -> bool {
        let row = i64::from(a.row) - self.rows;
        let col = i64::from(a.col) - self.cols;
        (i64::from(self.top)..=i64::from(self.bottom)).contains(&row)
            && (i64::from(self.left)..=i64::from(self.right)).contains(&col)
    }

    pub(crate) fn moved(&self, a: Addr) -> Addr {
        Addr {
            row: (i64::from(a.row) + self.rows) as u32,
            col: (i64::from(a.col) + self.cols) as u32,
            ..a
        }
    }

    /// The cells a reference covers, if it names cells and not whole rows
    /// or columns.
    pub(crate) fn corners(area: Area) -> Option<(Addr, Addr)> {
        match area {
            Area::Cell(a) => Some((a, a)),
            Area::Range(a, b) => Some((a, b)),
            Area::Rows(..) | Area::Cols(..) => None,
        }
    }
}
