//! Ranges of a sheet, to be asked which of them meet some cells.

use crate::{CellRange, CellRef};

/// Ranges over more columns than this are kept apart from the columns.
const NARROW: u32 = 4;

/// The ranges of one sheet, each with a tag of its owner's. Ranges are only
/// ever added: the owner passes over those it has let go of, and makes a new
/// index when there are too many.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ranges {
    /// By column, the ranges over a few columns.
    columns: Vec<Lines>,
    wide: Lines,
    len: usize,
}

impl Ranges {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn add(&mut self, range: CellRange, tag: u64) {
        self.len += 1;
        let entry = Entry { range, tag };
        if range.cols() > NARROW {
            self.wide.add(entry);
            return;
        }
        let end = range.end.col as usize;
        if self.columns.len() <= end {
            self.columns.resize_with(end + 1, Lines::default);
        }
        for lines in &mut self.columns[range.start.col as usize..=end] {
            lines.add(entry);
        }
    }

    /// Calls `f` with the tag and the range of each that meets `range`,
    /// perhaps more than once.
    pub fn meeting(&self, range: CellRange, mut f: impl FnMut(u64, CellRange)) {
        let end = (range.end.col as usize + 1).min(self.columns.len());
        if let Some(columns) = self.columns.get(range.start.col as usize..end) {
            for lines in columns {
                lines.meeting(range, &mut f);
            }
        }
        self.wide.meeting(range, &mut |tag, met: CellRange| {
            if met.start.col <= range.end.col && met.end.col >= range.start.col {
                f(tag, met);
            }
        });
    }

}

#[derive(Clone, Copy, Debug)]
struct Entry {
    range: CellRange,
    tag: u64,
}

/// Ranges by their rows: sorted by the first, under a tree of the last
/// ones, so that those meeting some rows are found without looking at the
/// others.
#[derive(Clone, Debug, Default)]
struct Lines {
    sorted: Vec<Entry>,
    /// The greatest last row under each node of a tree over `sorted`,
    /// whose leaves are the second half.
    last: Vec<u32>,
    /// Added since `sorted` was made.
    added: Vec<Entry>,
}

impl Lines {
    fn add(&mut self, entry: Entry) {
        self.added.push(entry);
        // Sorted in once there is a good deal of it: going through a few
        // one by one costs less than sorting them all each time.
        if self.added.len() > 16 + self.sorted.len() / 16 {
            self.settle();
        }
    }

    fn settle(&mut self) {
        self.sorted.append(&mut self.added);
        self.sorted.sort_by_key(|entry| entry.range.start.row);
        let leaves = self.sorted.len().next_power_of_two();
        self.last.clear();
        self.last.resize(2 * leaves, 0);
        for (i, entry) in self.sorted.iter().enumerate() {
            // One more than the row, as 0 is for the leaves there are not.
            self.last[leaves + i] = entry.range.end.row + 1;
        }
        for i in (1..leaves).rev() {
            self.last[i] = self.last[2 * i].max(self.last[2 * i + 1]);
        }
    }

    fn meeting(&self, range: CellRange, f: &mut impl FnMut(u64, CellRange)) {
        let (first, last) = (range.start.row, range.end.row);
        for entry in &self.added {
            if entry.range.start.row <= last && entry.range.end.row >= first {
                f(entry.tag, entry.range);
            }
        }
        let count = self
            .sorted
            .partition_point(|entry| entry.range.start.row <= last);
        if count == 0 {
            return;
        }
        let leaves = self.last.len() / 2;
        // Down the tree, leaving out what ends too early or starts too late.
        let mut todo = [0usize; 64];
        let mut held = 1;
        todo[0] = 1;
        while held > 0 {
            held -= 1;
            let node = todo[held];
            if self.last[node] <= first {
                continue;
            }
            if node >= leaves {
                let entry = &self.sorted[node - leaves];
                f(entry.tag, entry.range);
                continue;
            }
            // The first leaf under the right half.
            let depth = usize::BITS - 1 - (2 * node + 1).leading_zeros();
            let width = leaves >> depth;
            let right = (2 * node + 1) * width - leaves;
            if right < count {
                todo[held] = 2 * node + 1;
                held += 1;
            }
            todo[held] = 2 * node;
            held += 1;
        }
    }
}

/// The cells of a column from one row to another.
pub(crate) fn column(col: u32, first: u32, last: u32) -> CellRange {
    CellRange {
        start: CellRef::new(first, col),
        end: CellRef::new(last, col),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_going_through_them_all_finds() {
        let mut seed = 7u32;
        let mut random = move |below: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 8) % below
        };
        let mut some = |most: u32| {
            let (row, col) = (random(200), random(12));
            CellRange {
                start: CellRef::new(row, col),
                end: CellRef::new(row + random(most), col + random(8)),
            }
        };
        let mut ranges = Ranges::default();
        let mut all = Vec::new();
        for tag in 0..600u64 {
            let range = some(if tag % 7 == 0 { 150 } else { 4 });
            ranges.add(range, tag);
            all.push(range);
            let asked = some(20);
            let mut found = Vec::new();
            ranges.meeting(asked, |tag, range| {
                assert_eq!(all[tag as usize], range);
                found.push(tag);
            });
            found.sort_unstable();
            found.dedup();
            let right: Vec<u64> = (0..)
                .zip(&all)
                .filter(|(_, range)| range.intersects(&asked))
                .map(|(tag, _)| tag)
                .collect();
            assert_eq!(found, right);
        }
    }
}
