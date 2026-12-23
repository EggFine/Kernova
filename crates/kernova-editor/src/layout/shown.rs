//! A text as a [`View`] of its tracked changes shows it, to be laid out in
//! place of the text itself: without what was taken out, or else without
//! what was put in, and with paragraphs as one that the mark between them
//! is gone of. And where what is left of it is in the text.
//!
//! It says the same as [`Document::shown`](kernova_document::Document::shown),
//! and follows an edit without going through all of the text again.

use super::markup::is_tracked;
use kernova_document::{
    Block, BlockContent, BlockId, BlocksReplaced, CellRef, Changes, Paragraph, ParagraphFormat,
    Position, SectionId, Shown, View,
};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// A text as a view shows it.
#[derive(Clone, Debug)]
pub(super) struct ShownText {
    pub view: View,
    pub blocks: Vec<Block>,
    /// How many blocks of the text each of them is made of, by the same
    /// indices.
    sizes: Vec<usize>,
    /// What those with tracked changes are made of, by their ids.
    made: HashMap<BlockId, Rc<Made>>,
    /// Which block shown a block of the text is in, if it is one of another
    /// id.
    within: HashMap<BlockId, BlockId>,
}

/// A block as it shows, and what it is made of.
#[derive(Clone, Debug, PartialEq)]
struct One {
    block: Block,
    size: usize,
    /// None if it is a block of the text as it is.
    made: Option<Rc<Made>>,
}

/// What a block shown is made of.
#[derive(Debug, PartialEq)]
struct Made {
    /// In the order of the text.
    parts: Vec<PartOf>,
    /// Where something changed, in what is shown: nowhere wide where
    /// something is left out.
    changed: Vec<Range<usize>>,
}

/// A paragraph of the text in one that is shown.
#[derive(Debug, PartialEq)]
struct PartOf {
    block: BlockId,
    /// Where it starts in what is shown, and how much of it is there.
    start: usize,
    len: usize,
    /// Where that is in its own text. The paragraph in it is empty.
    places: Shown,
}

/// Whether a view leaves out the mark that ends a paragraph.
fn is_mark_gone(block: &Block, view: View) -> bool {
    let paragraph = block.as_paragraph();
    let mark = paragraph.and_then(|paragraph| match view {
        View::Final => paragraph.mark_deleted(),
        View::Original => paragraph.mark_inserted(),
    });
    mark.is_some()
}

fn cell_of(block: &Block) -> Option<CellRef> {
    block.as_paragraph()?.cell
}

/// Whether a paragraph goes on in the next block if the mark between them
/// goes: it does unless that is in another cell.
fn is_joinable(blocks: &[Block], index: usize) -> bool {
    match blocks.get(index..index + 2) {
        Some([first, second]) => {
            let are_paragraphs = [first, second].map(|block| block.as_paragraph().is_some());
            are_paragraphs == [true, true] && cell_of(first) == cell_of(second)
        }
        _ => false,
    }
}

/// Where the blocks that are one with that at `start` end.
fn end_of_one(blocks: &[Block], start: usize, view: View) -> usize {
    // Where paragraphs that go on in each other end, and whether the mark
    // of the last one is gone as well.
    let run = |mut at: usize| {
        while is_mark_gone(&blocks[at], view) {
            if !is_joinable(blocks, at) {
                return (at + 1, true);
            }
            at += 1;
        }
        (at + 1, false)
    };
    let (end, is_gone) = run(start);
    if is_gone || !is_joinable(blocks, end - 1) {
        return end;
    }
    // Nothing follows a last one whose mark is gone, so what is left of it
    // goes on the end of the one before.
    match run(end) {
        (end, true) => end,
        _ => end,
    }
}

/// A paragraph shown, while those before it are looked at.
struct Making {
    id: BlockId,
    paragraph: Paragraph,
    parts: Vec<PartOf>,
    /// Whether it goes on the end of the paragraph before, as its own mark
    /// is gone and nothing follows it.
    goes_before: bool,
}

/// The blocks `range`, which are one, as they show. If nothing is left of
/// them, only what they were.
fn make(blocks: &[Block], range: Range<usize>, view: View) -> Result<One, Vec<PartOf>> {
    let one = &blocks[range.clone()];
    if let [block] = one
        && !is_tracked(block)
    {
        return Ok(One {
            block: block.clone(),
            size: 1,
            made: None,
        });
    }
    let mut after: Option<Making> = None;
    // Those with nothing left of them that nothing follows.
    let mut gone: Vec<PartOf> = Vec::new();
    for (index, block) in range.clone().zip(one).rev() {
        let Some(paragraph) = block.as_paragraph() else {
            continue;
        };
        let mut places = paragraph.shown(view);
        let mut shown = std::mem::take(&mut places.paragraph);
        let len = shown.len();
        let part = PartOf {
            block: block.id,
            start: 0,
            len,
            places,
        };
        let is_gone = is_mark_gone(block, view);
        let Some(mut next) = after.take() else {
            // A cell keeps one paragraph, and a text one after its last
            // table.
            let is_needed = || match paragraph.cell {
                Some(_) => index == 0 || !is_joinable(blocks, index - 1),
                None => {
                    let before = index.checked_sub(1).map(|before| &blocks[before]);
                    range.end == blocks.len()
                        && before.is_none_or(|before| cell_of(before).is_some())
                }
            };
            if is_gone && len == 0 && !is_needed() {
                gone.insert(0, part);
                continue;
            }
            let mut parts = vec![part];
            parts.extend(gone.drain(..).map(|part| PartOf { start: len, ..part }));
            after = Some(Making {
                id: block.id,
                paragraph: shown,
                parts,
                goes_before: is_gone && len > 0,
            });
            continue;
        };
        if len == 0 && !next.goes_before {
            next.parts.insert(0, part);
            after = Some(next);
            continue;
        }
        if !next.goes_before {
            shown.section = next.paragraph.section;
            // It had the format of the next before it was cut from it.
            if view == View::Original {
                ParagraphFormat::of(&next.paragraph).put(&mut shown);
            }
        }
        for run in next.paragraph.runs {
            shown.push(run);
        }
        let mut parts = vec![part];
        parts.extend(next.parts.into_iter().map(|part| PartOf {
            start: len + part.start,
            ..part
        }));
        after = Some(Making {
            id: block.id,
            paragraph: shown,
            parts,
            goes_before: next.goes_before && is_gone,
        });
    }
    let Some(shown) = after else {
        return Err(gone);
    };
    let paragraph = |part: &PartOf| {
        let mut blocks = one.iter();
        blocks.find(|block| block.id == part.block)?.as_paragraph()
    };
    let changed = shown.parts.iter().filter_map(|part| {
        let changed = changed_in(paragraph(part)?).into_iter();
        let place = |offset| part.start + part.places.shown_offset(offset);
        Some(changed.map(move |changed| place(changed.start)..place(changed.end)))
    });
    Ok(One {
        block: Block {
            id: shown.id,
            content: BlockContent::Paragraph(shown.paragraph),
        },
        size: range.len(),
        made: Some(Rc::new(Made {
            changed: changed.flatten().collect(),
            parts: shown.parts,
        })),
    })
}

/// The blocks `range` as they show, which nothing before or after is one
/// with.
fn make_all(blocks: &[Block], range: Range<usize>, view: View) -> Vec<One> {
    let mut all: Vec<One> = Vec::new();
    let mut start = range.start;
    // What nothing is left of goes with what follows it.
    let mut before: Vec<PartOf> = Vec::new();
    while start < range.end {
        let end = end_of_one(blocks, start, view);
        match make(blocks, start..end, view) {
            Ok(mut one) => {
                if !before.is_empty() {
                    let gone = std::mem::take(&mut before);
                    one = with_gone_before(one, gone);
                }
                all.push(one);
            }
            Err(gone) => before.extend(gone),
        }
        start = end;
    }
    debug_assert!(before.is_empty(), "a text keeps a paragraph");
    all
}

/// A block shown, with paragraphs before it that nothing is left of.
fn with_gone_before(one: One, gone: Vec<PartOf>) -> One {
    let size = one.size + gone.len();
    let made = one.made.and_then(Rc::into_inner).unwrap_or_else(|| {
        let paragraph = one.block.as_paragraph();
        let mut places = paragraph.cloned().unwrap_or_default().shown(View::Final);
        places.paragraph = Paragraph::default();
        Made {
            parts: vec![PartOf {
                block: one.block.id,
                start: 0,
                len: paragraph.map_or(0, Paragraph::len),
                places,
            }],
            changed: Vec::new(),
        }
    });
    let mut parts = gone;
    parts.extend(made.parts);
    let mut changed = vec![0..0];
    changed.extend(made.changed);
    One {
        size,
        made: Some(Rc::new(Made { parts, changed })),
        ..one
    }
}

/// Where the tracked changes of a paragraph are in its text. One of the mark
/// that ends it is at the end.
pub(super) fn changed_in(paragraph: &Paragraph) -> Vec<Range<usize>> {
    if !paragraph.has_tracked() {
        return Vec::new();
    }
    let len = paragraph.len();
    if paragraph.formatted().is_some() {
        return std::iter::once(0..len).collect();
    }
    let mut changed: Vec<Range<usize>> = Vec::new();
    let mut start = 0;
    for run in &paragraph.runs {
        let end = start + run.text.len();
        if !run.props.tracked.is_empty() {
            match changed.last_mut() {
                Some(last) if last.end == start => last.end = end,
                _ => changed.push(start..end),
            }
        }
        start = end;
    }
    if paragraph.mark_inserted().is_some() || paragraph.mark_deleted().is_some() {
        changed.push(len..len);
    }
    changed
}

impl ShownText {
    /// `blocks`, all of a text, as a view shows them.
    pub fn new(blocks: &[Block], view: View) -> Self {
        let mut shown = ShownText {
            view,
            blocks: Vec::new(),
            sizes: Vec::new(),
            made: HashMap::new(),
            within: HashMap::new(),
        };
        shown.splice(0..0, make_all(blocks, 0..blocks.len(), view));
        shown
    }

    /// Follows a change that led to `blocks`, and says what it changed of
    /// what is shown.
    pub fn follow(&mut self, blocks: &[Block], changes: &Changes) -> Changes {
        let mut followed = changes.clone();
        followed.blocks.clear();
        let Some(changed) = Stretch::of(&changes.blocks) else {
            return followed;
        };
        let len: usize = self.sizes.iter().sum();
        if len + changed.new.len() != blocks.len() + changed.old.len() {
            debug_assert!(false, "changes that do not lead to the text");
            let removed = self.blocks.len();
            *self = ShownText::new(blocks, self.view);
            followed.blocks.push(BlocksReplaced {
                index: 0,
                removed,
                inserted: self.blocks.len(),
            });
            followed.sections = true;
            return followed;
        }
        // Whether a paragraph goes on in the next can depend on that one, so
        // that is seen again too, and those that were one with it.
        let (mut first, mut start) = (0, 0);
        while let Some(size) = self.sizes.get(first)
            && start + size < changed.old.start
        {
            start += size;
            first += 1;
        }
        for _ in 0..2 {
            if let Some(before) = first.checked_sub(1) {
                first = before;
                start -= self.sizes[before];
            }
        }
        let (mut last, mut end) = (first, start);
        while let Some(size) = self.sizes.get(last)
            && end <= changed.old.end
        {
            end += size;
            last += 1;
        }
        if let Some(size) = self.sizes.get(last) {
            end += size;
            last += 1;
        }
        let end = end + changed.new.len() - changed.old.len();
        let new = make_all(blocks, start..end, self.view);
        // A section can end where another did not, though none of the
        // document's changed.
        let ends = |blocks: &mut dyn Iterator<Item = &Block>| -> Vec<Option<SectionId>> {
            blocks.map(|block| block.as_paragraph()?.section).collect()
        };
        let old_ends = ends(&mut self.blocks[first..last].iter());
        let new_ends = ends(&mut new.iter().map(|one| &one.block));
        let have_any = old_ends.iter().chain(&new_ends).any(Option::is_some);
        followed.sections |= have_any && old_ends != new_ends;
        followed.blocks = self.replace(first..last, new);
        followed
    }

    /// Puts others in place of the blocks shown at `range`, and says which
    /// are not as they were.
    fn replace(&mut self, range: Range<usize>, new: Vec<One>) -> Vec<BlocksReplaced> {
        let old: Vec<One> = range
            .clone()
            .map(|index| {
                let block = self.blocks[index].clone();
                One {
                    size: self.sizes[index],
                    made: self.made.get(&block.id).cloned(),
                    block,
                }
            })
            .collect();
        let mut replaced = Vec::new();
        if old.len() == new.len() {
            for (at, (old, new)) in old.iter().zip(&new).enumerate() {
                if old != new {
                    replaced.push(BlocksReplaced {
                        index: range.start + at,
                        removed: 1,
                        inserted: 1,
                    });
                }
            }
        } else {
            let same = |(old, new): &(&One, &One)| old == new;
            let before = old.iter().zip(&new).take_while(same).count();
            let rest = (old[before..].iter().rev()).zip(new[before..].iter().rev());
            let after = rest.take_while(same).count();
            replaced.push(BlocksReplaced {
                index: range.start + before,
                removed: old.len() - before - after,
                inserted: new.len() - before - after,
            });
        }
        self.splice(range, new);
        replaced
    }

    fn splice(&mut self, range: Range<usize>, new: Vec<One>) {
        for block in &self.blocks[range.clone()] {
            let made = self.made.remove(&block.id);
            for part in made.iter().flat_map(|made| &made.parts) {
                self.within.remove(&part.block);
            }
        }
        for one in &new {
            let Some(made) = &one.made else { continue };
            let id = one.block.id;
            self.made.insert(id, made.clone());
            let others = made.parts.iter().filter(|part| part.block != id);
            self.within.extend(others.map(|part| (part.block, id)));
        }
        self.sizes
            .splice(range.clone(), new.iter().map(|one| one.size));
        self.blocks
            .splice(range, new.into_iter().map(|one| one.block));
    }

    /// Where a position in the text is in what is shown. One in text that is
    /// left out is where that was.
    pub fn to_shown(&self, pos: Position) -> Position {
        let block = self.within.get(&pos.block).copied().unwrap_or(pos.block);
        let made = self.made.get(&block);
        let part = made.and_then(|made| made.parts.iter().find(|part| part.block == pos.block));
        let offset = part.map_or(pos.offset, |part| {
            part.start + part.places.shown_offset(pos.offset)
        });
        Position::new(block, offset)
    }

    /// Where a position in what is shown is in the text: right after the
    /// character before it.
    pub fn from_shown(&self, pos: Position) -> Position {
        let Some(made) = self.made.get(&pos.block) else {
            return pos;
        };
        let mut parts = made.parts.iter();
        let part = match pos.offset {
            0 => parts.find(|part| part.len > 0).or(made.parts.last()),
            offset => parts.rfind(|part| part.start < offset),
        };
        part.map_or(pos, |part| {
            let offset = part.places.offset_of(pos.offset - part.start);
            Position::new(part.block, offset)
        })
    }

    /// Where something changed in a block shown.
    pub fn changed(&self, id: BlockId) -> &[Range<usize>] {
        self.made.get(&id).map_or(&[], |made| &made.changed)
    }

    /// What is not the same in two ways to show `blocks`, given how many of
    /// them each block shown is made of: only what has tracked changes.
    pub fn compare(blocks: &[Block], from: &[usize], to: &[usize]) -> Vec<BlocksReplaced> {
        let mut replaced = Vec::new();
        let (mut old, mut new) = (from.iter(), to.iter());
        let (mut index, mut start) = (0, 0);
        while let (Some(first), Some(second)) = (old.next(), new.next()) {
            let (mut removed, mut inserted) = (1, 1);
            let (mut old_end, mut new_end) = (start + first, start + second);
            while old_end != new_end {
                let (sizes, end, count) = match old_end < new_end {
                    true => (&mut old, &mut old_end, &mut removed),
                    false => (&mut new, &mut new_end, &mut inserted),
                };
                let Some(size) = sizes.next() else { break };
                *end += size;
                *count += 1;
            }
            if blocks[start..old_end].iter().any(is_tracked) {
                replaced.push(BlocksReplaced {
                    index,
                    removed,
                    inserted,
                });
            }
            index += inserted;
            start = old_end;
        }
        replaced
    }

    pub fn sizes(&self) -> &[usize] {
        &self.sizes
    }
}

/// The stretch of a text that changes are in, before and after them.
struct Stretch {
    old: Range<usize>,
    new: Range<usize>,
}

impl Stretch {
    fn of(changes: &[BlocksReplaced]) -> Option<Self> {
        let mut all: Option<Stretch> = None;
        for BlocksReplaced {
            index,
            removed,
            inserted,
        } in changes.iter().copied()
        {
            let end = index + removed;
            let stretch = all.get_or_insert(Stretch {
                old: index..index,
                new: index..index,
            });
            let start = stretch.new.start.min(index);
            let beyond = end.saturating_sub(stretch.new.end);
            stretch.old = start..stretch.old.end + beyond;
            stretch.new = start..stretch.new.end + beyond - removed + inserted;
        }
        all
    }
}
