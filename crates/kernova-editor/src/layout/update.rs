//! Laying out a document, and laying it out again after a change: only the
//! paragraphs the change touched, and only the pages it can have moved
//! something on.

use super::fields::FieldValues;
use super::floating::{self, Drawings, Spans};
use super::markup::{AuthorColors, Look, TrackedRows, is_tracked};
use super::pages::{Flow, FlowPoint, PageGeometry, PageStart};
use super::paragraph::Context;
use super::places::LineRef;
use super::sections::{Edges, PAGE_KINDS, SectionLayout, Sheet};
use super::shown::{ShownText, Unit, changed_in, shown_table};
use super::stories::Stories;
use super::table::TableLayout;
use super::{BlockLayout, CellPlace, DocumentLayout, ParagraphLayout, State};
use crate::breaking::LineEnd;
use crate::fonts::FontBook;
use crate::numbering::{Counter, marker};
use gpui_kit::{Size, WindowTextSystem, px};
use kernova_document::{
    Block, BlockId, BlocksReplaced, Changes, Document, PageEdge, PageKind, Paragraph, SectionId,
    SectionSpan, StoryId, StyleId, Styles, TableId,
};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

/// How many times pages are filled again because a page number in the text
/// changed, which can move the text and so the number.
const FIELD_ROUNDS: usize = 4;

/// How much an update laid out again; the rest was kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Relaid {
    pub paragraphs: usize,
    pub pages: usize,
}

/// What layouts are made from.
#[derive(Clone, Copy)]
pub(super) struct Source<'a> {
    pub doc: &'a Document,
    pub fonts: &'a FontBook,
    pub text_system: &'a WindowTextSystem,
    pub look: &'a Look,
}

impl DocumentLayout {
    /// Lays out a whole document, with everything there is to show of its
    /// tracked changes.
    pub fn new(doc: &Document, fonts: &FontBook, text_system: &WindowTextSystem) -> Self {
        DocumentLayout::with_look(doc, Look::of(doc, Default::default()), fonts, text_system)
    }

    /// Lays out a whole document to look as `look` says.
    pub fn with_look(
        doc: &Document,
        look: Look,
        fonts: &FontBook,
        text_system: &WindowTextSystem,
    ) -> Self {
        let mut layout = DocumentLayout::empty(doc, look.clone());
        let source = Source {
            doc,
            fonts,
            text_system,
            look: &look,
        };
        let shown = (look.markup.view()).map(|view| ShownText::new(doc, doc.blocks(), view));
        let len = shown.as_ref().map_or(doc.blocks(), |shown| &shown.blocks);
        let changes = all_new(len.len());
        layout.follow(source, shown, &changes);
        layout
    }

    fn empty(doc: &Document, look: Look) -> Self {
        DocumentLayout {
            look,
            shown: None,
            pages: Vec::new(),
            tops: Vec::new(),
            widest: px(0.),
            uniform_paper: true,
            starts: Vec::new(),
            sheets: Vec::new(),
            blocks: Vec::new(),
            index: HashMap::new(),
            tables: HashMap::new(),
            sections: Vec::new(),
            different_even: false,
            stories: Stories::default(),
            styles: doc.styles().clone(),
        }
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
        self.stories.forget(changes);
        let look = self.look.clone();
        let source = Source {
            doc,
            fonts,
            text_system,
            look: &look,
        };
        let mut shown = self.shown.take();
        let followed = (shown.as_mut()).map(|shown| shown.follow(doc, doc.blocks(), changes));
        self.follow(source, shown, followed.as_ref().unwrap_or(changes))
    }

    /// How it looks.
    pub fn look(&self) -> &Look {
        &self.look
    }

    /// Takes in who is new in the document, before an update that lays out
    /// what they wrote. Nobody else's colour changes by it.
    pub fn meet(&mut self, authors: &AuthorColors) {
        if self.look.authors.is_within(authors) {
            self.look.authors = authors.clone();
        }
    }

    /// Makes this, the layout of `doc` as it is, look some other way.
    pub fn set_look(
        &mut self,
        doc: &Document,
        look: Look,
        fonts: &FontBook,
        text_system: &WindowTextSystem,
    ) -> Relaid {
        let old = std::mem::replace(&mut self.look, look.clone());
        let mut changes = Changes::default();
        let mut shown = self.shown.take();
        let view = look.markup.view();
        let rows = TrackedRows::new(doc);
        if view != old.markup.view() {
            let other = view.map(|view| ShownText::new(doc, doc.blocks(), view));
            let whole = vec![Unit::BLOCK; doc.blocks().len()];
            let units = |shown: &Option<ShownText>| -> Vec<Unit> {
                let units = shown.as_ref().map(|shown| shown.units().to_vec());
                units.unwrap_or_else(|| whole.clone())
            };
            let (from, to) = (units(&shown), units(&other));
            changes.blocks = ShownText::compare(&rows, doc.blocks(), &from, &to);
            changes.tables = rows.tables().collect();
            // One can end where text is left out.
            changes.sections = !doc.sections().is_empty();
            shown = other;
        } else if view.is_none() && old != look {
            let has_new_colors = !old.authors.is_within(&look.authors);
            let looks_other = |block: &Block| {
                let is_tracked = || is_tracked(block) || rows.row(block).is_some();
                has_new_colors && is_tracked() || look.moves.tell_apart(&old.moves, block)
            };
            let blocks = doc.blocks().iter().enumerate();
            let changed = blocks.filter(|(_, block)| looks_other(block));
            changes.blocks = changed
                .map(|(index, _)| BlocksReplaced {
                    index,
                    removed: 1,
                    inserted: 1,
                })
                .collect();
        } else {
            self.shown = shown;
            return Relaid::default();
        }
        self.stories = Stories::default();
        let source = Source {
            doc,
            fonts,
            text_system,
            look: &look,
        };
        self.follow(source, shown, &changes)
    }

    /// Follows changes to what is laid out: the document's body or, if
    /// `shown`, that.
    fn follow(
        &mut self,
        source: Source<'_>,
        shown: Option<ShownText>,
        changes: &Changes,
    ) -> Relaid {
        let Source {
            doc,
            fonts,
            text_system,
            look,
        } = source;
        let blocks = shown.as_ref().map_or(doc.blocks(), |shown| &shown.blocks);
        let mut update = Update::new(self, source, blocks, changes);
        update.shown = shown.as_ref();
        for replaced in &changes.blocks {
            update.replace_blocks(*replaced);
        }
        if update.layout.blocks.len() != blocks.len() {
            // The changes are not those since the last layout. Showing old
            // text would be worse than being slow.
            debug_assert!(false, "changes that do not lead to the document");
            log::error!("laying out everything: changes that do not lead to the document");
            *self = DocumentLayout::with_look(doc, look.clone(), fonts, text_system);
            return Relaid {
                paragraphs: self.blocks.len(),
                pages: self.pages.len(),
            };
        }
        if !changes.styles.is_empty() {
            update.restyle();
        }
        let sections = update.sections();
        update.change_sections(sections, changes);
        let relaid = update.lay_out(changes);
        self.shown = shown;
        relaid
    }
}

impl Source<'_> {
    /// Lays out a text beside the body, such as a header, for a page.
    pub fn story(
        self,
        blocks: &[Block],
        page: &PageGeometry,
        values: FieldValues,
        edge: Option<PageEdge>,
    ) -> DocumentLayout {
        let mut layout = DocumentLayout::empty(self.doc, self.look.clone());
        let view = self.look.markup.view();
        let shown = view.map(|view| ShownText::new(self.doc, blocks, view));
        let blocks = shown.as_ref().map_or(blocks, |shown| &shown.blocks);
        let changes = all_new(blocks.len());
        let mut update = Update::new(&mut layout, self, blocks, &changes);
        update.shown = shown.as_ref();
        update.story = Some(values);
        update.story_frame = edge.map(|edge| (*page, edge));
        for replaced in &changes.blocks {
            update.replace_blocks(*replaced);
        }
        let mut section = SectionLayout::endless(0..blocks.len(), page.content_width);
        section.geometry.content_height = page.content_height;
        update.change_sections(vec![section], &changes);
        update.lay_out(&changes);
        layout.shown = shown;
        layout
    }
}

/// The changes that make a text of nothing, of so many blocks.
fn all_new(blocks: usize) -> Changes {
    let mut everything = Changes::default();
    everything.blocks.push(BlocksReplaced {
        index: 0,
        removed: 0,
        inserted: blocks,
    });
    everything
}

/// A table being laid out again, and its blocks.
type TableUpdate = (TableId, TableLayout, Range<usize>);

struct Update<'a> {
    floating: Drawings,
    wraps: HashMap<BlockId, Spans>,
    reflow: bool,
    layout: &'a mut DocumentLayout,
    source: Source<'a>,
    doc: &'a Document,
    /// The text: the document's own or a story's, or what shows of it.
    blocks: &'a [Block],
    /// Set if they are what shows of it.
    shown: Option<&'a ShownText>,
    /// For a story, what its fields show. Those of the body show what the
    /// page they are on says.
    story: Option<FieldValues>,
    story_frame: Option<(PageGeometry, PageEdge)>,
    /// Whether items came, went or changed, so that numbers may differ.
    lists: bool,
    /// Tables to lay out again.
    tables: BTreeSet<TableId>,
    /// Whether blocks came or went.
    renamed: bool,
    /// Whether the blocks at the document's end went.
    end_moved: bool,
    /// Whether pages from the first on can be others than they were though
    /// their text is as it was.
    renumbered: bool,
}

impl<'a> Update<'a> {
    fn new(
        layout: &'a mut DocumentLayout,
        source: Source<'a>,
        blocks: &'a [Block],
        changes: &Changes,
    ) -> Self {
        Update {
            floating: Drawings::default(),
            wraps: HashMap::new(),
            reflow: false,
            layout,
            source,
            doc: source.doc,
            blocks,
            shown: None,
            story: None,
            story_frame: None,
            lists: !changes.lists.is_empty(),
            tables: changes.tables.clone(),
            renamed: false,
            end_moved: false,
            renumbered: false,
        }
    }

    /// Lays out what is marked, places it, and says how much it was.
    fn lay_out(mut self, changes: &Changes) -> Relaid {
        self.take_in_blocks();
        self.show_rows(&changes.tables);
        if self.lists {
            self.number(changes);
        }
        let mut relaid = Relaid::default();
        for round in 0..=FIELD_ROUNDS {
            // Start with the natural positions. A moved or deleted picture
            // can affect an earlier paragraph, even on another column.
            self.reflow = self
                .layout
                .pages
                .iter()
                .any(|page| !page.floating.is_empty());
            if self.reflow {
                self.floating.clear();
                self.wraps.clear();
                for block in &mut self.layout.blocks {
                    if block.paragraph.wrapped {
                        block.state = State::Stale;
                        if let Some(cell) = block.cell {
                            self.tables.insert(cell.table);
                        }
                    }
                }
            }
            let tables = self.lay_out_tables();
            relaid.paragraphs += self.lay_out_paragraphs();
            self.measure_tables(tables, changes);
            relaid.pages += self.fill_pages();
            for block in &mut self.layout.blocks {
                block.state = State::Clean;
            }
            self.tables.clear();
            self.end_moved = false;
            self.renumbered = false;
            if self
                .layout
                .blocks
                .iter()
                .any(|b| !b.paragraph.anchors.is_empty())
            {
                self.wrap_pictures(&mut relaid);
            }
            if self.story.is_some() || round == FIELD_ROUNDS || !self.renew_fields() {
                break;
            }
        }
        if relaid.pages > 0 {
            self.stack_pages();
        }
        self.finish();
        relaid
    }

    fn wrap_pictures(&mut self, relaid: &mut Relaid) {
        self.floating = floating::drawings(&self.layout.pages, self.doc, self.story_frame);
        self.reflow = true;
        // A shorter line may move the next one to a different column or
        // create more lines inside the band. Bound feedback from keep rules
        // and unusually tall inline objects. Only reshape changed spans.
        for _ in 0..12 {
            relaid.pages += self.fill_pages();
            floating::follow_cells(&mut self.layout.pages, &self.floating);
            let next = floating::spans(&self.layout.pages);
            if next == self.wraps {
                return;
            }
            for block in &mut self.layout.blocks {
                if next.get(&block.id) != self.wraps.get(&block.id) {
                    block.state = State::Stale;
                    if let Some(cell) = block.cell {
                        self.tables.insert(cell.table);
                    }
                }
            }
            self.wraps = next;
            let tables = self.lay_out_tables();
            relaid.paragraphs += self.lay_out_paragraphs();
            self.measure_tables(tables, &Changes::default());
            self.tables.clear();
            for block in &mut self.layout.blocks {
                block.state = State::Clean;
            }
        }
        relaid.pages += self.fill_pages();
        floating::follow_cells(&mut self.layout.pages, &self.floating);
    }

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
                room: Size::default(),
                fields: Vec::new(),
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
        self.blocks[index].as_paragraph()
    }

    /// Marks the paragraphs whose formatting a change of the styles changes.
    fn restyle(&mut self) {
        let old = std::mem::replace(&mut self.layout.styles, self.doc.styles().clone());
        let changed = changed_styles(&old, &self.layout.styles);
        if changed.is_empty() {
            return;
        }
        for (block, content) in self.layout.blocks.iter_mut().zip(self.blocks) {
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

    /// The document's sections, with the headers and footers they show.
    fn sections(&self) -> Vec<SectionLayout> {
        let doc = self.doc;
        let spans = self.section_spans();
        let sections = spans.iter().enumerate().filter_map(|(index, span)| {
            let section = doc.section(span.id)?;
            let geometry = PageGeometry::new(&section.page);
            let mut layout = SectionLayout::new(span.blocks.clone(), geometry);
            if let Some(columns) = section.columns
                && let Some(width) = columns.width(&section.page)
            {
                layout.columns = (0..columns.count)
                    .map(|i| {
                        let left = super::pt(f32::from(i) * (width + columns.gap));
                        left..left + super::pt(width)
                    })
                    .collect();
            }
            layout.start = section.start;
            layout.first_page_number = section.first_page_number;
            layout.number_format = section.page_number_format;
            layout.different_first_page = section.different_first_page;
            for kind in PAGE_KINDS {
                let shown = match kind {
                    PageKind::Usual => true,
                    PageKind::First => section.different_first_page,
                    PageKind::Even => doc.settings().different_even_pages,
                };
                if !shown {
                    continue;
                }
                let story = |edge| doc.page_story(&spans, index, edge, kind);
                let height = |story: Option<StoryId>, edge| {
                    story.map_or(px(0.), |story| {
                        self.layout
                            .story_height(story, edge, &geometry, self.source)
                    })
                };
                let edges = Edges {
                    header: story(PageEdge::Header),
                    footer: story(PageEdge::Footer),
                };
                let (header, footer) = (
                    height(edges.header, PageEdge::Header),
                    height(edges.footer, PageEdge::Footer),
                );
                layout.set_edges(kind, edges, header, footer);
            }
            Some(layout)
        });
        sections.collect()
    }

    fn section_spans(&self) -> Vec<SectionSpan> {
        if self.shown.is_none() {
            return self.doc.section_spans();
        }
        let mut spans = Vec::new();
        let mut start = 0;
        let mut end = |id: SectionId, end: usize| {
            let blocks = std::mem::replace(&mut start, end)..end;
            spans.push(SectionSpan { id, blocks });
        };
        for (index, block) in self.blocks.iter().enumerate() {
            let id = block.as_paragraph().and_then(|paragraph| paragraph.section);
            if let Some(id) = id.filter(|id| self.doc.sections().contains_key(id)) {
                end(id, index + 1);
            }
        }
        end(SectionId::LAST, self.blocks.len());
        spans
    }

    /// Takes over the sections of the text, and marks what is to be laid out
    /// or placed again for them.
    fn change_sections(&mut self, sections: Vec<SectionLayout>, changes: &Changes) {
        let different_even = self.doc.settings().different_even_pages;
        let layout = &mut *self.layout;
        let old = std::mem::replace(&mut layout.sections, sections);
        let same = !changes.sections
            && layout.different_even == different_even
            && old.len() == layout.sections.len()
            && (old.iter().zip(&layout.sections)).all(|(old, new)| old.is_like(new));
        layout.different_even = different_even;
        if same && !self.renamed {
            return;
        }
        let mut sections = layout.sections.iter().peekable();
        for (index, block) in layout.blocks.iter_mut().enumerate() {
            while sections
                .next_if(|section| section.blocks.end <= index)
                .is_some()
            {}
            let Some(section) = sections.peek() else {
                break;
            };
            if !same && index == section.blocks.start {
                block.state = block.state.max(State::Moved);
            }
            let room = section.room();
            let old = std::mem::replace(&mut block.room, room);
            if old == room {
                continue;
            }
            // Pictures are made to fit the page's height too.
            let has_pictures = || {
                let mut lines = block.paragraph.lines.iter();
                lines.any(|line| !line.images.is_empty())
            };
            if old.width != room.width || has_pictures() {
                block.state = State::Stale;
            }
            if let Some(cell) = block.cell {
                self.tables.insert(cell.table);
            }
        }
        self.renumbered = !same;
    }

    /// Reads what the blocks to lay out are now.
    fn take_in_blocks(&mut self) {
        for (block, content) in self.layout.blocks.iter_mut().zip(self.blocks) {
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

    /// Marks the text of tables that rows may have been put in or taken out
    /// of, which shows on the text there.
    fn show_rows(&mut self, tables: &BTreeSet<TableId>) {
        if self.shown.is_some() || tables.is_empty() {
            return;
        }
        let rows = TrackedRows::new(self.doc);
        let has_tint = |id: &TableId| {
            let old = self.layout.tables.get(id);
            old.is_some_and(|old| old.rows.iter().any(|row| row.tint.is_some()))
        };
        let is_tracked = |id: &&TableId| rows.has_any(**id) || has_tint(id);
        let tables: BTreeSet<TableId> = tables.iter().filter(is_tracked).copied().collect();
        for (block, content) in self.layout.blocks.iter_mut().zip(self.blocks) {
            let cell = content.as_paragraph().and_then(|paragraph| paragraph.cell);
            if cell.is_some_and(|cell| tables.contains(&cell.table)) {
                block.state = State::Stale;
            }
        }
    }

    /// Counts the list items again, and marks those whose number changed.
    fn number(&mut self, changes: &Changes) {
        let mut counter = Counter::default();
        for (block, content) in self.layout.blocks.iter_mut().zip(self.blocks) {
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
        let mut updates = Vec::new();
        for (id, range) in self.table_blocks() {
            let width = self.layout.blocks[range.start].room.width;
            let cells = self.blocks[range.clone()].iter().filter_map(|block| {
                let p = block.as_paragraph()?;
                Some((p.cell?, !p.is_empty()))
            });
            let table = self.doc.table(id).and_then(|grid| {
                let view = self.shown.map(|shown| shown.view);
                let mut table = TableLayout::new(&shown_table(grid, view), cells, width)?;
                if view.is_none() {
                    table.tint(grid);
                }
                Some(table)
            });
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
                let (left, width) = cell.text_place(table.borders);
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
        let empty = Paragraph::default();
        let shown = self.shown;
        let rows = TrackedRows::new(self.doc);
        let mut count = 0;
        for (block, content) in self.layout.blocks.iter_mut().zip(self.blocks) {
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
            let row = rows.row(content);
            let context = Context {
                doc: self.doc,
                fonts: self.source.fonts,
                text_system: self.source.text_system,
                look: self.source.look,
                row: row.filter(|_| shown.is_none()),
                width: block.cell.map_or(block.room.width, |cell| cell.width),
                height: block.room.height,
            };
            if self.story.is_some() || block.fields.len() != paragraph.fields().count() {
                let values = self.story.unwrap_or(FieldValues::SAMPLE);
                block.fields = values.texts(paragraph);
            }
            let mut layout = context.layout_paragraph(
                paragraph,
                marker.as_deref(),
                &block.fields,
                self.wraps.get(&block.id),
                self.story.is_none() || self.story_frame.is_some(),
            );
            let mark_changed = |changed: &[Range<usize>], layout: &mut ParagraphLayout| {
                changed
                    .iter()
                    .for_each(|changed| layout.mark_changed(changed));
            };
            match shown {
                Some(shown) => mark_changed(shown.changed(content.id), &mut layout),
                None => mark_changed(&changed_in(paragraph, row.is_some()), &mut layout),
            }
            layout.shift(block.cell.map_or(px(0.), |cell| cell.left));
            if self.story.is_some() {
                keep_on_one_page(&mut layout);
            }
            block.paragraph = Rc::new(layout);
        }
        count
    }

    /// Works out the heights of the changed tables' rows, and marks what is
    /// to be placed again for it.
    fn measure_tables(&mut self, tables: Vec<TableUpdate>, changes: &Changes) {
        for (id, mut table, range) in tables {
            let blocks = &mut self.layout.blocks[range];
            let room = blocks.first().map_or(px(0.), |block| block.room.height);
            table.measure(blocks, room);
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
        if marked.is_empty() && !self.renumbered && !self.reflow {
            return 0;
        }
        // A page is as it was if nothing it looked at changed.
        let kept = |start: &PageStart| {
            let next = marked.partition_point(|&index| index < start.from.block);
            marked.get(next).is_none_or(|&index| index > start.reach)
        };
        let first = match marked.first() {
            Some(&marked) if !self.renumbered && !self.reflow => {
                let mut starts = layout.starts.iter();
                starts.position(|start| start.reach >= marked).unwrap_or(0)
            }
            _ => 0,
        };
        let old_starts = layout.starts.split_off(first);
        let old_pages = layout.pages.split_off(first);
        layout.sheets.truncate(first);
        let mut next = Some(match old_starts.first() {
            Some(start) if first > 0 => start.from,
            _ => FlowPoint { block: 0, line: 0 },
        });
        let mut old = 0;
        let mut filled = 0;
        while let Some(from) = next {
            let page = layout.pages.len();
            let before = layout.sheets.last().copied();
            let sheet = Sheet::at(&layout.sections, layout.different_even, from, before);
            let frame = layout.sections[sheet.section].frame(sheet.kind);
            layout.sheets.push(sheet);
            while old_starts.get(old).is_some_and(|start| start.from < from) {
                old += 1;
            }
            let flow = Flow {
                floating: self.floating.get(&page).map_or(&[], |v| v.as_slice()),
                blocks: &layout.blocks,
                tables: &layout.tables,
                sections: &layout.sections,
            };
            let keeps_space = flow.keeps_space(from, sheet);
            let same = |start: &&PageStart| {
                !self.reflow
                    && (start.from, start.keeps_space) == (from, keeps_space)
                    && kept(start)
                    && start.frame == frame
            };
            if let Some(start) = old_starts.get(old).filter(same) {
                next = old_starts.get(old + 1).map(|start| start.from);
                let was = first + old;
                if was != page {
                    // Blocks that start on this page; one that only goes on
                    // on it started before.
                    let after = |at: FlowPoint| at.block + usize::from(at.line > 0);
                    let blocks = after(from)..next.map_or(layout.blocks.len(), after);
                    for block in &mut layout.blocks[blocks] {
                        block.first_line.page = page;
                    }
                }
                layout.starts.push(start.clone());
                layout.pages.push(old_pages[old].clone());
                old += 1;
                continue;
            }
            let mut new = flow.page(from, sheet);
            if self.story.is_none() {
                let section = &layout.sections[sheet.section];
                let geometry = section.geometry;
                let footer = section.edges(sheet.kind).footer.map(|story| {
                    geometry.height
                        - geometry.footer
                        - layout.story_height(story, PageEdge::Footer, &geometry, self.source)
                });
                // Measure only the references this page actually reaches.
                // Refill once, never add and remove space in a loop when a
                // reference on the last line spills onto the next page.
                if let Some(note) = DocumentLayout::notes(
                    &new.page,
                    new.next.is_none(),
                    self.doc,
                    self.source.fonts,
                    self.source.text_system,
                    footer,
                ) && new.bottom > note.at.y - px(4.)
                {
                    new = flow.page_until(from, sheet, Some(note.at.y - px(4.)));
                }
            }
            if self.story.is_some() {
                new.page.end_at(new.bottom);
            }
            for (block, line) in new.first_lines {
                layout.blocks[block].first_line = LineRef { page, line };
            }
            layout.starts.push(PageStart {
                from,
                frame,
                keeps_space,
                reach: new.reach,
            });
            layout.pages.push(Rc::new(new.page));
            next = new.next;
            filled += 1;
        }
        filled
    }

    /// Marks the paragraphs of the body whose fields show something else on
    /// the pages they are on now, and says whether there are any.
    fn renew_fields(&mut self) -> bool {
        let mut changed = false;
        for index in 0..self.layout.blocks.len() {
            let block = &self.layout.blocks[index];
            if block.fields.is_empty() {
                continue;
            }
            let Some(paragraph) = self.blocks[index].as_paragraph() else {
                continue;
            };
            let fields = self.layout.field_texts(block, paragraph);
            if block.fields == fields {
                continue;
            }
            let block = &mut self.layout.blocks[index];
            block.fields = fields;
            block.state = State::Stale;
            if let Some(cell) = block.cell {
                self.tables.insert(cell.table);
            }
            changed = true;
        }
        changed
    }

    /// Works out where each page is below the others.
    fn stack_pages(&mut self) {
        let layout = &mut *self.layout;
        // Added up in f64, as f32 would drift over thousands of pages.
        let mut top = 0.0;
        layout.tops.clear();
        layout.widest = px(0.);
        layout.uniform_paper = true;
        for page in &layout.pages {
            let first = &layout.pages[0].geometry;
            layout.uniform_paper &=
                page.geometry.width == first.width && page.geometry.height == first.height;
            layout.tops.push(px(top as f32));
            top += f64::from(f32::from(page.geometry.height));
            layout.widest = layout.widest.max(page.geometry.width);
        }
    }

    fn finish(self) {
        let layout = self.layout;
        if self.renamed {
            layout.index = layout
                .blocks
                .iter()
                .enumerate()
                .map(|(index, block)| (block.id, index))
                .collect();
        }
        if !layout.tables.is_empty() {
            let present: BTreeSet<TableId> = layout
                .blocks
                .iter()
                .filter_map(|block| Some(block.cell?.table))
                .collect();
            layout.tables.retain(|id, _| present.contains(id));
        }
    }
}

/// Makes a page break in a header or a note an ordinary line break, as they
/// cannot go on on another page.
fn keep_on_one_page(paragraph: &mut ParagraphLayout) {
    paragraph.page_break_before = false;
    for line in &mut paragraph.lines {
        if matches!(line.ends_with, LineEnd::PageBreak | LineEnd::ColumnBreak) {
            line.ends_with = LineEnd::LineBreak;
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
