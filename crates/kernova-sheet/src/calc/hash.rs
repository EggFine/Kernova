//! Hash maps by cell, which every read of a recalculation goes through:
//! quicker than the standard library's, which guards against keys chosen to
//! collide. A sheet's cells are not.

use crate::CellRef;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// Multiplies and folds, as `rustc` does for its own tables.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Quick(u64);

const SEED: u64 = 0xf135_7aea_2e62_a9c5;

impl Hasher for Quick {
    fn finish(&self) -> u64 {
        // The high bits are the well mixed ones, and the table takes the
        // low ones.
        self.0.rotate_left(26)
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_u64(u64::from(*byte));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = self.0.wrapping_add(n).wrapping_mul(SEED);
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

pub(crate) type QuickMap<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;
pub(crate) type QuickSet<K> = HashSet<K, BuildHasherDefault<Quick>>;

/// A cell of a workbook as one number.
pub(crate) fn key(sheet: usize, at: CellRef) -> u64 {
    // Rows take 20 bits and columns 14.
    (sheet as u64) << 34 | u64::from(at.col) << 20 | u64::from(at.row)
}

/// The cell a number stands for.
pub(crate) fn unkey(key: u64) -> (usize, CellRef) {
    let (row, col) = (key as u32 & 0xF_FFFF, (key >> 20) as u32 & 0x3FFF);
    ((key >> 34) as usize, CellRef::new(row, col))
}
