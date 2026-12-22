//! Laying out a document, and laying it out again after a change: only the
//! paragraphs the change touched, and only the pages it can have moved
//! something on.

use super::pages::{Flow, FlowPoint, PageGeometry, PageStart};
use super::paragraph::Context;
use super::places::LineRef;
use super::table::TableLayout;
use super::{BlockLayout, CellPlace, DocumentLayout, ParagraphLayout, State};
use crate::fonts::FontBook;
use crate::numbering::{Counter, marker};
use gpui_kit::{WindowTextSystem, px};
use kernova_document::{
    BlockId, BlocksReplaced, Changes, Document, Paragraph, StyleId, Styles, TableId,
};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

/// How much an update laid out again; the rest was kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Relaid {
    pub paragraphs: usize,
    pub pages: usize,
}

impl DocumentLayout {
    /// Lays out a whole document.
    pub fn new(doc: &Document, fonts: &FontBook, text_system: &WindowTextSystem) -> Self {
        let mut layout = DocumentLayout {
            pages: Vec::new(),
            tops: Vec::new(),
            widest: px(0.),
            starts: Vec::new(),
            blocks: Vec::new(),
            index: HashMap::new(),
            tables: HashMap::new(),
            geometry: PageGeometry::new(doc.page()),
            styles: doc.styles().clone(),
        };
        let mut everything = Changes::default();
        everything.blocks.push(BlocksReplaced {
            index: 0,
            removed: 0,
            inserted: doc.blocks().len(),
        });
        layout.update(doc, fonts, text_system, &everything);
        layout
    }

    /// Makes this the layout of `doc`, given all that changed since it was
    /// laid out. The result is the same as laying out `doc` from nothing.
    pub fn update(
        &mut self,
        doc: &Document,
        fonts: &FontBook,
        text_system: &WindowTextSystem,
        changes: &Changes,
    ) -> Relaid {
        let mut update = Update {
            layout: self,
            doc,
            fonts,
            text_system,
            lists: !changes.lists.is_empty(),
            tables: changes.tables.clone(),
            renamed: false,
            end_moved: false,
        };
        for replaced in &changes.blocks {
            update.replace_blocks(*replaced);
        }
        if update.layout.blocks.len() != doc.blocks().len() {
            // The changes are not those since the last layout. Showing old
            // text would be worse than being slow.
            debug_assert!(false, "changes that do not lead to the document");
            log::error!("laying out everything: changes that do not lead to the document");
            *self = DocumentLayout::new(doc, fonts, text_system);
            return Relaid {
                paragraphs: self.blocks.len(),
                pages: self.pages.len(),
            };
        }
        if !changes.styles.is_empty() {
            update.restyle();
        }
        if changes.page {
            update.change_page();
        }
        update.take_in_blocks();
        if update.lists {
            update.number(changes);
        }
        let tables = update.lay_out_tables();
        let paragraphs = update.lay_out_paragraphs();
        update.measure_tables(tables, changes);
        let pages = update.fill_pages();
        if pages > 0 {
            update.stack_pages();
        }
        update.finish();
        Relaid { paragraphs, pages }
    }
}

/// A table being laid out again, and its blocks.
type TableUpdate = (TableId, TableLayout, Range<usize>);

struct Update<'a> {
    layout: &'a mut DocumentLayout,
    doc: &'a Document,
    fonts: &'a FontBook,
    text_system: &'a WindowTextSystem,
    /// Whether items came, went or changed, so that numbers may differ.
    lists: bool,
    /// Tables to lay out again.
    tables: BTreeSet<TableId>,
    /// Whether blocks came or went.
    renamed: bool,
    /// Whether the blocks at the document's end went.
    end_moved: bool,
}

impl Update<'_> {
    /// Puts blocks still to lay out in the place of others.
    fn replace_blocks(&mut self, replaced: BlocksReplaced) {
        let BlocksReplaced {
            index,
            removed,
            inserted,
        } = replaced;
        let blocks = &mut self.layout.blocks;
        let range = index.min(blocks.len())..(index + removed).min(blocks.len());
        for block in &blocks[range.clone()] {
            self.lists |= block.item.is_some();
            if let Some(cell) = block.cell {
                self.tables.insert(cell.table);
            }
        }
        if removed == inserted {
            for block in &mut blocks[range] {
                block.state = State::Stale;
            }
            return;
        }
        self.renamed = true;
        let empty = Rc::new(ParagraphLayout::default());
        blocks.splice(
            range,
            std::iter::repeat_with(|| BlockLayout {
                id: BlockId(0),
                paragraph: empty.clone(),
                item: None,
                cell: None,
                first_line: LineRef { page: 0, line: 0 },
                state: State::Stale,
            })
            .take(inserted),
        );
        if inserted == 0 {
            match blocks.get_mut(index) {
                Some(next) => next.state = next.state.max(State::Moved),
                None => self.end_moved = true,
            }
        }
        // A page that started or ended in what went is filled again, as what
        // is there now is marked.
        let after = index + removed;
        let moved = |block: usize| match block {
            block if block < index => block,
            block if block < after => index,
            block => block - removed + inserted,
        };
        for start in &mut self.layout.starts {
            start.from.block = moved(start.from.block);
            start.reach = moved(start.reach);
        }
    }

    fn paragraph(&self, index: usize) -> Option<&Paragraph> {
        self.doc.blocks()[index].as_paragraph()
    }

    /// Marks the paragraphs whose formatting a change of the styles changes.
    fn restyle(&mut self) {
        let old = std::mem::replace(&mut self.layout.styles, self.doc.styles().clone());
        let changed = changed_styles(&old, &self.layout.styles);
        if changed.is_empty() {
            return;
        }
        for (block, content) in self.layout.blocks.iter_mut().zip(self.doc.blocks()) {
            let uses = content.as_paragraph().is_some_and(|paragraph| {
                changed.contains(&paragraph.style)
                    || paragraph.runs.iter().any(|run| {
                        let style = run.props.style.as_ref();
                        style.is_some_and(|style| changed.contains(style))
                    })
            });
            if uses {
                block.state = State::Stale;
                if let Some(cell) = block.cell {
                    self.tables.insert(cell.table);
                }
            }
        }
    }

    /// Marks what a change of the paper or the margins changes.
    fn change_page(&mut self) {
        let new = PageGeometry::new(self.doc.page());
        let old = std::mem::replace(&mut self.layout.geometry, new);
        if old == new {
            return;
        }
        let same_width = old.content_width == new.content_width;
        let same_height = old.content_height == new.content_height;
        for block in &mut self.layout.blocks {
            // Pictures are made to fit the page's height too.
            let has_pictures = || {
                let mut lines = block.paragraph.lines.iter();
                lines.any(|line| !line.images.is_empty())
            };
            let refit = !same_width || (!same_height && has_pictures());
            let state = if refit { State::Stale } else { State::Moved };
            block.state = block.state.max(state);
        }
        self.tables.extend(self.layout.tables.keys());
    }

    /// Reads what the blocks to lay out are now.
    fn take_in_blocks(&mut self) {
        for (block, content) in self.layout.blocks.iter_mut().zip(self.doc.blocks()) {
            if block.state != State::Stale {
                debug_assert_eq!(block.id, content.id);
                continue;
            }
            self.renamed |= block.id != content.id;
            block.id = content.id;
            let paragraph = content.as_paragraph();
            self.lists |= paragraph.is_some_and(|p| p.list.is_some());
            if let Some(cell) = paragraph.and_then(|p| p.cell) {
                self.tables.insert(cell.table);
            }
        }
    }

    /// Counts the list items again, and marks those whose number changed.
    fn number(&mut self, changes: &Changes) {
        let mut counter = Counter::default();
        for (block, content) in self.layout.blocks.iter_mut().zip(self.doc.blocks()) {
            let list = match block.state {
                State::Stale => content
                    .as_paragraph()
                    .and_then(|paragraph| paragraph.list)
                    .filter(|list| self.doc.list(list.list).is_some()),
                _ => block.item.map(|item| item.list),
            };
            let item = list.map(|list| counter.next(list));
            let redefined = list.is_some_and(|list| changes.lists.contains(&list.list));
            if block.item != item || redefined {
                block.item = item;
                block.state = State::Stale;
                if let Some(cell) = block.cell {
                    self.tables.insert(cell.table);
                }
            }
        }
    }

    /// Where the blocks of the tables to lay out again are.
    fn table_blocks(&self) -> Vec<(TableId, Range<usize>)> {
        let mut found: Vec<(TableId, Range<usize>)> = Vec::new();
        if self.tables.is_empty() {
            return found;
        }
        for (index, block) in self.layout.blocks.iter().enumerate() {
            let table = match block.state {
                State::Stale => self.paragraph(index).and_then(|p| p.cell).map(|c| c.table),
                _ => block.cell.map(|cell| cell.table),
            };
            let Some(table) = table.filter(|table| self.tables.contains(table)) else {
                continue;
            };
            match found.last_mut() {
                Some((last, range)) if *last == table && range.end == index => range.end += 1,
                _ => found.push((table, index..index + 1)),
            }
        }
        found
    }

    /// Places the cells of the changed tables across the page, and marks the
    /// paragraphs in cells whose width or place changed.
    fn lay_out_tables(&mut self) -> Vec<TableUpdate> {
        let width = self.layout.geometry.content_width;
        let mut updates = Vec::new();
        for (id, range) in self.table_blocks() {
            let cells = self.doc.blocks()[range.clone()]
                .iter()
                .filter_map(|block| block.as_paragraph()?.cell);
            let table = self
                .doc
                .table(id)
                .and_then(|grid| TableLayout::new(grid, cells, width));
            let Some(table) = table else {
                // No such table: its paragraphs are laid out as any others.
                for block in &mut self.layout.blocks[range] {
                    if block.cell.take().is_some() {
                        block.state = State::Stale;
                    }
                }
                continue;
            };
            for (index, cell) in table.cells.iter().enumerate() {
                let (left, width) = cell.text_place();
                for offset in cell.blocks.clone() {
                    let block = &mut self.layout.blocks[range.start + offset];
                    let place = CellPlace {
                        table: id,
                        offset,
                        cell: index,
                        left,
                        width,
                    };
                    let same_place = block
                        .cell
                        .is_some_and(|old| (old.left, old.width) == (left, width));
                    if !same_place {
                        block.state = State::Stale;
                    }
                    block.cell = Some(place);
                }
            }
            updates.push((id, table, range));
        }
        updates
    }

    /// Lays out the marked paragraphs, and returns how many.
    fn lay_out_paragraphs(&mut self) -> usize {
        let geometry = self.layout.geometry;
        let context = Context {
            doc: self.doc,
            fonts: self.fonts,
            text_system: self.text_system,
            width: geometry.content_width,
            height: geometry.content_height,
        };
        let empty = Paragraph::default();
        let mut count = 0;
        for (block, content) in self.layout.blocks.iter_mut().zip(self.doc.blocks()) {
            if block.state != State::Stale {
                continue;
            }
            count += 1;
            let paragraph = content.as_paragraph().unwrap_or(&empty);
            let in_table = paragraph
                .cell
                .is_some_and(|cell| self.tables.contains(&cell.table));
            if !in_table {
                block.cell = None;
            }
            let marker = block.item.and_then(|item| {
                let list = self.doc.list(item.list.list)?;
                Some(marker(list, item))
            });
            let context = Context {
                width: block.cell.map_or(context.width, |cell| cell.width),
                ..context
            };
            let mut layout = context.layout_paragraph(paragraph, marker.as_deref());
            layout.shift(block.cell.map_or(px(0.), |cell| cell.left));
            block.paragraph = Rc::new(layout);
        }
        count
    }

    /// Works out the heights of the changed tables' rows, and marks what is
    /// to be placed again for it.
    fn measure_tables(&mut self, tables: Vec<TableUpdate>, changes: &Changes) {
        for (id, mut table, range) in tables {
            let blocks = &mut self.layout.blocks[range];
            table.measure(blocks, self.layout.geometry.content_height);
            let headings = table.cells_in(0..table.repeated).end;
            let heading_blocks = table.cells[..headings].last().map_or(0, |c| c.blocks.end);
            let old = self.layout.tables.get(&id);
            // The rest of a table is as it was if its grid is, and the rows
            // it repeats on later pages.
            let kept = !changes.tables.contains(&id)
                && old.is_some_and(|old| old.repeated == table.repeated)
                && blocks[..heading_blocks]
                    .iter()
                    .all(|block| block.state == State::Clean);
            if !kept {
                for block in blocks {
                    block.state = block.state.max(State::Moved);
                }
            }
            self.layout.tables.insert(id, Rc::new(table));
        }
    }

    /// Fills the pages from the first one the marked blocks are on, taking
    /// over the old pages that come out the same. Returns how many it
    /// filled.
    fn fill_pages(&mut self) -> usize {
        let layout = &mut *self.layout;
        // The marked blocks, in order; the document's end counts as one.
        let mut marked: Vec<usize> = layout
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, block)| block.state != State::Clean)
            .map(|(index, _)| index)
            .collect();
        if self.end_moved {
            marked.push(layout.blocks.len());
        }
        let Some(&first_marked) = marked.first() else {
            return 0;
        };
        // A page is as it was if nothing it looked at changed.
        let kept = |start: &PageStart| {
            let next = marked.partition_point(|&index| index < start.from.block);
            marked.get(next).is_none_or(|&index| index > start.reach)
        };
        let first = layout
            .starts
            .iter()
            .position(|start| start.reach >= first_marked)
            .unwrap_or(0);
        let old_starts = layout.starts.split_off(first);
        let old_pages = layout.pages.split_off(first);
        let mut next = Some(match old_starts.first() {
            Some(start) if first > 0 => start.from,
            _ => FlowPoint { block: 0, line: 0 },
        });
        let mut old = 0;
        let mut filled = 0;
        while let Some(from) = next {
            while old_starts.get(old).is_some_and(|start| start.from < from) {
                old += 1;
            }
            let same = match old_starts.get(old..) {
                Some(starts) if starts.first().is_some_and(|start| start.from == from) => {
                    starts.iter().take_while(|start| kept(start)).count()
                }
                _ => 0,
            };
            if same > 0 {
                let end = old + same;
                next = old_starts.get(end).map(|start| start.from);
                let (was, is) = (first + old, layout.pages.len());
                if was != is {
                    // Blocks that start on these pages; one that only goes
                    // on on the first of them started before.
                    let after = |at: FlowPoint| at.block + usize::from(at.line > 0);
                    let blocks = after(from)..next.map_or(layout.blocks.len(), after);
                    for block in &mut layout.blocks[blocks] {
                        block.first_line.page = block.first_line.page - was + is;
                    }
                }
                layout.starts.extend_from_slice(&old_starts[old..end]);
                layout.pages.extend_from_slice(&old_pages[old..end]);
                old = end;
                continue;
            }
            let flow = Flow {
                blocks: &layout.blocks,
                tables: &layout.tables,
                geometry: layout.geometry,
                regions: &[layout.geometry.body()],
            };
            let page = flow.page(from);
            for (block, line) in page.first_lines {
                layout.blocks[block].first_line = LineRef {
                    page: layout.pages.len(),
                    line,
                };
            }
            layout.starts.push(PageStart {
                from,
                reach: page.reach,
            });
            layout.pages.push(Rc::new(page.page));
            next = page.next;
            filled += 1;
        }
        filled
    }

    /// Works out where each page is below the others.
    fn stack_pages(&mut self) {
        let layout = &mut *self.layout;
        // Added up in f64, as f32 would drift over thousands of pages.
        let mut top = 0.0;
        layout.tops.clear();
        layout.widest = px(0.);
        for page in &layout.pages {
            layout.tops.push(px(top as f32));
            top += f64::from(f32::from(page.geometry.height));
            layout.widest = layout.widest.max(page.geometry.width);
        }
    }

    fn finish(self) {
        let layout = self.layout;
        for block in &mut layout.blocks {
            block.state = State::Clean;
        }
        if self.renamed {
            layout.index = layout
                .blocks
                .iter()
                .enumerate()
                .map(|(index, block)| (block.id, index))
                .collect();
        }
        if !self.tables.is_empty() {
            let present: BTreeSet<TableId> = layout
                .blocks
                .iter()
                .filter_map(|block| Some(block.cell?.table))
                .collect();
            layout.tables.retain(|id, _| present.contains(id));
        }
    }
}

/// The styles that come out differently in `new`, by themselves or by what
/// they are based on.
fn changed_styles(old: &Styles, new: &Styles) -> BTreeSet<StyleId> {
    let ids: BTreeSet<StyleId> = old
        .iter()
        .chain(new.iter())
        .map(|style| style.id.clone())
        .collect();
    ids.into_iter()
        .filter(|id| {
            old.resolve_paragraph(id) != new.resolve_paragraph(id)
                || old.resolve_character(id) != new.resolve_character(id)
        })
        .collect()
}
