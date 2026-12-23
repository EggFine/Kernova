//! Which formulas a change means have to be calculated again.

use super::groups::{Group, Groups, Run, cells_of};
use super::hash::QuickMap;
use super::ranges::Ranges;
use super::spill::Spills;
use crate::CellRange;

/// Formulas to calculate again, in about the order they depend on each
/// other: each is found from one before it.
#[derive(Debug, Default)]
pub(crate) struct Dirty {
    pub runs: Vec<Run>,
    /// Of each group, a bit for each of its cells that is in `runs`.
    marked: QuickMap<u32, Vec<u64>>,
    /// How many of `runs` have been followed to those that read them.
    followed: usize,
}

/// What reads a range, as the tags of the index have it: a group, and which
/// of its references.
pub(crate) fn tag(group: u32, which: usize) -> u64 {
    u64::from(group) << 32 | which as u64
}

impl Dirty {
    /// Marks some cells of a group, from one row to another.
    pub fn add(&mut self, id: u32, group: &Group, first: u32, last: u32) {
        let bits = self
            .marked
            .entry(id)
            .or_insert_with(|| vec![0; (group.rows() as usize).div_ceil(64)]);
        let (mut at, end) = (first - group.first, last - group.first);
        // The rows newly marked, run by run.
        let mut from = None;
        while at <= end {
            let (word, bit) = ((at / 64) as usize, at % 64);
            // As far as this word goes, all at once if none is marked.
            let through = end.min(at | 63);
            let mask = (u64::MAX >> (63 - (through - at))) << bit;
            if bits[word] & mask == 0 {
                bits[word] |= mask;
                from.get_or_insert(at);
                at = through + 1;
                continue;
            }
            if bits[word] & mask == mask {
                if let Some(from) = from.take() {
                    self.runs.push(run(id, group, from, at - 1));
                }
                at = through + 1;
                continue;
            }
            if bits[word] >> bit & 1 == 0 {
                bits[word] |= 1 << bit;
                from.get_or_insert(at);
            } else if let Some(from) = from.take() {
                self.runs.push(run(id, group, from, at - 1));
            }
            at += 1;
        }
        if let Some(from) = from {
            self.runs.push(run(id, group, from, end));
        }
    }

    /// Marks the formulas that read any of `range`.
    pub fn touch(&mut self, groups: &Groups, index: &[Ranges], sheet: usize, range: CellRange) {
        let Some(ranges) = index.get(sheet) else {
            return;
        };
        ranges.meeting(range, |tag, _| {
            let id = (tag >> 32) as u32;
            if let Some(group) = groups.get(id)
                && let Some((first, last)) = group.reading(tag as u32 as usize, range)
            {
                self.add(id, group, first, last);
            }
        });
    }

    /// Marks everything that depends on what is marked.
    pub fn spread(&mut self, groups: &Groups, index: &[Ranges], spills: &Spills) {
        while let Some(&run) = self.runs.get(self.followed) {
            self.followed += 1;
            let Some(group) = groups.get(run.group) else {
                continue;
            };
            self.touch(
                groups,
                index,
                group.sheet,
                cells_of(group, run.first, run.last),
            );
            for range in spills.from(group.sheet, group.col, run.first, run.last) {
                self.touch(groups, index, group.sheet, range);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }
}

fn run(id: u32, group: &Group, first: u32, last: u32) -> Run {
    Run {
        group: id,
        first: group.first + first,
        last: group.first + last,
    }
}
