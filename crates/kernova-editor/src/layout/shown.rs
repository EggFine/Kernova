//! A text as a [`View`] of its tracked changes shows it, to be laid out in
//! place of the text itself: without what was taken out, or else without
//! what was put in, and with paragraphs as one that the mark between them
//! is gone of. And where what is left of it is in the text.
//!
//! It says the same as [`Document::shown`](kernova_document::Document::shown),
//! and follows an edit without going through all of the text again.

use super::markup::{TrackedRows, is_tracked};
use kernova_document::{
    Block, BlockContent, BlockId, BlocksReplaced, CellRef, Changes, Document, LineSpacing,
    Paragraph, ParagraphFormat, ParagraphProps, Position, SectionId, Shown, TableDef, TableId,
    View,
};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

/// A text as a view shows it.
#[derive(Clone, Debug)]
pub(super) struct ShownText {
    pub view: View,
    pub blocks: Vec<Block>,
    units: Vec<Unit>,
    /// What those with tracked changes are made of, by their ids.
    made: HashMap<BlockId, Rc<Made>>,
    /// Which block shown a block of the text is in, if it is one of another
    /// id.
    within: HashMap<BlockId, BlockId>,
}

/// How many blocks are shown for how many of the text: one for one, or one
/// for paragraphs that are one, or those of a table for that with the rows
/// that are left out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Unit {
    pub shown: usize,
    pub text: usize,
}

impl Unit {
    /// A block of the text as it is.
    pub const BLOCK: Unit = Unit { shown: 1, text: 1 };
}

/// A block as it shows, and what it is made of.
#[derive(Clone, Debug, PartialEq)]
struct One {
    block: Block,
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
    /// Where that is in its own text. The paragraph in it is empty. None for
    /// one in a row that is left out.
    places: Option<Shown>,
    /// Where something changed in it, from the start of what is shown of it.
    changed: Vec<Range<usize>>,
}

impl PartOf {
    /// One in a row that is left out.
    fn left_out(block: BlockId) -> Self {
        PartOf {
            block,
            start: 0,
            len: 0,
            places: None,
            changed: std::iter::once(0..0).collect(),
        }
    }

    fn moved_by(self, len: usize) -> Self {
        PartOf {
            start: self.start + len,
            ..self
        }
    }
}

/// A table as a view shows it: without the rows that it leaves out.
pub(super) fn shown_table<'a>(table: &'a TableDef, view: Option<View>) -> Cow<'a, TableDef> {
    let gone = view.map_or_else(Vec::new, |view| {
        let gone = table.rows.iter().filter(|row| !row.is_shown(view));
        gone.map(|row| row.id).collect()
    });
    match gone.is_empty() {
        true => Cow::Borrowed(table),
        false => Cow::Owned(table.with_rows_removed(&gone)),
    }
}

fn cell_of(block: &Block) -> Option<CellRef> {
    block.as_paragraph()?.cell
}

fn table_of(block: &Block) -> Option<TableId> {
    Some(cell_of(block)?.table)
}

/// A block of a text that is not in a row that is left out.
struct Item<'a> {
    block: Cow<'a, Block>,
    /// The blocks right before it that are left out, or those of the cell
    /// that it stands in for.
    before: Vec<BlockId>,
    /// Those after it, if it is the last of its table.
    after: Vec<BlockId>,
    /// Whether it is in a row that was put in or taken out.
    in_tracked_row: bool,
    /// How many blocks it and the other items of its table stand for, if
    /// rows of that are left out. The first of them says it, and the others
    /// say none.
    of_table: Option<usize>,
}

/// Some of the blocks of a text to be made into what shows of them.
struct Items<'a> {
    /// With the one before and the one after them, if there are any.
    all: Vec<Item<'a>>,
    own: Range<usize>,
    view: View,
}

impl<'a> Items<'a> {
    /// The blocks `range` of a text. If they are of a table that rows are
    /// left out of, they are all of that.
    fn of(rows: &TrackedRows<'a>, blocks: &'a [Block], range: Range<usize>, view: View) -> Self {
        let is_shown = |block: &&Block| rows.row(block).is_none_or(|row| row.is_shown(view));
        let plain = |block: &'a Block| Item {
            block: Cow::Borrowed(block),
            before: Vec::new(),
            after: Vec::new(),
            in_tracked_row: rows.row(block).is_some(),
            of_table: None,
        };
        let mut all: Vec<Item<'a>> = Vec::new();
        all.extend(blocks[..range.start].iter().rfind(is_shown).map(plain));
        let first = all.len();
        // The blocks of tables that nothing shows of.
        let mut hidden: Vec<BlockId> = Vec::new();
        let mut at = range.start;
        while at < range.end {
            let table = table_of(&blocks[at]).filter(|table| rows.leaves_out(*table, view));
            let grid = table.and_then(|table| Some((table, rows.table(table)?)));
            let Some((table, grid)) = grid else {
                all.push(Item {
                    before: std::mem::take(&mut hidden),
                    ..plain(&blocks[at])
                });
                at += 1;
                continue;
            };
            let is_in = |block: &&Block| table_of(block) == Some(table);
            let count = blocks[at..].iter().take_while(is_in).count();
            let own = &blocks[at..at + count];
            let mut items = table_items(own, &shown_table(grid, Some(view)), grid, table, &plain);
            match items.first_mut() {
                Some(first) => {
                    first.of_table = Some(hidden.len() + count);
                    let own = std::mem::take(&mut first.before);
                    first.before = std::mem::take(&mut hidden);
                    first.before.extend(own);
                }
                None => hidden.extend(own.iter().map(|block| block.id)),
            }
            all.append(&mut items);
            at += count;
        }
        debug_assert!(hidden.is_empty(), "a text does not end with a table");
        let own = first..all.len();
        let after = blocks[at..].iter().find(is_shown);
        all.extend(after.map(plain));
        Items { all, own, view }
    }

    /// Whether the view leaves out the mark that ends a paragraph.
    fn is_mark_gone(&self, index: usize) -> bool {
        let paragraph = self.all[index].block.as_paragraph();
        let mark = paragraph.and_then(|paragraph| match self.view {
            View::Final => paragraph.mark_deleted(),
            View::Original => paragraph.mark_inserted(),
        });
        mark.is_some()
    }

    fn cell(&self, index: usize) -> Option<CellRef> {
        cell_of(&self.all[index].block)
    }

    /// Whether a paragraph goes on in the next block if the mark between
    /// them goes: it does unless that is in another cell.
    fn is_joinable(&self, index: usize) -> bool {
        match self.all.get(index..index + 2) {
            Some(both) => {
                let are_paragraphs = both.iter().all(|one| one.block.as_paragraph().is_some());
                are_paragraphs && self.cell(index) == self.cell(index + 1)
            }
            None => false,
        }
    }

    /// Where the paragraphs that go on in each other from `at` on end, and
    /// whether the mark of the last one is gone as well.
    fn end_of_run(&self, mut at: usize) -> (usize, bool) {
        while self.is_mark_gone(at) {
            if !self.is_joinable(at) {
                return (at + 1, true);
            }
            at += 1;
        }
        (at + 1, false)
    }

    /// Where the blocks that are one with that at `start` end.
    fn end_of_one(&self, start: usize) -> usize {
        let (end, is_gone) = self.end_of_run(start);
        if is_gone || !self.is_joinable(end - 1) {
            return end;
        }
        // Where nothing follows a last one whose mark is gone, and nothing
        // is left of it, it goes with the one before.
        let shows_nothing = |index: usize| {
            let paragraph = self.all[index].block.as_paragraph();
            paragraph.is_none_or(|paragraph| paragraph.shows_nothing(self.view))
        };
        match self.end_of_run(end) {
            (last, true) if (end..last).all(shows_nothing) => last,
            _ => end,
        }
    }

    /// The items `range`, which are one, as they show. If nothing is left of
    /// them, only what they were.
    fn make(&self, range: Range<usize>) -> Result<One, Vec<PartOf>> {
        if let [item] = &self.all[range.clone()]
            && item.before.is_empty()
            && item.after.is_empty()
            && !item.in_tracked_row
            && !is_tracked(&item.block)
        {
            return Ok(One {
                block: item.block.clone().into_owned(),
                made: None,
            });
        }
        // Whether one stays though nothing is left of it nor of those after
        // it: a cell keeps one, and a text one after its last table.
        let is_needed = |index: usize| match self.cell(index) {
            Some(_) => index == 0 || !self.is_joinable(index - 1),
            None => {
                let before = index.checked_sub(1).map(|before| self.cell(before));
                range.end == self.all.len() && before.is_none_or(|before| before.is_some())
            }
        };
        let mut after: Option<Making> = None;
        // Those with nothing left of them that nothing follows.
        let mut gone: Vec<PartOf> = Vec::new();
        for index in range.clone().rev() {
            let item = &self.all[index];
            let Some(paragraph) = item.block.as_paragraph() else {
                continue;
            };
            let mut places = paragraph.shown(self.view);
            let mut shown = std::mem::take(&mut places.paragraph);
            let len = shown.len();
            let mut parts: Vec<PartOf> = Vec::new();
            parts.extend(item.before.iter().copied().map(PartOf::left_out));
            // One that stands in for a cell has the id of one there.
            if !item.before.contains(&item.block.id) {
                let changed = changed_in(paragraph, item.in_tracked_row).into_iter();
                let place = |offset| places.shown_offset(offset);
                parts.push(PartOf {
                    block: item.block.id,
                    start: 0,
                    len,
                    changed: changed
                        .map(|changed| place(changed.start)..place(changed.end))
                        .collect(),
                    places: Some(places),
                });
            }
            let left_out = item.after.iter().copied().map(PartOf::left_out);
            parts.extend(left_out.map(|part| part.moved_by(len)));
            let is_gone = self.is_mark_gone(index);
            let Some(mut next) = after.take() else {
                if is_gone && len == 0 && !is_needed(index) {
                    parts.append(&mut gone);
                    gone = parts;
                    continue;
                }
                parts.extend(gone.drain(..).map(|part| part.moved_by(len)));
                after = Some(Making {
                    id: item.block.id,
                    paragraph: shown,
                    parts,
                });
                continue;
            };
            if len == 0 {
                parts.append(&mut next.parts);
                after = Some(Making { parts, ..next });
                continue;
            }
            shown.section = next.paragraph.section;
            // It had the format of the next before it was cut from it.
            if self.view == View::Original {
                ParagraphFormat::of(&next.paragraph).put(&mut shown);
            }
            for run in next.paragraph.runs {
                shown.push(run);
            }
            parts.extend(next.parts.into_iter().map(|part| part.moved_by(len)));
            after = Some(Making {
                id: item.block.id,
                paragraph: shown,
                parts,
            });
        }
        let Some(shown) = after else {
            return Err(gone);
        };
        Ok(One {
            block: Block {
                id: shown.id,
                content: BlockContent::Paragraph(shown.paragraph),
            },
            made: Some(Rc::new(Made::of(shown.parts))),
        })
    }

    /// All of them as they show.
    fn make_all(&self) -> (Vec<One>, Vec<Unit>) {
        let (mut all, mut units): (Vec<One>, Vec<Unit>) = (Vec::new(), Vec::new());
        let mut start = self.own.start;
        // What nothing is left of goes with what follows it.
        let (mut before, mut size): (Vec<PartOf>, usize) = (Vec::new(), 0);
        // The table that the last of them is of, if rows of it are left out.
        let mut table = None;
        while start < self.own.end {
            let end = self.end_of_one(start).min(self.own.end);
            let items = &self.all[start..end];
            let of_table = items.iter().find_map(|item| item.of_table);
            let is_in_last = table.is_some() && table == table_of(&items[0].block);
            size += match of_table {
                Some(size) => size,
                None if is_in_last => 0,
                None => items.iter().map(|item| 1 + item.before.len()).sum(),
            };
            if of_table.is_some() {
                table = table_of(&items[0].block);
            } else if !is_in_last {
                table = None;
            }
            match self.make(start..end) {
                Ok(one) => {
                    all.push(match before.is_empty() {
                        true => one,
                        false => one.after(std::mem::take(&mut before)),
                    });
                    match units.last_mut().filter(|_| is_in_last) {
                        Some(unit) => {
                            unit.shown += 1;
                            unit.text += std::mem::take(&mut size);
                        }
                        None => units.push(Unit {
                            shown: 1,
                            text: std::mem::take(&mut size),
                        }),
                    }
                }
                Err(gone) => before.extend(gone),
            }
            start = end;
        }
        debug_assert!(before.is_empty(), "a text keeps a paragraph");
        (all, units)
    }
}

/// The blocks of a table, `own`, that are in rows that show. Where the top
/// of a merged cell is not in one, the rest of it is an empty cell that
/// stands in for it, with the id of the first paragraph there.
fn table_items<'a>(
    own: &'a [Block],
    shown: &TableDef,
    grid: &TableDef,
    table: TableId,
    plain: &impl Fn(&'a Block) -> Item<'a>,
) -> Vec<Item<'a>> {
    let mut by_cell: HashMap<CellRef, Range<usize>> = HashMap::new();
    for (index, block) in own.iter().enumerate() {
        if let Some(cell) = cell_of(block) {
            by_cell.entry(cell).or_insert(index..index).end = index + 1;
        }
    }
    // The cells there are only because others are not, and those.
    let mut tops: HashMap<CellRef, Range<usize>> = HashMap::new();
    for cell in shown
        .cells(table)
        .filter(|cell| !by_cell.contains_key(cell))
    {
        let top = grid.anchor(cell).and_then(|top| by_cell.get(&top));
        tops.extend(top.map(|top| (cell, top.clone())));
    }
    let stood_in: HashSet<usize> = tops.values().cloned().flatten().collect();
    let left_out = |range: Range<usize>| -> Vec<BlockId> {
        let rest = range.filter(|index| !stood_in.contains(index));
        rest.map(|index| own[index].id).collect()
    };
    let mut items: Vec<Item<'a>> = Vec::new();
    let mut next = 0;
    for cell in shown.cells(table) {
        if let Some(top) = tops.get(&cell) {
            let paragraph = Paragraph {
                cell: Some(cell),
                props: ParagraphProps {
                    space_after: Some(0.0),
                    line_spacing: Some(LineSpacing::Multiple(1.0)),
                    ..ParagraphProps::default()
                },
                ..Paragraph::default()
            };
            items.push(Item {
                block: Cow::Owned(Block {
                    id: own[top.start].id,
                    content: BlockContent::Paragraph(paragraph),
                }),
                before: own[top.clone()].iter().map(|block| block.id).collect(),
                after: Vec::new(),
                in_tracked_row: false,
                of_table: None,
            });
            continue;
        }
        for index in by_cell.get(&cell).cloned().into_iter().flatten() {
            items.push(Item {
                before: left_out(next..index),
                ..plain(&own[index])
            });
            next = index + 1;
        }
    }
    if let Some(last) = items.last_mut() {
        last.after = left_out(next..own.len());
    }
    items
}

/// A paragraph shown, while those before it are looked at.
struct Making {
    id: BlockId,
    paragraph: Paragraph,
    parts: Vec<PartOf>,
}

impl Made {
    fn of(mut parts: Vec<PartOf>) -> Self {
        let changed = parts.iter_mut().flat_map(|part| {
            let start = part.start;
            let changed = std::mem::take(&mut part.changed).into_iter();
            changed.map(move |changed| start + changed.start..start + changed.end)
        });
        let changed = changed.collect();
        Made { parts, changed }
    }
}

impl One {
    /// The same after paragraphs that nothing is left of.
    fn after(self, gone: Vec<PartOf>) -> One {
        let made = self.made.and_then(Rc::into_inner).unwrap_or_else(|| {
            let paragraph = self.block.as_paragraph();
            let mut places = paragraph.cloned().unwrap_or_default().shown(View::Final);
            places.paragraph = Paragraph::default();
            Made {
                parts: vec![PartOf {
                    block: self.block.id,
                    start: 0,
                    len: paragraph.map_or(0, Paragraph::len),
                    places: Some(places),
                    changed: Vec::new(),
                }],
                changed: Vec::new(),
            }
        });
        let Made { mut parts, changed } = Made::of(gone);
        parts.extend(made.parts);
        let mut all_changed: Vec<Range<usize>> = std::iter::once(0..0).collect();
        all_changed.extend(changed);
        all_changed.extend(made.changed);
        One {
            made: Some(Rc::new(Made {
                parts,
                changed: all_changed,
            })),
            ..self
        }
    }
}

/// Where the tracked changes of a paragraph are in its text. In a row that
/// was put in or taken out, all of it is.
pub(super) fn changed_in(paragraph: &Paragraph, in_tracked_row: bool) -> Vec<Range<usize>> {
    if !in_tracked_row && !paragraph.has_tracked() {
        return Vec::new();
    }
    let len = paragraph.len();
    if in_tracked_row || paragraph.formatted().is_some() {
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
    /// `blocks`, all of a text of `doc`, as a view shows them.
    pub fn new(doc: &Document, blocks: &[Block], view: View) -> Self {
        let mut shown = ShownText {
            view,
            blocks: Vec::new(),
            units: Vec::new(),
            made: HashMap::new(),
            within: HashMap::new(),
        };
        let rows = TrackedRows::new(doc);
        let (all, units) = Items::of(&rows, blocks, 0..blocks.len(), view).make_all();
        shown.units = units;
        shown.splice(0..0, all);
        shown
    }

    /// Follows a change that led to `blocks`, and says what it changed of
    /// what is shown.
    pub fn follow(&mut self, doc: &Document, blocks: &[Block], changes: &Changes) -> Changes {
        let mut followed = changes.clone();
        followed.blocks.clear();
        let rows = TrackedRows::new(doc);
        let mut changed = Stretch::of(&changes.blocks);
        for table in &changes.tables {
            let is_in = |block: &Block| table_of(block) == Some(*table);
            if let Some(first) = blocks.iter().position(is_in) {
                let count = blocks[first..]
                    .iter()
                    .take_while(|block| is_in(block))
                    .count();
                Stretch::cover(&mut changed, first..first + count);
            }
        }
        let Some(changed) = changed else {
            return followed;
        };
        let len: usize = self.units.iter().map(|unit| unit.text).sum();
        if len + changed.new.len() != blocks.len() + changed.old.len() {
            debug_assert!(false, "changes that do not lead to the text");
            let removed = self.blocks.len();
            *self = ShownText::new(doc, blocks, self.view);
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
        let mut first = 0;
        let mut start = Unit::default();
        while let Some(unit) = self.units.get(first)
            && start.text + unit.text < changed.old.start
        {
            start.shown += unit.shown;
            start.text += unit.text;
            first += 1;
        }
        for _ in 0..2 {
            if let Some(before) = first.checked_sub(1) {
                first = before;
                start.shown -= self.units[before].shown;
                start.text -= self.units[before].text;
            }
        }
        let (mut last, mut end) = (first, start);
        let mut is_beyond = false;
        while let Some(unit) = self.units.get(last)
            && !is_beyond
        {
            is_beyond = end.text > changed.old.end;
            end.shown += unit.shown;
            end.text += unit.text;
            last += 1;
        }
        let text = start.text..end.text + changed.new.len() - changed.old.len();
        let (new, units) = Items::of(&rows, blocks, text, self.view).make_all();
        self.units.splice(first..last, units);
        // A section can end where another did not, though none of the
        // document's changed.
        let ends = |blocks: &mut dyn Iterator<Item = &Block>| -> Vec<Option<SectionId>> {
            blocks.map(|block| block.as_paragraph()?.section).collect()
        };
        let shown = start.shown..end.shown;
        let old_ends = ends(&mut self.blocks[shown.clone()].iter());
        let new_ends = ends(&mut new.iter().map(|one| &one.block));
        let have_any = old_ends.iter().chain(&new_ends).any(Option::is_some);
        followed.sections |= have_any && old_ends != new_ends;
        followed.blocks = self.replace(shown, new);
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
            let own = part.places.as_ref();
            part.start + own.map_or(0, |places| places.shown_offset(pos.offset))
        });
        Position::new(block, offset)
    }

    /// Where a position in what is shown is in the text: right after the
    /// character before it.
    pub fn in_text(&self, pos: Position) -> Position {
        let Some(made) = self.made.get(&pos.block) else {
            return pos;
        };
        let mut parts = made
            .parts
            .iter()
            .filter_map(|part| Some((part, part.places.as_ref()?)));
        let part = match pos.offset {
            0 => {
                let last = parts.clone().next_back();
                parts.find(|(part, _)| part.len > 0).or(last)
            }
            offset => parts.rfind(|(part, _)| part.start < offset),
        };
        part.map_or(pos, |(part, places)| {
            let offset = places.offset_of(pos.offset - part.start);
            Position::new(part.block, offset)
        })
    }

    /// Where something changed in a block shown.
    pub fn changed(&self, id: BlockId) -> &[Range<usize>] {
        self.made.get(&id).map_or(&[], |made| &made.changed)
    }

    /// What is not the same in two ways to show `blocks`, given how many of
    /// them are shown as how many: only what has tracked changes.
    pub fn compare(
        rows: &TrackedRows<'_>,
        blocks: &[Block],
        from: &[Unit],
        to: &[Unit],
    ) -> Vec<BlocksReplaced> {
        let is_changed = |block: &Block| {
            is_tracked(block) || table_of(block).is_some_and(|table| rows.has_any(table))
        };
        let mut replaced = Vec::new();
        let (mut old, mut new) = (from.iter(), to.iter());
        let (mut index, mut start) = (0, 0);
        while let (Some(first), Some(second)) = (old.next(), new.next()) {
            let (mut first, mut second) = (*first, *second);
            while first.text != second.text {
                let (units, sum) = match first.text < second.text {
                    true => (&mut old, &mut first),
                    false => (&mut new, &mut second),
                };
                let Some(unit) = units.next() else { break };
                sum.text += unit.text;
                sum.shown += unit.shown;
            }
            if blocks[start..start + first.text].iter().any(is_changed) {
                replaced.push(BlocksReplaced {
                    index,
                    removed: first.shown,
                    inserted: second.shown,
                });
            }
            index += second.shown;
            start += first.text;
        }
        replaced
    }

    pub fn units(&self) -> &[Unit] {
        &self.units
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

    /// Makes sure that what is now at `range` is in it.
    fn cover(all: &mut Option<Stretch>, range: Range<usize>) {
        let stretch = all.get_or_insert(Stretch {
            old: range.start..range.start,
            new: range.start..range.start,
        });
        let start = stretch.new.start.min(range.start);
        let beyond = range.end.saturating_sub(stretch.new.end);
        stretch.old = start..stretch.old.end + beyond;
        stretch.new = start..stretch.new.end + beyond;
    }
}
