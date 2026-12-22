use crate::blocks::Blocks;
use crate::id::IdCounter;
use crate::step::Part;
use crate::{
    AreaGrid, BlockId, CellRef, EditError, HeaderFooter, ImageData, ImageId, LineId, ListDef,
    ListId, MAX_LIST_LEVEL, PageSetup, Paragraph, ParagraphProps, Run, RunProps, Style, StyleId,
    StyleKind, Styles, TableDef, TableId,
};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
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
}

/// What a block holds: a paragraph. Tables are paragraphs marked with their
/// cell, and images are characters in a paragraph's text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BlockContent {
    Paragraph(Paragraph),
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
        }
    }

    pub fn as_paragraph_mut(&mut self) -> Option<&mut Paragraph> {
        match &mut self.content {
            BlockContent::Paragraph(paragraph) => Some(paragraph),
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
/// It always holds at least one block, and block ids are unique within it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "DocumentData")]
pub struct Document {
    meta: Metadata,
    page: PageSetup,
    #[serde(skip_serializing_if = "HeaderFooter::is_empty")]
    header_footer: HeaderFooter,
    styles: Styles,
    lists: BTreeMap<ListId, ListDef>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    images: BTreeMap<ImageId, ImageData>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    tables: BTreeMap<TableId, TableDef>,
    blocks: Blocks,
    #[serde(skip)]
    ids: Ids,
}

/// What gives out the document's ids. None is given out twice, not even
/// after what it named was removed or its adding undone.
#[derive(Clone, Copy, Debug, Default)]
struct Ids {
    session: u32,
    blocks: IdCounter,
    lists: IdCounter,
    images: IdCounter,
    tables: IdCounter,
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

    pub fn page(&self) -> &PageSetup {
        &self.page
    }

    /// The header and footer of every page.
    pub fn header_footer(&self) -> &HeaderFooter {
        &self.header_footer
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

    /// The pictures some paragraph shows, which are the ones worth saving.
    pub fn referenced_images(&self) -> BTreeSet<ImageId> {
        self.paragraphs()
            .flat_map(|(_, paragraph)| paragraph.images().map(|(_, image)| image.image))
            .collect()
    }

    /// The document without the pictures no paragraph shows and the tables
    /// no paragraph is in, which edits may leave behind: what a file should
    /// hold.
    pub fn without_unused(&self) -> Document {
        let images = self.referenced_images();
        let tables: BTreeSet<TableId> = self
            .paragraphs()
            .filter_map(|(_, paragraph)| Some(paragraph.cell?.table))
            .collect();
        let mut doc = self.clone();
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
    /// paragraphs take up, or `None` if no paragraph is in it.
    pub fn table_blocks(&self, id: TableId) -> Option<std::ops::Range<usize>> {
        let in_table =
            |block: &Block| block.as_paragraph().and_then(|p| p.cell).map(|c| c.table) == Some(id);
        let start = self.blocks().iter().position(in_table)?;
        let len = self.blocks()[start..]
            .iter()
            .take_while(|block| in_table(block))
            .count();
        Some(start..start + len)
    }

    /// The ids of the paragraphs in a cell, in order.
    pub fn cell_blocks(&self, cell: CellRef) -> Vec<BlockId> {
        let Some(range) = self.table_blocks(cell.table) else {
            return Vec::new();
        };
        self.blocks()[range]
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

    pub fn blocks(&self) -> &[Block] {
        self.blocks.as_slice()
    }

    /// Index of the block in [`Document::blocks`].
    pub fn index_of(&self, id: BlockId) -> Option<usize> {
        self.blocks.index_of(id)
    }

    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.blocks().get(self.index_of(id)?)
    }

    pub fn paragraph(&self, id: BlockId) -> Option<&Paragraph> {
        self.block(id).and_then(Block::as_paragraph)
    }

    /// Iterates over the paragraphs with their ids.
    pub fn paragraphs(&self) -> impl Iterator<Item = (BlockId, &Paragraph)> {
        self.blocks()
            .iter()
            .filter_map(|block| Some((block.id, block.as_paragraph()?)))
    }

    /// The document's text, one line per paragraph.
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
    /// exist.
    pub fn compare(&self, a: Position, b: Position) -> Option<Ordering> {
        let a_index = self.index_of(a.block)?;
        let b_index = self.index_of(b.block)?;
        Some(a_index.cmp(&b_index).then(a.offset.cmp(&b.offset)))
    }

    /// Paragraph formatting after applying the paragraph's style.
    pub fn effective_paragraph_props(&self, paragraph: &Paragraph) -> ParagraphProps {
        let mut props = self.styles.resolve_paragraph(&paragraph.style).paragraph;
        props.merge(&paragraph.props);
        props
    }

    /// Character formatting of a run after applying the paragraph style and
    /// the run's character style.
    pub fn effective_run_props(&self, paragraph: &Paragraph, run: &RunProps) -> RunProps {
        let mut props = self.styles.resolve_paragraph(&paragraph.style).run;
        if let Some(style) = &run.style {
            props.merge(&self.styles.resolve_character(style));
        }
        props.merge(run);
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
    /// clipboard or for an AI tool.
    pub fn copy_fragment(&self, range: Range) -> Result<Vec<Paragraph>, EditError> {
        let (start, end) = self.ordered(range)?;
        let (start_index, start_paragraph) = self.checked(start)?;
        let (end_index, end_paragraph) = self.checked(end)?;
        let partial = |paragraph: &Paragraph, from: usize, to: usize| Paragraph {
            runs: paragraph.slice(from..to),
            ..paragraph.clone()
        };
        if start_index == end_index {
            return Ok(vec![partial(start_paragraph, start.offset, end.offset)]);
        }
        let mut fragment = vec![partial(
            start_paragraph,
            start.offset,
            start_paragraph.len(),
        )];
        fragment.extend(
            self.blocks()[start_index + 1..end_index]
                .iter()
                .filter_map(Block::as_paragraph)
                .cloned(),
        );
        fragment.push(partial(end_paragraph, 0, end.offset));
        Ok(fragment)
    }

    /// The range's ends in reading order.
    pub(crate) fn ordered(&self, range: Range) -> Result<(Position, Position), EditError> {
        match self.compare(range.start, range.end) {
            Some(Ordering::Greater) => Ok((range.end, range.start)),
            Some(_) => Ok((range.start, range.end)),
            None => {
                let missing = if !self.blocks.contains(range.start.block) {
                    range.start.block
                } else {
                    range.end.block
                };
                Err(EditError::BlockNotFound(missing))
            }
        }
    }

    /// The index and paragraph of a valid position.
    pub(crate) fn checked(&self, at: Position) -> Result<(usize, &Paragraph), EditError> {
        let index = self
            .index_of(at.block)
            .ok_or(EditError::BlockNotFound(at.block))?;
        let paragraph = self.blocks()[index]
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
        for (index, block) in self.blocks().iter().enumerate() {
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
            blocks: IdCounter::new(session, self.blocks().iter().map(|block| block.id.0)),
            lists: IdCounter::new(session, self.lists.keys().map(|id| id.0)),
            images: IdCounter::new(session, self.images.keys().map(|id| id.0)),
            tables: IdCounter::new(session, self.tables.keys().map(|id| id.0)),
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

    /// Ids for `count` new rows or columns of a table that has `lines`.
    pub(crate) fn line_ids(
        &self,
        lines: impl IntoIterator<Item = LineId>,
        count: usize,
    ) -> Vec<LineId> {
        let mut ids = IdCounter::new(self.ids.session, lines);
        (0..count).map(|_| ids.next()).collect()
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

    pub(crate) fn page_mut(&mut self) -> &mut PageSetup {
        &mut self.page
    }

    pub(crate) fn header_footer_mut(&mut self) -> &mut HeaderFooter {
        &mut self.header_footer
    }

    pub(crate) fn meta_mut(&mut self) -> &mut Metadata {
        &mut self.meta
    }

    pub(crate) fn styles_mut(&mut self) -> &mut Styles {
        &mut self.styles
    }

    pub(crate) fn lists_mut(&mut self) -> &mut BTreeMap<ListId, ListDef> {
        &mut self.lists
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
        }
    }

    /// Removes the part with a part's id.
    pub(crate) fn take_part(&mut self, part: &Part) {
        match part {
            Part::Style(style) => drop(self.styles.remove(&style.id)),
            Part::List(id, _) => drop(self.lists.remove(id)),
            Part::Image(id, _) => drop(self.images.remove(id)),
            Part::Table(id, _) => drop(self.tables.remove(id)),
        }
    }
}

/// Documents are equal when their content is; the id counters are not part
/// of it.
impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        self.meta == other.meta
            && self.page == other.page
            && self.header_footer == other.header_footer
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
/// has none, a table that ends the document is followed by an empty
/// paragraph, and an empty document gets one empty paragraph.
#[derive(Clone, Debug, Default)]
pub struct DocumentBuilder {
    pub meta: Metadata,
    pub page: PageSetup,
    pub header_footer: HeaderFooter,
    pub styles: Styles,
    pub lists: BTreeMap<ListId, ListDef>,
    pub images: BTreeMap<ImageId, ImageData>,
    pub tables: BTreeMap<TableId, TableDef>,
    pub paragraphs: Vec<Paragraph>,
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

    pub fn push(&mut self, paragraph: Paragraph) -> &mut Self {
        self.paragraphs.push(paragraph);
        self
    }

    pub fn build(self) -> Document {
        let mut styles = self.styles;
        let mut lists = self.lists;
        let mut paragraphs = self.paragraphs;
        if paragraphs.is_empty() {
            paragraphs.push(Paragraph::new());
        }
        if !styles.contains(&StyleId::NORMAL)
            && let Some(normal) = Styles::builtin().get(&StyleId::NORMAL)
        {
            styles.insert(normal.clone());
        }
        let images = self.images;
        let mut tables = self.tables;
        repair_tables(&mut paragraphs, &mut tables);
        if paragraphs.last().is_some_and(|p| p.cell.is_some()) {
            paragraphs.push(Paragraph::new());
        }
        for paragraph in &mut paragraphs {
            // An image of a picture the builder lacks has nothing to show.
            paragraph.runs.retain(|run| {
                run.props
                    .image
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
        let blocks: Vec<Block> = paragraphs
            .into_iter()
            .zip(1..)
            .map(|(paragraph, id)| Block {
                id: BlockId(id),
                content: BlockContent::Paragraph(paragraph),
            })
            .collect();
        for table in tables.values_mut() {
            table.sort_merges();
        }
        let mut document = Document {
            meta: self.meta,
            page: self.page,
            header_footer: self.header_footer.normalized(),
            styles,
            lists,
            images,
            tables,
            blocks: Blocks::new(blocks),
            ids: Ids::default(),
        };
        document.count_ids();
        document
    }
}

/// Makes the tables of built paragraphs follow the document's rules. A
/// paragraph naming a missing table, row or column leaves the table; a
/// table's paragraphs apart from its first ones leave it too. Each table's
/// paragraphs are put in reading order, a cell without any gets an empty
/// one, and tables without paragraphs or with an unusable grid are dropped.
fn repair_tables(paragraphs: &mut Vec<Paragraph>, tables: &mut BTreeMap<TableId, TableDef>) {
    tables.retain(|_, table| table.is_valid());
    if tables.is_empty() {
        for paragraph in paragraphs.iter_mut() {
            paragraph.cell = None;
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
    let mut current = None;
    for paragraph in paragraphs.iter_mut() {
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
    while let Some(paragraph) = rest.next() {
        let Some(id) = paragraph.cell.map(|cell| cell.table) else {
            repaired.push(paragraph);
            continue;
        };
        let table = &tables[&id];
        let grid = &grids[&id];
        let mut run = vec![paragraph];
        while let Some(next) = rest.next_if(|p| p.cell.is_some_and(|cell| cell.table == id)) {
            run.push(next);
        }
        run.sort_by_key(|p| p.cell.and_then(|cell| grid.cell_index(cell)));
        let mut run = run.into_iter().peekable();
        for cell in table.cells(id) {
            let before = repaired.len();
            while let Some(p) = run.next_if(|p| p.cell == Some(cell)) {
                repaired.push(p);
            }
            if repaired.len() == before {
                repaired.push(Paragraph::new().with_cell(cell));
            }
        }
    }
    *paragraphs = repaired;
    tables.retain(|id, _| seen.contains(id));
}

/// The serialized form of a document, checked before it becomes one.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DocumentData {
    #[serde(default)]
    meta: Metadata,
    #[serde(default)]
    page: PageSetup,
    #[serde(default)]
    header_footer: HeaderFooter,
    #[serde(default)]
    styles: Styles,
    #[serde(default)]
    lists: BTreeMap<ListId, ListDef>,
    #[serde(default)]
    images: BTreeMap<ImageId, ImageData>,
    #[serde(default)]
    tables: BTreeMap<TableId, TableDef>,
    blocks: Vec<Block>,
}

impl TryFrom<DocumentData> for Document {
    type Error = String;

    fn try_from(data: DocumentData) -> Result<Self, Self::Error> {
        if data.blocks.is_empty() {
            return Err("a document must have at least one block".into());
        }
        let mut seen = std::collections::HashSet::new();
        for block in &data.blocks {
            if !seen.insert(block.id) {
                return Err(format!("block id {} is used more than once", block.id));
            }
        }
        // Edits count on neighbouring runs to differ, and on merged cells to
        // be in order.
        let mut blocks = data.blocks;
        for block in &mut blocks {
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
            page: data.page,
            header_footer: data.header_footer,
            styles,
            lists: data.lists,
            images: data.images,
            tables,
            blocks: Blocks::new(blocks),
            ids: Ids::default(),
        };
        document.count_ids();
        for (_, paragraph) in document.paragraphs() {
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
