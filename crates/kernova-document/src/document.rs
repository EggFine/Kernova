use crate::{
    BlockId, EditError, ImageData, ImageId, ListDef, ListId, MAX_LIST_LEVEL, PageSetup, Paragraph,
    ParagraphProps, RunProps, Style, StyleId, StyleKind, Styles,
};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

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

/// What a block holds. Paragraphs for now; tables and images come later.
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
    styles: Styles,
    lists: BTreeMap<ListId, ListDef>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    images: BTreeMap<ImageId, ImageData>,
    blocks: Vec<Block>,
    #[serde(skip)]
    next_block_id: u64,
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

    /// The document without the pictures no paragraph shows, which an undo
    /// may have left behind: what a file should hold.
    pub fn without_unused_images(&self) -> Document {
        let used = self.referenced_images();
        let mut doc = self.clone();
        doc.images.retain(|id, _| used.contains(id));
        doc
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
        &self.blocks
    }

    /// Index of the block in [`Document::blocks`].
    pub fn index_of(&self, id: BlockId) -> Option<usize> {
        self.blocks.iter().position(|block| block.id == id)
    }

    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.blocks.iter().find(|block| block.id == id)
    }

    pub fn paragraph(&self, id: BlockId) -> Option<&Paragraph> {
        self.block(id).and_then(Block::as_paragraph)
    }

    /// Iterates over the paragraphs with their ids.
    pub fn paragraphs(&self) -> impl Iterator<Item = (BlockId, &Paragraph)> {
        self.blocks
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
        Position::new(self.blocks[0].id, 0)
    }

    /// The position after the last character.
    pub fn end(&self) -> Position {
        let last = self
            .blocks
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
            self.blocks[start_index + 1..end_index]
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
                let missing = if self.index_of(range.start.block).is_none() {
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
        let paragraph = self.blocks[index]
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
        for run in &paragraph.runs {
            if let Some(style) = &run.props.style {
                self.validate_style(style, StyleKind::Character)?;
            }
        }
        if let Some(list) = paragraph.list {
            if !self.lists.contains_key(&list.list) {
                return Err(EditError::UnknownList(list.list));
            }
            if list.level > MAX_LIST_LEVEL {
                return Err(EditError::InvalidListLevel(list.level));
            }
        }
        if let Some((_, image)) = paragraph
            .images()
            .find(|(_, image)| !self.images.contains_key(&image.image))
        {
            return Err(EditError::UnknownImage(image.image));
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

    pub(crate) fn alloc_block_id(&mut self) -> BlockId {
        let id = BlockId(self.next_block_id);
        self.next_block_id += 1;
        id
    }

    pub(crate) fn next_list_id(&self) -> ListId {
        ListId(self.lists.keys().next_back().map_or(1, |id| id.0 + 1))
    }

    pub(crate) fn next_image_id(&self) -> ImageId {
        ImageId(self.images.keys().next_back().map_or(1, |id| id.0 + 1))
    }

    pub(crate) fn set_image_raw(&mut self, id: ImageId, image: Option<ImageData>) {
        match image {
            Some(image) => {
                self.images.insert(id, image);
            }
            None => {
                self.images.remove(&id);
            }
        }
    }

    pub(crate) fn blocks_mut(&mut self) -> &mut Vec<Block> {
        &mut self.blocks
    }

    pub(crate) fn note_block_id(&mut self, id: BlockId) {
        self.next_block_id = self.next_block_id.max(id.0 + 1);
    }

    pub(crate) fn set_page_raw(&mut self, page: PageSetup) {
        self.page = page;
    }

    pub(crate) fn set_meta_raw(&mut self, meta: Metadata) {
        self.meta = meta;
    }

    pub(crate) fn set_style_raw(&mut self, id: &StyleId, style: Option<Style>) {
        match style {
            Some(style) => {
                self.styles.insert(style);
            }
            None => {
                self.styles.remove(id);
            }
        }
    }

    pub(crate) fn set_list_raw(&mut self, id: ListId, list: Option<ListDef>) {
        match list {
            Some(list) => {
                self.lists.insert(id, list);
            }
            None => {
                self.lists.remove(&id);
            }
        }
    }
}

/// Documents are equal when their content is; the id counter is not part of
/// it.
impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        self.meta == other.meta
            && self.page == other.page
            && self.styles == other.styles
            && self.lists == other.lists
            && self.images == other.images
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
/// a style or list that a paragraph names but the builder lacks is added, and
/// an empty document gets one empty paragraph.
#[derive(Clone, Debug, Default)]
pub struct DocumentBuilder {
    pub meta: Metadata,
    pub page: PageSetup,
    pub styles: Styles,
    pub lists: BTreeMap<ListId, ListDef>,
    pub images: BTreeMap<ImageId, ImageData>,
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
        let blocks: Vec<Block> = paragraphs
            .into_iter()
            .zip(1..)
            .map(|(paragraph, id)| Block {
                id: BlockId(id),
                content: BlockContent::Paragraph(paragraph),
            })
            .collect();
        Document {
            meta: self.meta,
            page: self.page,
            styles,
            lists,
            images,
            next_block_id: blocks.len() as u64 + 1,
            blocks,
        }
    }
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
    styles: Styles,
    #[serde(default)]
    lists: BTreeMap<ListId, ListDef>,
    #[serde(default)]
    images: BTreeMap<ImageId, ImageData>,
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
        let next_block_id = data.blocks.iter().map(|b| b.id.0).max().unwrap_or(0) + 1;
        let document = Document {
            meta: data.meta,
            page: data.page,
            styles: data.styles,
            lists: data.lists,
            images: data.images,
            blocks: data.blocks,
            next_block_id,
        };
        for (_, paragraph) in document.paragraphs() {
            document
                .validate_paragraph(paragraph)
                .map_err(|error| error.to_string())?;
        }
        Ok(document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ListRef, Run};

    #[test]
    fn new_document_has_one_empty_paragraph() {
        let doc = Document::new();
        assert_eq!(doc.blocks().len(), 1);
        assert_eq!(doc.start(), doc.end());
        assert_eq!(doc.plain_text(), "");
        assert!(doc.styles().contains(&StyleId::heading(1)));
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
