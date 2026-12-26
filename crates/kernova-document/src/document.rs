use crate::blocks::Blocks;
use crate::header_footer::OldHeaderFooter;
use crate::id::IdCounter;
use crate::step::{Lines, Part};
use crate::story::{END, SavedStory};
use crate::{
    AreaGrid, BlockId, CellRef, Comment, EditError, ImageData, ImageId, LineId, ListDef, ListId,
    MAX_LIST_LEVEL, PageSetup, Paragraph, ParagraphProps, Run, RunProps, Section, SectionId,
    Settings, SourceFile, StoryId, StoryKind, Style, StyleId, StyleKind, Styles, TableDef, TableId,
    Theme,
};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Descriptive information about a document.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Metadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keywords: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A document read from another format, with notes on what could not be
/// carried over.
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub document: Document,
    /// One line per kind of content that was dropped or approximated, for
    /// showing to the user.
    pub warnings: Vec<String>,
    /// What an Office file holds that Kernova does not show, such as
    /// `图表 2 个`. It stays in the document's
    /// [source](Document::source), and so in what is saved.
    pub kept: Vec<String>,
}

/// What a block holds: a paragraph. Tables are paragraphs marked with their
/// cell, and images are characters in a paragraph's text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BlockContent {
    Paragraph(Paragraph),
    /// Starts a [story](StoryId), whose blocks follow it. It is in steps,
    /// but not among the blocks a document gives.
    #[serde(skip)]
    Story(StoryKind),
    /// Ends the body. It is in steps only by its id.
    #[serde(skip)]
    End,
}

/// A top-level piece of the document with a stable id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: BlockId,
    #[serde(flatten)]
    pub content: BlockContent,
}

impl Block {
    pub fn as_paragraph(&self) -> Option<&Paragraph> {
        match &self.content {
            BlockContent::Paragraph(paragraph) => Some(paragraph),
            BlockContent::Story(_) | BlockContent::End => None,
        }
    }

    pub fn as_paragraph_mut(&mut self) -> Option<&mut Paragraph> {
        match &mut self.content {
            BlockContent::Paragraph(paragraph) => Some(paragraph),
            BlockContent::Story(_) | BlockContent::End => None,
        }
    }
}

/// A place in the document: a byte offset in a block's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Position {
    pub block: BlockId,
    pub offset: usize,
}

impl Position {
    pub fn new(block: BlockId, offset: usize) -> Self {
        Position { block, offset }
    }
}

/// The text between two positions. Either end may come first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

impl Range {
    pub fn new(start: Position, end: Position) -> Self {
        Range { start, end }
    }

    pub fn collapsed(at: Position) -> Self {
        Range { start: at, end: at }
    }

    pub fn is_collapsed(&self) -> bool {
        self.start == self.end
    }
}

/// A Kernova document.
///
/// Read it through the accessors and change it through [`Document::edit`].
/// Its body always holds at least one block, as does each
/// [story](StoryId) beside it, and block ids are unique within it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "DocumentData")]
pub struct Document {
    meta: Metadata,
    /// The settings of the section the document ends with.
    #[serde(flatten)]
    last_section: Section,
    #[serde(flatten)]
    settings: Settings,
    /// The other sections, which paragraphs name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    sections: BTreeMap<SectionId, Section>,
    /// Who wrote each comment, and the like. The text of one is the story of
    /// its id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    comments: BTreeMap<StoryId, Comment>,
    #[serde(skip_serializing_if = "Theme::is_default")]
    theme: Theme,
    styles: Styles,
    lists: BTreeMap<ListId, ListDef>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    images: BTreeMap<ImageId, ImageData>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    tables: BTreeMap<TableId, TableDef>,
    #[serde(flatten)]
    blocks: Blocks,
    #[serde(skip)]
    ids: Ids,
    /// The Office file the document came from.
    #[serde(skip)]
    source: Option<SourceFile>,
}

/// What gives out the document's ids. None is given out twice, not even
/// after what it named was removed or its adding undone.
#[derive(Clone, Debug, Default)]
struct Ids {
    session: u32,
    blocks: IdCounter,
    lists: IdCounter,
    images: IdCounter,
    tables: IdCounter,
    sections: IdCounter,
    /// For the rows and for the columns of each table that has lost or got
    /// any.
    rows: HashMap<TableId, IdCounter>,
    columns: HashMap<TableId, IdCounter>,
}

impl Ids {
    /// `count` ids of one of the counters for lines, none of which is one of
    /// `used`.
    fn line_ids<'a>(
        &'a mut self,
        count: usize,
        used: impl IntoIterator<Item = LineId>,
        counter: impl FnOnce(&'a mut Ids) -> Entry<'a, TableId, IdCounter>,
    ) -> Vec<LineId> {
        let start = IdCounter::new(self.session, []);
        let counter = counter(self).or_insert(start);
        used.into_iter().for_each(|id| counter.note(id));
        (0..count).map(|_| counter.next()).collect()
    }
}

impl Document {
    /// A document with one empty paragraph, the built-in styles and an A4
    /// page.
    pub fn new() -> Self {
        Document::builder().build()
    }

    /// Starts building a document from imported or generated content.
    pub fn builder() -> DocumentBuilder {
        DocumentBuilder::default()
    }

    pub fn meta(&self) -> &Metadata {
        &self.meta
    }

    /// The Office file the document came from, if it came from one.
    pub fn source(&self) -> Option<&SourceFile> {
        self.source.as_ref()
    }

    /// Says which Office file the document came from, for file readers.
    /// Saving in the format of that file changes only what was edited.
    pub fn set_source(&mut self, source: Option<SourceFile>) {
        self.source = source;
    }

    /// The paper and margins of the last section, which is all there is in
    /// most documents.
    pub fn page(&self) -> &PageSetup {
        &self.last_section.page
    }

    pub(crate) fn last_section(&self) -> &Section {
        &self.last_section
    }

    /// The sections before the last one, each of which ends with the
    /// paragraph that names it. See [`Document::section_spans`] for all of
    /// them in order.
    pub fn sections(&self) -> &BTreeMap<SectionId, Section> {
        &self.sections
    }

    /// Who wrote each comment, and the like. Those not
    /// [on any text](Document::comment_threads) are gone from sight.
    pub fn comments(&self) -> &BTreeMap<StoryId, Comment> {
        &self.comments
    }

    pub fn comment(&self, id: StoryId) -> Option<&Comment> {
        self.comments.get(&id)
    }

    /// The colors and fonts the document's own may follow.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// What holds for the document as a whole.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn styles(&self) -> &Styles {
        &self.styles
    }

    pub fn lists(&self) -> &BTreeMap<ListId, ListDef> {
        &self.lists
    }

    pub fn list(&self, id: ListId) -> Option<&ListDef> {
        self.lists.get(&id)
    }

    /// The pictures the document holds, which its text shows as
    /// [`InlineImage`](crate::InlineImage)s.
    pub fn images(&self) -> &BTreeMap<ImageId, ImageData> {
        &self.images
    }

    pub fn image(&self, id: ImageId) -> Option<&ImageData> {
        self.images.get(&id)
    }

    /// Transcodes pictures on a copy prepared for export. The references and
    /// the sizes at which the pictures are shown stay the same.
    pub fn transcode_images<E>(
        &mut self,
        mut transcode: impl FnMut(&ImageData) -> Result<ImageData, E>,
    ) -> Result<(), E> {
        for picture in self.images.values_mut() {
            *picture = transcode(picture)?;
        }
        Ok(())
    }

    /// The pictures some paragraph shows, which are the ones worth saving.
    pub fn referenced_images(&self) -> BTreeSet<ImageId> {
        self.all_paragraphs()
            .flat_map(|(_, paragraph)| paragraph.images().map(|(_, image)| image.image))
            .collect()
    }

    /// The document without what edits may leave behind: sections no
    /// paragraph ends, headers and footers no section shows, comments on
    /// nothing, pictures no paragraph shows and tables no paragraph is in. It is what a file
    /// should hold.
    pub fn without_unused(&self) -> Document {
        let mut doc = self.clone();
        let spans: BTreeSet<SectionId> = doc
            .section_spans()
            .into_iter()
            .map(|span| span.id)
            .collect();
        doc.sections.retain(|id, _| spans.contains(id));
        let shown: HashSet<StoryId> = (doc.sections.values())
            .chain([&doc.last_section])
            .flat_map(|section| section.headers.iter().chain(section.footers.iter()))
            .collect();
        let hidden: Vec<StoryId> = doc
            .stories()
            .filter(|(_, kind)| matches!(kind, StoryKind::Header | StoryKind::Footer))
            .map(|(id, _)| id)
            .filter(|id| !shown.contains(id))
            .collect();
        for id in hidden {
            let start = doc.place_of(id.0).expect("a story found just now");
            doc.remove_blocks(start..doc.story_end(start + 1));
        }
        for id in doc.loose_comments() {
            doc.comments.remove(&id);
            doc.take_story(id);
        }
        let images = doc.referenced_images();
        let tables: BTreeSet<TableId> = doc
            .all_paragraphs()
            .filter_map(|(_, paragraph)| Some(paragraph.cell?.table))
            .collect();
        doc.images.retain(|id, _| images.contains(id));
        doc.tables.retain(|id, _| tables.contains(id));
        doc
    }

    /// The tables, whose cells' paragraphs name them.
    pub fn tables(&self) -> &BTreeMap<TableId, TableDef> {
        &self.tables
    }

    pub fn table(&self, id: TableId) -> Option<&TableDef> {
        self.tables.get(&id)
    }

    /// The range of indices in [`Document::blocks`] that a table's
    /// paragraphs take up, or `None` if no paragraph of the body is in it.
    pub fn table_blocks(&self, id: TableId) -> Option<std::ops::Range<usize>> {
        self.table_places(id)
            .filter(|range| range.end <= self.blocks().len())
    }

    /// The blocks of the table a block of the body is in, or itself, as
    /// indices into [`Document::blocks`].
    pub(crate) fn whole_table(&self, index: usize) -> std::ops::Range<usize> {
        let block = self.blocks().get(index).and_then(Block::as_paragraph);
        let table = block.and_then(|paragraph| paragraph.cell).map(|c| c.table);
        table
            .and_then(|table| self.table_blocks(table))
            .unwrap_or(index..index + 1)
    }

    /// Like [`Document::table_blocks`], among all blocks.
    pub(crate) fn table_places(&self, id: TableId) -> Option<std::ops::Range<usize>> {
        let in_table =
            |block: &Block| block.as_paragraph().and_then(|p| p.cell).map(|c| c.table) == Some(id);
        let start = self.all_blocks().iter().position(in_table)?;
        let len = self.all_blocks()[start..]
            .iter()
            .take_while(|block| in_table(block))
            .count();
        Some(start..start + len)
    }

    /// The ids of the paragraphs in a cell, in order.
    pub fn cell_blocks(&self, cell: CellRef) -> Vec<BlockId> {
        let Some(range) = self.table_places(cell.table) else {
            return Vec::new();
        };
        self.all_blocks()[range]
            .iter()
            .filter(|block| block.as_paragraph().and_then(|p| p.cell) == Some(cell))
            .map(|block| block.id)
            .collect()
    }

    /// Gives a picture the bytes a file format stored apart from the
    /// document's JSON, which describes it without them. For file readers;
    /// edits add pictures with [`Tx::add_image`](crate::Tx::add_image).
    pub fn set_image_bytes(&mut self, id: ImageId, bytes: impl Into<std::sync::Arc<[u8]>>) {
        if let Some(image) = self.images.get_mut(&id) {
            image.bytes = bytes.into();
        }
    }

    /// The body's blocks.
    pub fn blocks(&self) -> &[Block] {
        self.blocks.body()
    }

    /// The body's blocks, the one that ends it, and for each story the one
    /// that starts it and its blocks.
    pub(crate) fn all_blocks(&self) -> &[Block] {
        self.blocks.all()
    }

    /// Index of a block of the body in [`Document::blocks`].
    pub fn index_of(&self, id: BlockId) -> Option<usize> {
        self.place_of(id)
            .filter(|place| *place < self.blocks().len())
    }

    /// Index of a block in [`Document::all_blocks`].
    pub(crate) fn place_of(&self, id: BlockId) -> Option<usize> {
        self.blocks.index_of(id)
    }

    /// A block of the body or a story.
    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.all_blocks().get(self.place_of(id)?)
    }

    /// A paragraph of the body or a story.
    pub fn paragraph(&self, id: BlockId) -> Option<&Paragraph> {
        self.block(id).and_then(Block::as_paragraph)
    }

    /// Iterates over the body's paragraphs with their ids.
    pub fn paragraphs(&self) -> impl Iterator<Item = (BlockId, &Paragraph)> {
        self.blocks()
            .iter()
            .filter_map(|block| Some((block.id, block.as_paragraph()?)))
    }

    /// Iterates over the paragraphs of the body and of every story.
    pub fn all_paragraphs(&self) -> impl Iterator<Item = (BlockId, &Paragraph)> {
        self.all_blocks()
            .iter()
            .filter_map(|block| Some((block.id, block.as_paragraph()?)))
    }

    /// The formatting of every run in the body and the stories, and of every
    /// style.
    pub fn run_props(&self) -> impl Iterator<Item = &RunProps> {
        let paragraphs = self.all_paragraphs();
        let runs = paragraphs.flat_map(|(_, paragraph)| &paragraph.runs);
        let styles = self.styles.iter().map(|style| &style.run);
        runs.map(|run| &run.props).chain(styles)
    }

    /// The body's text, one line per paragraph.
    pub fn plain_text(&self) -> String {
        let lines: Vec<String> = self.paragraphs().map(|(_, p)| p.text()).collect();
        lines.join("\n")
    }

    /// The position before the first character.
    pub fn start(&self) -> Position {
        Position::new(self.blocks()[0].id, 0)
    }

    /// The position after the last character.
    pub fn end(&self) -> Position {
        let last = self
            .blocks()
            .last()
            .expect("a document has at least one block");
        let len = last.as_paragraph().map_or(0, Paragraph::len);
        Position::new(last.id, len)
    }

    /// Orders two positions in reading order. `None` if either block does not
    /// exist, or if they are in different stories.
    pub fn compare(&self, a: Position, b: Position) -> Option<Ordering> {
        let a_place = self.place_of(a.block)?;
        let b_place = self.place_of(b.block)?;
        let (first, last) = (a_place.min(b_place), a_place.max(b_place));
        // Both in the body, or no other story starts between them.
        let together = last < self.blocks().len()
            || !self.all_blocks()[first..=last]
                .iter()
                .any(Block::is_boundary);
        together.then(|| a_place.cmp(&b_place).then(a.offset.cmp(&b.offset)))
    }

    /// Paragraph formatting after applying the paragraph's style.
    pub fn effective_paragraph_props(&self, paragraph: &Paragraph) -> ParagraphProps {
        let mut props = self.styles.resolve_paragraph(&paragraph.style).paragraph;
        props.merge(&paragraph.props);
        props
    }

    /// Character formatting of a run after applying the paragraph style and
    /// the run's character style, with the fonts' names where it follows the
    /// theme's.
    pub fn effective_run_props(&self, paragraph: &Paragraph, run: &RunProps) -> RunProps {
        let mut props = self.styles.resolve_paragraph(&paragraph.style).run;
        if let Some(style) = &run.style {
            props.merge(&self.styles.resolve_character(style));
        }
        props.merge(run);
        props.resolve_fonts(&self.theme.fonts);
        props
    }

    /// The heading level of a paragraph, from 1 for Heading 1, or `None` for
    /// body text.
    pub fn heading_level(&self, paragraph: &Paragraph) -> Option<u8> {
        self.styles
            .resolve_paragraph(&paragraph.style)
            .outline_level
            .map(|level| level + 1)
    }

    /// Copies the content of a range as standalone paragraphs, for the
    /// clipboard or for an AI tool. A copy is no end of something moved.
    pub fn copy_fragment(&self, range: Range) -> Result<Vec<Paragraph>, EditError> {
        let (start, end) = self.ordered(range)?;
        let (start_index, start_paragraph) = self.checked(start)?;
        let (end_index, end_paragraph) = self.checked(end)?;
        let partial = |paragraph: &Paragraph, from: usize, to: usize| Paragraph {
            runs: paragraph.slice(from..to),
            ..paragraph.clone()
        };
        let unmoved = |mut fragment: Vec<Paragraph>| {
            fragment.iter_mut().for_each(Paragraph::forget_moves);
            fragment
        };
        if start_index == end_index {
            return Ok(unmoved(vec![partial(
                start_paragraph,
                start.offset,
                end.offset,
            )]));
        }
        let mut fragment = vec![partial(
            start_paragraph,
            start.offset,
            start_paragraph.len(),
        )];
        fragment.extend(
            self.all_blocks()[start_index + 1..end_index]
                .iter()
                .filter_map(Block::as_paragraph)
                .cloned(),
        );
        fragment.push(partial(end_paragraph, 0, end.offset));
        Ok(unmoved(fragment))
    }

    /// The range's ends in reading order.
    pub(crate) fn ordered(&self, range: Range) -> Result<(Position, Position), EditError> {
        match self.compare(range.start, range.end) {
            Some(Ordering::Greater) => Ok((range.end, range.start)),
            Some(_) => Ok((range.start, range.end)),
            None => {
                let mut ends = [range.start.block, range.end.block].into_iter();
                match ends.find(|id| !self.blocks.contains(*id)) {
                    Some(missing) => Err(EditError::BlockNotFound(missing)),
                    None => Err(EditError::AcrossStories),
                }
            }
        }
    }

    /// The index among all blocks and the paragraph of a valid position.
    pub(crate) fn checked(&self, at: Position) -> Result<(usize, &Paragraph), EditError> {
        let index = self
            .place_of(at.block)
            .ok_or(EditError::BlockNotFound(at.block))?;
        let paragraph = self.all_blocks()[index]
            .as_paragraph()
            .ok_or(EditError::NotAParagraph(at.block))?;
        if !paragraph.is_char_boundary(at.offset) {
            return Err(EditError::InvalidPosition {
                block: at.block,
                offset: at.offset,
            });
        }
        Ok((index, paragraph))
    }

    /// Checks that a paragraph's styles and list exist.
    pub(crate) fn validate_paragraph(&self, paragraph: &Paragraph) -> Result<(), EditError> {
        self.validate_style(&paragraph.style, StyleKind::Paragraph)?;
        self.validate_runs(&paragraph.runs)?;
        if let Some(list) = paragraph.list {
            if !self.lists.contains_key(&list.list) {
                return Err(EditError::UnknownList(list.list));
            }
            if list.level > MAX_LIST_LEVEL {
                return Err(EditError::InvalidListLevel(list.level));
            }
        }
        if let Some(cell) = paragraph.cell {
            let table = self
                .tables
                .get(&cell.table)
                .ok_or(EditError::UnknownTable(cell.table))?;
            // A cell a merged cell covers holds nothing.
            if table.anchor(cell) != Some(cell) {
                return Err(EditError::BrokenTable(cell.table));
            }
        }
        if let Some(section) = paragraph.section
            && (paragraph.cell.is_some() || !self.sections.contains_key(&section))
        {
            return Err(EditError::UnknownSection(section));
        }
        Ok(())
    }

    /// Checks that the character styles and pictures of text exist.
    pub(crate) fn validate_runs(&self, runs: &[Run]) -> Result<(), EditError> {
        for run in runs {
            if let Some(style) = &run.props.style {
                self.validate_style(style, StyleKind::Character)?;
            }
            if let Some(image) = &run.props.image
                && !self.images.contains_key(&image.image)
            {
                return Err(EditError::UnknownImage(image.image));
            }
        }
        Ok(())
    }

    /// Checks the tables `ids`: that each one paragraphs name exists, has a
    /// usable grid, and has its paragraphs together, cell by cell in reading
    /// order, with at least one in every cell. A table no paragraph is in
    /// passes.
    pub(crate) fn validate_tables(&self, ids: &BTreeSet<TableId>) -> Result<(), EditError> {
        if ids.is_empty() {
            return Ok(());
        }
        // The index of each table's first and last paragraph, and its cells
        // in document order.
        let mut found: HashMap<TableId, (usize, usize, Vec<CellRef>)> = HashMap::new();
        for (index, block) in self.all_blocks().iter().enumerate() {
            let Some(cell) = block.as_paragraph().and_then(|p| p.cell) else {
                continue;
            };
            if ids.contains(&cell.table) {
                let entry = found
                    .entry(cell.table)
                    .or_insert_with(|| (index, index, Vec::new()));
                entry.1 = index;
                entry.2.push(cell);
            }
        }
        for (id, (first, last, cells)) in found {
            let table = self.tables.get(&id).ok_or(EditError::UnknownTable(id))?;
            if !table.is_valid() || last - first + 1 != cells.len() {
                return Err(EditError::BrokenTable(id));
            }
            let mut expected = table.cells(id);
            let mut current = None;
            for cell in cells {
                if current == Some(cell) {
                    continue;
                }
                if expected.next() != Some(cell) {
                    return Err(EditError::BrokenTable(id));
                }
                current = Some(cell);
            }
            if expected.next().is_some() {
                return Err(EditError::BrokenTable(id));
            }
        }
        Ok(())
    }

    fn validate_style(&self, id: &StyleId, expected: StyleKind) -> Result<(), EditError> {
        match self.styles.get(id) {
            None => Err(EditError::UnknownStyle(id.clone())),
            Some(style) if style.kind != expected => Err(EditError::WrongStyleKind {
                id: id.clone(),
                expected,
            }),
            Some(_) => Ok(()),
        }
    }

    /// Makes every id given out from now on one of `session`, a number from
    /// 0 to 16 777 214. Two people who edit the same document at once must
    /// have different ones, so that what they add can be told apart; a
    /// document one person edits has session 0.
    pub fn set_session(&mut self, session: u32) {
        self.ids.session = session;
        self.count_ids();
    }

    /// Starts giving out ids after those in use.
    fn count_ids(&mut self) {
        let session = self.ids.session;
        self.ids = Ids {
            session,
            blocks: IdCounter::new(session, self.all_blocks().iter().map(|block| block.id.0)),
            lists: IdCounter::new(session, self.lists.keys().map(|id| id.0)),
            images: IdCounter::new(session, self.images.keys().map(|id| id.0)),
            tables: IdCounter::new(session, self.tables.keys().map(|id| id.0)),
            sections: IdCounter::new(session, self.sections.keys().map(|id| id.0)),
            rows: HashMap::new(),
            columns: HashMap::new(),
        };
    }

    pub(crate) fn alloc_block_id(&mut self) -> BlockId {
        BlockId(self.ids.blocks.next())
    }

    pub(crate) fn alloc_list_id(&mut self) -> ListId {
        ListId(self.ids.lists.next())
    }

    pub(crate) fn alloc_image_id(&mut self) -> ImageId {
        ImageId(self.ids.images.next())
    }

    pub(crate) fn alloc_table_id(&mut self) -> TableId {
        TableId(self.ids.tables.next())
    }

    pub(crate) fn alloc_section_id(&mut self) -> SectionId {
        SectionId(self.ids.sections.next())
    }

    /// Ids for `count` new rows of a table.
    pub(crate) fn alloc_row_ids(&mut self, id: TableId, count: usize) -> Vec<LineId> {
        let rows = self.tables.get(&id).map(|table| &table.rows);
        let ids = rows.into_iter().flatten().map(|row| row.id);
        self.ids.line_ids(count, ids, |ids| ids.rows.entry(id))
    }

    /// Ids for `count` new columns of a table.
    pub(crate) fn alloc_column_ids(&mut self, id: TableId, count: usize) -> Vec<LineId> {
        let columns = self.tables.get(&id).map(|table| &table.columns);
        let ids = columns.into_iter().flatten().map(|column| column.id);
        self.ids.line_ids(count, ids, |ids| ids.columns.entry(id))
    }

    /// Makes sure the ids of rows or columns that go are not given out again.
    pub(crate) fn note_lines(&mut self, id: TableId, lines: &Lines) {
        self.ids.line_ids(0, lines.ids(), |ids| match lines {
            Lines::Rows(_) => ids.rows.entry(id),
            Lines::Columns(_) => ids.columns.entry(id),
        });
    }

    pub(crate) fn block_mut(&mut self, id: BlockId) -> Option<&mut Block> {
        self.blocks.get_mut(id)
    }

    /// Puts blocks, whose ids no block has, in at an index.
    pub(crate) fn add_blocks(&mut self, index: usize, blocks: Vec<Block>) {
        for block in &blocks {
            self.ids.blocks.note(block.id.0);
        }
        self.blocks.insert(index, blocks);
    }

    pub(crate) fn remove_blocks(&mut self, range: std::ops::Range<usize>) -> Vec<Block> {
        self.blocks.remove(range)
    }

    pub(crate) fn section_mut(&mut self, id: SectionId) -> Option<&mut Section> {
        match id {
            SectionId::LAST => Some(&mut self.last_section),
            _ => self.sections.get_mut(&id),
        }
    }

    pub(crate) fn comments_mut(&mut self) -> &mut BTreeMap<StoryId, Comment> {
        &mut self.comments
    }

    pub(crate) fn theme_mut(&mut self) -> &mut Theme {
        &mut self.theme
    }

    pub(crate) fn settings_mut(&mut self) -> &mut Settings {
        &mut self.settings
    }

    pub(crate) fn meta_mut(&mut self) -> &mut Metadata {
        &mut self.meta
    }

    pub(crate) fn styles_mut(&mut self) -> &mut Styles {
        &mut self.styles
    }

    /// Every block, to change its content. The ids must stay.
    pub(crate) fn all_blocks_mut(&mut self) -> &mut [Block] {
        self.blocks.all_mut()
    }

    /// Takes out a text beside the body that nothing names.
    pub(crate) fn take_story(&mut self, id: StoryId) {
        if let Some(texts) = self.story(id)
            && let Some(head) = self.blocks.index_of(id.0)
        {
            let end = head + 1 + texts.len();
            self.blocks.remove(head..end);
        }
    }

    pub(crate) fn lists_mut(&mut self) -> &mut BTreeMap<ListId, ListDef> {
        &mut self.lists
    }

    pub(crate) fn tables_mut(&mut self) -> &mut BTreeMap<TableId, TableDef> {
        &mut self.tables
    }

    pub(crate) fn table_mut(&mut self, id: TableId) -> Option<&mut TableDef> {
        self.tables.get_mut(&id)
    }

    /// Adds a part, or puts it in place of the one with its id.
    pub(crate) fn put_part(&mut self, part: Part) {
        match part {
            Part::Style(style) => {
                self.styles.insert(style);
            }
            Part::List(id, list) => {
                self.ids.lists.note(id.0);
                self.lists.insert(id, list);
            }
            Part::Image(id, image) => {
                self.ids.images.note(id.0);
                self.images.insert(id, image);
            }
            Part::Table(id, table) => {
                self.ids.tables.note(id.0);
                self.tables.insert(id, table);
            }
            Part::Section(id, section) => {
                self.ids.sections.note(id.0);
                self.sections.insert(id, section);
            }
            Part::Comment(id, comment) => {
                self.comments.insert(id, comment);
            }
        }
    }

    /// Removes the part with a part's id.
    pub(crate) fn take_part(&mut self, part: &Part) {
        match part {
            Part::Style(style) => drop(self.styles.remove(&style.id)),
            Part::List(id, _) => drop(self.lists.remove(id)),
            Part::Image(id, _) => drop(self.images.remove(id)),
            Part::Table(id, _) => drop(self.tables.remove(id)),
            Part::Section(id, _) => drop(self.sections.remove(id)),
            Part::Comment(id, _) => drop(self.comments.remove(id)),
        }
    }
}

/// Documents are equal when their content is; the id counters and the file it
/// came from are not part of it.
impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        self.meta == other.meta
            && self.last_section == other.last_section
            && self.settings == other.settings
            && self.sections == other.sections
            && self.comments == other.comments
            && self.theme == other.theme
            && self.styles == other.styles
            && self.lists == other.lists
            && self.images == other.images
            && self.tables == other.tables
            && self.blocks == other.blocks
    }
}

impl Default for Document {
    fn default() -> Self {
        Document::new()
    }
}

/// Builds a [`Document`] from content that has not been edited yet, such as
/// an imported file. Building records no history.
///
/// [`DocumentBuilder::build`] repairs what would break the document's rules:
/// a style or list that a paragraph names but the builder lacks is added, a
/// table's paragraphs are put in order with an empty one for each cell that
/// has none, a table or a section that ends the document is followed by an
/// empty paragraph, a section ends where the last paragraph outside a table names
/// it, and an empty document gets one empty paragraph.
#[derive(Clone, Debug, Default)]
pub struct DocumentBuilder {
    pub meta: Metadata,
    /// The settings of the section the document ends with: of all of it,
    /// if no paragraph ends another.
    pub last_section: Section,
    pub sections: BTreeMap<SectionId, Section>,
    pub settings: Settings,
    pub theme: Theme,
    pub styles: Styles,
    pub lists: BTreeMap<ListId, ListDef>,
    pub images: BTreeMap<ImageId, ImageData>,
    pub tables: BTreeMap<TableId, TableDef>,
    pub paragraphs: Vec<Paragraph>,
    /// The texts beside the body; see [`DocumentBuilder::add_story`].
    pub stories: Vec<(StoryKind, Vec<Paragraph>)>,
    /// Who wrote the comments among them, and the like; see
    /// [`DocumentBuilder::add_comment`].
    pub comments: BTreeMap<StoryId, Comment>,
}

impl DocumentBuilder {
    /// Adds a list definition and returns its id.
    pub fn add_list(&mut self, list: ListDef) -> ListId {
        let id = ListId(self.lists.keys().next_back().map_or(1, |id| id.0 + 1));
        self.lists.insert(id, list);
        id
    }

    /// Adds a picture and returns its id.
    pub fn add_image(&mut self, image: ImageData) -> ImageId {
        let id = ImageId(self.images.keys().next_back().map_or(1, |id| id.0 + 1));
        self.images.insert(id, image);
        id
    }

    /// Adds a table's grid and returns its id, for the paragraphs of its
    /// cells to name.
    pub fn add_table(&mut self, table: TableDef) -> TableId {
        let id = TableId(self.tables.keys().next_back().map_or(1, |id| id.0 + 1));
        self.tables.insert(id, table);
        id
    }

    /// Adds a section and returns its id, for the paragraph it ends with to
    /// name.
    pub fn add_section(&mut self, section: Section) -> SectionId {
        let id = SectionId(self.sections.keys().next_back().map_or(1, |id| id.0 + 1));
        self.sections.insert(id, section);
        id
    }

    /// Adds a text beside the body and returns its id, for what shows it to
    /// name.
    pub fn add_story(&mut self, kind: StoryKind, paragraphs: Vec<Paragraph>) -> StoryId {
        self.stories.push((kind, paragraphs));
        StoryId(BlockId(self.stories.len() as u64))
    }

    /// Adds a comment and returns its id, for the text it is on to name, or
    /// for its replies.
    pub fn add_comment(&mut self, comment: Comment, paragraphs: Vec<Paragraph>) -> StoryId {
        let id = self.add_story(StoryKind::Comment, paragraphs);
        self.comments.insert(id, comment);
        id
    }

    pub fn push(&mut self, paragraph: Paragraph) -> &mut Self {
        self.paragraphs.push(paragraph);
        self
    }

    pub fn build(self) -> Document {
        self.build_placed().0
    }

    /// Builds the document, and says for the paragraphs of the body and then
    /// of each story, in order, which of those given for that text each one
    /// is. `None` for one that a repair added.
    pub fn build_placed(self) -> (Document, Vec<Vec<Option<usize>>>) {
        let mut styles = self.styles;
        let mut lists = self.lists;
        let (kinds, mut texts): (Vec<StoryKind>, Vec<Vec<Paragraph>>) =
            self.stories.into_iter().unzip();
        texts.insert(0, self.paragraphs);
        let mut texts: Vec<Vec<Placed>> = texts
            .into_iter()
            .map(|paragraphs| {
                let paragraphs = paragraphs.into_iter().enumerate();
                paragraphs
                    .map(|(index, paragraph)| Placed {
                        paragraph,
                        given: Some(index),
                    })
                    .collect()
            })
            .collect();
        if !styles.contains(&StyleId::NORMAL)
            && let Some(normal) = Styles::builtin().get(&StyleId::NORMAL)
        {
            styles.insert(normal.clone());
        }
        let images = self.images;
        let mut tables = self.tables;
        repair_tables(&mut texts, &mut tables);
        for paragraphs in &mut texts {
            let ends =
                |last: &Placed| last.paragraph.cell.is_none() && last.paragraph.section.is_none();
            if !paragraphs.last().is_some_and(ends) {
                paragraphs.push(Placed::added(Paragraph::new()));
            }
        }
        for Placed { paragraph, .. } in texts.iter_mut().flatten() {
            // An image of a picture the builder lacks has nothing to show.
            paragraph.runs.retain(|run| {
                run.props
                    .image
                    .as_ref()
                    .is_none_or(|image| images.contains_key(&image.image))
            });
            paragraph.normalize();
            if !styles.contains(&paragraph.style) {
                let id = paragraph.style.clone();
                styles.insert(Style::paragraph(id.clone(), id.as_str()));
            }
            for run in &paragraph.runs {
                if let Some(id) = &run.props.style
                    && !styles.contains(id)
                {
                    styles.insert(Style::character(id.clone(), id.as_str()));
                }
            }
            if let Some(list) = &mut paragraph.list {
                lists.entry(list.list).or_insert_with(ListDef::bullet);
                list.level = list.level.min(MAX_LIST_LEVEL);
            }
        }
        styles.drop_dangling_next();
        let mut sections = self.sections;
        repair_sections(&mut texts, &mut sections);
        let mut last_section = self.last_section;
        for section in sections.values_mut().chain([&mut last_section]) {
            // A header the builder lacks shows nothing.
            for stories in [&mut section.headers, &mut section.footers] {
                for story in [&mut stories.usual, &mut stories.first, &mut stories.even] {
                    *story = story.filter(|id| (1..=kinds.len() as u64).contains(&id.0.0));
                }
            }
        }
        let places = texts
            .iter()
            .map(|paragraphs| paragraphs.iter().map(|placed| placed.given).collect())
            .collect();
        // The stories have the first ids, as the builder gave them out.
        let mut ids = (kinds.len() as u64 + 1..).map(BlockId);
        let mut texts = texts.into_iter().map(|paragraphs| {
            let blocks = paragraphs.into_iter().zip(&mut ids);
            let blocks = blocks.map(|(placed, id)| Block {
                id,
                content: BlockContent::Paragraph(placed.paragraph),
            });
            blocks.collect::<Vec<Block>>()
        });
        let blocks = texts.next().unwrap_or_default();
        let heads = (1..).zip(kinds).map(|(id, kind)| Block {
            id: BlockId(id),
            content: BlockContent::Story(kind),
        });
        let stories = heads
            .zip(texts)
            .flat_map(|(head, blocks)| std::iter::once(head).chain(blocks))
            .collect();
        for table in tables.values_mut() {
            table.sort_merges();
        }
        let mut document = Document {
            meta: self.meta,
            last_section,
            settings: self.settings,
            sections,
            comments: self.comments,
            theme: self.theme,
            styles,
            lists,
            images,
            tables,
            blocks: Blocks::new(blocks, stories),
            ids: Ids::default(),
            source: None,
        };
        document.count_ids();
        document.repair_comments();
        document.resolve_colors();
        (document, places)
    }
}

/// A paragraph while the document is built.
struct Placed {
    paragraph: Paragraph,
    /// Which one it is of those given for its text.
    given: Option<usize>,
}

impl Placed {
    fn added(paragraph: Paragraph) -> Self {
        Placed {
            paragraph,
            given: None,
        }
    }
}

/// Leaves each section named by one paragraph, the last of those of the body
/// outside tables that named it, and drops those named by none.
fn repair_sections(texts: &mut [Vec<Placed>], sections: &mut BTreeMap<SectionId, Section>) {
    let mut named = BTreeSet::new();
    for (index, paragraphs) in texts.iter_mut().enumerate() {
        for Placed { paragraph, .. } in paragraphs.iter_mut().rev() {
            let stays = |id: &SectionId| {
                index == 0 && paragraph.cell.is_none() && sections.contains_key(id)
            };
            paragraph.section = paragraph.section.filter(stays);
            paragraph.section = paragraph.section.filter(|id| named.insert(*id));
        }
    }
    sections.retain(|id, _| named.contains(id));
}

/// Makes the tables of built texts follow the document's rules. A
/// paragraph naming a missing table, row or column leaves the table; a
/// table's paragraphs apart from its first ones leave it too. Each table's
/// paragraphs are put in reading order, a cell without any gets an empty
/// one, and tables without paragraphs or with an unusable grid are dropped.
fn repair_tables(texts: &mut [Vec<Placed>], tables: &mut BTreeMap<TableId, TableDef>) {
    tables.retain(|_, table| table.is_valid());
    if tables.is_empty() {
        for placed in texts.iter_mut().flatten() {
            placed.paragraph.cell = None;
        }
        return;
    }
    // Worked out once per table: looking cells up one merge at a time takes
    // hours for a big table with many merged cells.
    let grids: BTreeMap<TableId, AreaGrid> = tables
        .iter()
        .map(|(id, table)| (*id, table.area_grid()))
        .collect();
    let mut seen = HashSet::new();
    for paragraphs in texts {
        let mut current = None;
        for Placed { paragraph, .. } in paragraphs.iter_mut() {
            // A paragraph of a cell a merged cell covers goes into the merged
            // cell; one of a cell the grid lacks leaves the table.
            if let Some(cell) = paragraph.cell {
                paragraph.cell = tables
                    .get(&cell.table)
                    .and_then(|t| t.anchor_in(&grids[&cell.table], cell));
            }
            let table = paragraph.cell.map(|cell| cell.table);
            if table != current {
                if let Some(id) = table
                    && !seen.insert(id)
                {
                    paragraph.cell = None;
                }
                current = paragraph.cell.map(|cell| cell.table);
            }
        }
        let mut repaired = Vec::with_capacity(paragraphs.len());
        let mut rest = std::mem::take(paragraphs).into_iter().peekable();
        while let Some(placed) = rest.next() {
            let Some(id) = placed.paragraph.cell.map(|cell| cell.table) else {
                repaired.push(placed);
                continue;
            };
            let table = &tables[&id];
            let grid = &grids[&id];
            let in_table = |p: &Placed| p.paragraph.cell.is_some_and(|cell| cell.table == id);
            let mut run = vec![placed];
            while let Some(next) = rest.next_if(in_table) {
                run.push(next);
            }
            run.sort_by_key(|p| p.paragraph.cell.and_then(|cell| grid.cell_index(cell)));
            let mut run = run.into_iter().peekable();
            for cell in table.cells(id) {
                let before = repaired.len();
                while let Some(p) = run.next_if(|p| p.paragraph.cell == Some(cell)) {
                    repaired.push(p);
                }
                if repaired.len() == before {
                    repaired.push(Placed::added(Paragraph::new().with_cell(cell)));
                }
            }
        }
        *paragraphs = repaired;
    }
    tables.retain(|id, _| seen.contains(id));
}

/// The serialized form of a document, checked before it becomes one.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DocumentData {
    #[serde(default)]
    meta: Metadata,
    #[serde(flatten)]
    last_section: Section,
    #[serde(flatten)]
    settings: Settings,
    #[serde(default)]
    sections: BTreeMap<SectionId, Section>,
    #[serde(default)]
    comments: BTreeMap<StoryId, Comment>,
    /// What Kernova 0.2 kept in place of the sections' headers and footers.
    #[serde(default)]
    header_footer: OldHeaderFooter,
    #[serde(default)]
    theme: Theme,
    #[serde(default)]
    styles: Styles,
    #[serde(default)]
    lists: BTreeMap<ListId, ListDef>,
    #[serde(default)]
    images: BTreeMap<ImageId, ImageData>,
    #[serde(default)]
    tables: BTreeMap<TableId, TableDef>,
    blocks: Vec<Block>,
    #[serde(default)]
    stories: Vec<SavedStory>,
}

impl TryFrom<DocumentData> for Document {
    type Error = String;

    fn try_from(data: DocumentData) -> Result<Self, Self::Error> {
        if data.blocks.is_empty() || data.stories.iter().any(SavedStory::is_empty) {
            return Err("a document must have at least one block".into());
        }
        let mut stories: Vec<Block> = data
            .stories
            .into_iter()
            .flat_map(SavedStory::into_blocks)
            .collect();
        let mut seen = HashSet::from([END]);
        for block in data.blocks.iter().chain(&stories) {
            if !seen.insert(block.id) {
                return Err(format!("block id {} is used more than once", block.id));
            }
        }
        // Edits count on neighbouring runs to differ, and on merged cells to
        // be in order.
        let mut blocks = data.blocks;
        for block in blocks.iter_mut().chain(&mut stories) {
            if let Some(paragraph) = block.as_paragraph_mut() {
                paragraph.normalize();
            }
        }
        let mut tables = data.tables;
        for table in tables.values_mut() {
            table.sort_merges();
        }
        // Files from before `next` was checked may name a missing style.
        let mut styles = data.styles;
        styles.drop_dangling_next();
        let mut document = Document {
            meta: data.meta,
            last_section: data.last_section,
            settings: data.settings,
            sections: data.sections,
            comments: data.comments,
            theme: data.theme,
            styles,
            lists: data.lists,
            images: data.images,
            tables,
            blocks: Blocks::new(blocks, stories),
            ids: Ids::default(),
            source: None,
        };
        document.count_ids();
        document.repair_comments();
        data.header_footer.put_into(&mut document);
        document.resolve_colors();
        for (_, paragraph) in document.all_paragraphs() {
            document
                .validate_paragraph(paragraph)
                .map_err(|error| error.to_string())?;
        }
        let tables = document.tables.keys().copied().collect();
        document
            .validate_tables(&tables)
            .map_err(|error| error.to_string())?;
        Ok(document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ListRef, Origin, Run};

    #[test]
    fn new_document_has_one_empty_paragraph() {
        let doc = Document::new();
        assert_eq!(doc.blocks().len(), 1);
        assert_eq!(doc.start(), doc.end());
        assert_eq!(doc.plain_text(), "");
        assert!(doc.styles().contains(&StyleId::heading(1)));
    }

    #[test]
    fn a_next_style_the_document_lacks_is_dropped_and_refused() {
        // A file whose heading is followed by a style it lacks loads, and
        // Enter at the end of the heading keeps the heading's style.
        let json = r#"{"styles":[{"id":"Normal","name":"Normal"},{"id":"Heading1","name":"Heading 1","basedOn":"Normal","next":"BodyText","outlineLevel":0}],
                       "blocks":[{"id":1,"type":"paragraph","style":"Heading1","runs":[{"text":"Title"}]}]}"#;
        let mut doc: Document = serde_json::from_str(json).unwrap();
        assert_eq!(doc.styles().get(&StyleId::heading(1)).unwrap().next, None);
        let end = doc.end();
        doc.edit(Origin::User, |tx| tx.split_block(end)).unwrap();
        let saved = serde_json::to_string(&doc).unwrap();
        let reloaded: Document = serde_json::from_str(&saved).unwrap();
        assert_eq!(reloaded, doc);

        // Even when the sheet still names it, Enter does not use it.
        let mut builder = Document::builder();
        builder.push(Paragraph::with_text("Title").with_style(StyleId::heading(1)));
        let mut doc = builder.build();
        let mut style = doc.styles().get(&StyleId::heading(1)).unwrap().clone();
        style.next = Some(StyleId::new("Ghost"));
        doc.styles.insert(style.clone());
        let end = doc.end();
        doc.edit(Origin::User, |tx| tx.split_block(end)).unwrap();
        assert!(
            doc.paragraphs()
                .all(|(_, p)| p.style == StyleId::heading(1))
        );

        // A new `next` must name a paragraph style; a style may name itself.
        let mut custom = Style::paragraph(StyleId::new("Custom"), "Custom");
        custom.next = Some(StyleId::new("Ghost"));
        let refused = doc.edit(Origin::User, |tx| tx.set_style(custom.clone()));
        assert!(
            matches!(refused, Err(EditError::UnknownStyle(_))),
            "{refused:?}"
        );
        custom.next = Some(StyleId::new("Custom"));
        doc.edit(Origin::User, |tx| tx.set_style(custom.clone()))
            .unwrap();
        let mut character = Style::character(StyleId::new("Mark"), "Mark");
        character.based_on = None;
        doc.edit(Origin::User, |tx| tx.set_style(character))
            .unwrap();
        custom.next = Some(StyleId::new("Mark"));
        let refused = doc.edit(Origin::User, |tx| tx.set_style(custom));
        assert!(
            matches!(refused, Err(EditError::WrongStyleKind { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn builder_repairs_missing_styles_and_lists() {
        let mut builder = Document::builder();
        builder.styles = Styles::empty();
        builder.push(
            Paragraph::with_text("item")
                .with_style(StyleId::new("Custom"))
                .with_list(ListRef {
                    list: ListId(7),
                    level: 20,
                }),
        );
        let doc = builder.build();
        assert!(doc.styles().contains(&StyleId::NORMAL));
        assert!(doc.styles().contains(&StyleId::new("Custom")));
        assert!(doc.list(ListId(7)).is_some());
        let (_, paragraph) = doc.paragraphs().next().unwrap();
        assert_eq!(paragraph.list.unwrap().level, MAX_LIST_LEVEL);
    }

    #[test]
    fn serde_round_trip() {
        let mut builder = Document::builder();
        let list = builder.add_list(ListDef::ordered(3));
        builder.meta.title = Some("标题".into());
        builder
            .push(Paragraph::with_text("Heading").with_style(StyleId::heading(1)))
            .push(Paragraph::with_text("one").with_list(ListRef { list, level: 0 }))
            .push(Paragraph::new().with_run(Run::styled(
                "bold",
                RunProps {
                    bold: Some(true),
                    ..Default::default()
                },
            )));
        let doc = builder.build();
        let json = serde_json::to_string(&doc).unwrap();
        let back: Document = serde_json::from_str(&json).unwrap();
        assert_eq!(back, doc);
    }

    #[test]
    fn builder_puts_table_paragraphs_in_order_and_fills_empty_cells() {
        use crate::{CellRef, TableDef};
        let mut builder = Document::builder();
        let table = builder.add_table(TableDef::new(2, 2, 100.0));
        let cell = |row, column| CellRef { table, row, column };
        builder
            .push(Paragraph::with_text("before"))
            .push(Paragraph::with_text("b").with_cell(cell(0, 1)))
            .push(Paragraph::with_text("a").with_cell(cell(0, 0)))
            .push(Paragraph::with_text("d").with_cell(cell(1, 1)))
            .push(Paragraph::with_text("between"))
            .push(Paragraph::with_text("stray").with_cell(cell(1, 0)))
            .push(Paragraph::with_text("nowhere").with_cell(CellRef {
                table: crate::TableId(9),
                row: 0,
                column: 0,
            }));
        let doc = builder.build();
        let found: Vec<(String, Option<(u64, u64)>)> = doc
            .paragraphs()
            .map(|(_, p)| (p.text(), p.cell.map(|c| (c.row, c.column))))
            .collect();
        assert_eq!(
            found,
            [
                ("before".into(), None),
                ("a".into(), Some((0, 0))),
                ("b".into(), Some((0, 1))),
                (String::new(), Some((1, 0))),
                ("d".into(), Some((1, 1))),
                ("between".into(), None),
                ("stray".into(), None),
                ("nowhere".into(), None),
            ]
        );
        let json = serde_json::to_string(&doc).unwrap();
        assert_eq!(serde_json::from_str::<Document>(&json).unwrap(), doc);

        // A file whose table lacks a cell is refused.
        let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
        value["blocks"].as_array_mut().unwrap().remove(3);
        assert!(serde_json::from_value::<Document>(value).is_err());

        // A table at the end gets a paragraph after it.
        let mut builder = Document::builder();
        let table = builder.add_table(TableDef::new(1, 1, 100.0));
        builder.push(Paragraph::new().with_cell(CellRef {
            table,
            row: 0,
            column: 0,
        }));
        let doc = builder.build();
        assert_eq!(doc.blocks().len(), 2);
        assert!(doc.paragraphs().last().unwrap().1.cell.is_none());
    }

    #[test]
    fn deserializing_rejects_duplicate_ids_and_unknown_styles() {
        let duplicate = r#"{"blocks":[
            {"id":1,"type":"paragraph","style":"Normal"},
            {"id":1,"type":"paragraph","style":"Normal"}]}"#;
        assert!(serde_json::from_str::<Document>(duplicate).is_err());

        let unknown_style = r#"{"blocks":[{"id":1,"type":"paragraph","style":"Nope"}]}"#;
        assert!(serde_json::from_str::<Document>(unknown_style).is_err());

        let empty = r#"{"blocks":[]}"#;
        assert!(serde_json::from_str::<Document>(empty).is_err());
    }

    #[test]
    fn effective_props_layer_styles() {
        let doc = Document::new();
        let heading = Paragraph::with_text("x").with_style(StyleId::heading(2));
        let link = RunProps {
            style: Some(StyleId::HYPERLINK),
            bold: Some(false),
            ..Default::default()
        };
        let props = doc.effective_run_props(&heading, &link);
        assert_eq!(props.font_size, Some(16.0));
        assert_eq!(props.underline, Some(true));
        assert_eq!(props.bold, Some(false));
        assert_eq!(doc.heading_level(&heading), Some(2));
        assert_eq!(doc.heading_level(&Paragraph::new()), None);
    }
}
