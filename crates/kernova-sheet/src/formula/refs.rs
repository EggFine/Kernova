//! Adjusting references when rows, columns or sheets change, and when a
//! formula is copied.

use super::ast::{Addr, Area, Expr, Line, Reference};
use super::parse::parse;
use crate::cell::{MAX_COLS, MAX_ROWS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    Rows,
    Cols,
}

/// Rows or columns inserted (`count` > 0) or deleted (`count` < 0) at
/// `at` on a sheet.
#[derive(Clone, Debug)]
pub(crate) struct Shift<'a> {
    pub sheet: &'a str,
    pub axis: Axis,
    pub at: u32,
    pub count: i64,
}

impl Shift<'_> {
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

    fn area(&self, area: Area) -> Option<Area> {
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

/// Applies `f` to a formula's references, giving the new text if anything
/// changed. Formulas Kernova cannot read are left as they are.
fn rewrite(text: &str, mut f: impl FnMut(&Reference) -> Option<Reference>) -> Option<String> {
    let mut expr = parse(text).ok()?;
    expr.map_refs(&mut f).then(|| expr.to_text())
}

fn same_sheet(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// A formula on sheet `own` after rows or columns of a sheet changed.
pub(crate) fn shift_formula(text: &str, own: &str, shift: &Shift<'_>) -> Option<String> {
    rewrite(text, |reference| {
        let target = reference.sheet.as_deref().unwrap_or(own);
        if !same_sheet(target, shift.sheet) {
            return Some(reference.clone());
        }
        Some(Reference {
            sheet: reference.sheet.clone(),
            area: shift.area(reference.area)?,
        })
    })
}

/// A formula after a sheet was renamed.
pub(crate) fn rename_in_formula(text: &str, old: &str, new: &str) -> Option<String> {
    rewrite(text, |reference| match &reference.sheet {
        Some(name) if same_sheet(name, old) => Some(Reference {
            sheet: Some(new.to_owned()),
            area: reference.area,
        }),
        _ => Some(reference.clone()),
    })
}

/// A formula after a sheet was deleted: references to it become `#REF!`.
pub(crate) fn delete_sheet_in_formula(text: &str, deleted: &str) -> Option<String> {
    rewrite(text, |reference| match &reference.sheet {
        Some(name) if same_sheet(name, deleted) => None,
        _ => Some(reference.clone()),
    })
}

/// A formula copied `rows` down and `cols` right: relative references move
/// with it, and those that would leave the sheet become `#REF!`.
pub(crate) fn offset_formula(expr: &mut Expr, rows: i64, cols: i64) -> bool {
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
    expr.map_refs(&mut |reference| {
        let area = match reference.area {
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
        };
        Some(Reference {
            sheet: reference.sheet.clone(),
            area,
        })
    })
}
