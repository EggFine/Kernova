//! The document's blocks in order, found by id without going through them
//! all.
//!
//! The blocks stand in one list, as [`Document::blocks`](crate::Document::blocks)
//! gives them. Beside it their ids are kept in groups of neighbours, and a
//! map tells which group each id is in. To find a block is to add up the
//! lengths of the groups before its own and look through that one; to put
//! one in or take one out changes one group, whatever stands after it.

use crate::{Block, BlockId};
use serde::{Serialize, Serializer};
use std::collections::HashMap;
use std::ops::Range;

/// The ids in a new group. Groups are cut in two at twice as many, and
/// joined to a neighbour when both have fewer together.
const GROUP: usize = 128;

#[derive(Clone, Debug, Default)]
pub(crate) struct Blocks {
    list: Vec<Block>,
    groups: Vec<Group>,
    /// The key of the group each id is in.
    group_of: HashMap<BlockId, u32>,
    next_key: u32,
}

#[derive(Clone, Debug)]
struct Group {
    key: u32,
    ids: Vec<BlockId>,
}

impl Blocks {
    /// The blocks in this order. Their ids must differ.
    pub(crate) fn new(list: Vec<Block>) -> Self {
        let mut blocks = Blocks::default();
        blocks.insert(0, list);
        blocks
    }

    pub(crate) fn as_slice(&self) -> &[Block] {
        &self.list
    }

    /// The index of a block in the list.
    pub(crate) fn index_of(&self, id: BlockId) -> Option<usize> {
        let key = *self.group_of.get(&id)?;
        let mut start = 0;
        for group in &self.groups {
            if group.key == key {
                return Some(start + group.ids.iter().position(|other| *other == id)?);
            }
            start += group.ids.len();
        }
        None
    }

    pub(crate) fn contains(&self, id: BlockId) -> bool {
        self.group_of.contains_key(&id)
    }

    /// A block, to change its content. Its id must stay.
    pub(crate) fn get_mut(&mut self, id: BlockId) -> Option<&mut Block> {
        let index = self.index_of(id)?;
        self.list.get_mut(index)
    }

    /// Puts blocks in before the one at `index`, or at the end.
    pub(crate) fn insert(&mut self, index: usize, blocks: Vec<Block>) {
        if blocks.is_empty() {
            return;
        }
        let ids: Vec<BlockId> = blocks.iter().map(|block| block.id).collect();
        self.list.splice(index..index, blocks);
        // Into the group the block before it is in, if there is one.
        let (mut at, mut start) = (0, 0);
        while at < self.groups.len() && start + self.groups[at].ids.len() < index {
            start += self.groups[at].ids.len();
            at += 1;
        }
        let mut all = ids.clone();
        let mut key = None;
        if at < self.groups.len() {
            let group = &mut self.groups[at];
            if group.ids.len() + ids.len() < 2 * GROUP {
                self.group_of.extend(ids.iter().map(|id| (*id, group.key)));
                let offset = index - start;
                group.ids.splice(offset..offset, ids);
                return;
            }
            // Too many for one group: it is made anew, together with them.
            let mut group = self.groups.remove(at);
            let offset = index - start;
            group.ids.splice(offset..offset, ids);
            all = group.ids;
            key = Some(group.key);
        }
        let mut made = Vec::with_capacity(all.len() / GROUP + 1);
        for ids in all.chunks(GROUP) {
            let key = key.take().unwrap_or_else(|| self.new_key());
            self.group_of.extend(ids.iter().map(|id| (*id, key)));
            made.push(Group {
                key,
                ids: ids.to_vec(),
            });
        }
        self.groups.splice(at..at, made);
    }

    /// Takes the blocks of a range out of the list.
    pub(crate) fn remove(&mut self, range: Range<usize>) -> Vec<Block> {
        let removed: Vec<Block> = self.list.splice(range.clone(), []).collect();
        for block in &removed {
            self.group_of.remove(&block.id);
        }
        let mut start = 0;
        for group in &mut self.groups {
            let end = start + group.ids.len();
            let from = range.start.clamp(start, end) - start;
            let to = range.end.clamp(start, end) - start;
            group.ids.drain(from..to);
            start = end;
        }
        self.groups.retain(|group| !group.ids.is_empty());
        self.join_small_groups(range.start);
        removed
    }

    /// Joins the groups around an index if they are small, so that many
    /// removals do not leave many groups of a few.
    fn join_small_groups(&mut self, index: usize) {
        let mut start = 0;
        let mut at = 0;
        while at + 1 < self.groups.len() {
            let len = self.groups[at].ids.len();
            if start + len >= index && len + self.groups[at + 1].ids.len() <= GROUP {
                let next = self.groups.remove(at + 1);
                let group = &mut self.groups[at];
                let key = group.key;
                self.group_of.extend(next.ids.iter().map(|id| (*id, key)));
                group.ids.extend(next.ids);
                continue;
            }
            if start > index {
                return;
            }
            start += len;
            at += 1;
        }
    }

    fn new_key(&mut self) -> u32 {
        self.next_key += 1;
        self.next_key
    }
}

impl PartialEq for Blocks {
    fn eq(&self, other: &Self) -> bool {
        self.list == other.list
    }
}

impl Serialize for Blocks {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.list.serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Rng;
    use crate::{BlockContent, Paragraph};

    fn block(id: u64) -> Block {
        Block {
            id: BlockId(id),
            content: BlockContent::Paragraph(Paragraph::new()),
        }
    }

    fn check(blocks: &Blocks) {
        for (index, block) in blocks.list.iter().enumerate() {
            assert_eq!(blocks.index_of(block.id), Some(index), "{}", block.id);
        }
        assert_eq!(blocks.group_of.len(), blocks.list.len());
        let count: usize = blocks.groups.iter().map(|group| group.ids.len()).sum();
        assert_eq!(count, blocks.list.len());
        for pair in blocks.groups.windows(2) {
            assert!(pair.iter().all(|group| !group.ids.is_empty()));
            assert!(pair.iter().all(|group| group.ids.len() < 2 * GROUP));
        }
    }

    #[test]
    fn ids_are_found_after_many_random_changes() {
        let mut rng = Rng::new(7);
        let mut blocks = Blocks::new((1..=1000).map(block).collect());
        let mut next = 1001;
        check(&blocks);
        for round in 0..4_000 {
            let len = blocks.list.len();
            if rng.chance(50) || len < 20 {
                let count = [1, 1, 1, 3, 280][rng.below(5)];
                let added = (next..next + count).map(block).collect();
                next += count;
                blocks.insert(rng.below(len + 1), added);
            } else {
                let start = rng.below(len);
                let count = [1, 1, 1, 5, 290][rng.below(5)];
                let end = (start + count).min(len);
                let expected = blocks.list[start..end].to_vec();
                assert_eq!(blocks.remove(start..end), expected);
                assert!(expected.iter().all(|block| !blocks.contains(block.id)));
            }
            if round % 100 == 0 {
                check(&blocks);
            }
            if let Some(found) = blocks.list.get(rng.below(blocks.list.len().max(1))) {
                let index = blocks.list.iter().position(|other| other.id == found.id);
                assert_eq!(blocks.index_of(found.id), index);
            }
        }
        check(&blocks);
        // Groups stay about as many as they need to be.
        assert!(blocks.groups.len() <= blocks.list.len() / 32 + 4);
        assert_eq!(blocks.index_of(BlockId(next)), None);
    }

    #[test]
    fn an_emptied_list_fills_again() {
        let mut blocks = Blocks::new((1..=500).map(block).collect());
        blocks.remove(0..500);
        check(&blocks);
        assert!(blocks.as_slice().is_empty());
        blocks.insert(0, vec![block(3)]);
        blocks.insert(1, vec![block(4)]);
        blocks.insert(0, vec![block(2)]);
        check(&blocks);
        assert_eq!(blocks.index_of(BlockId(4)), Some(2));
    }
}
