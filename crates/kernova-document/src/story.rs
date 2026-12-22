//! Texts beside the body: headers and footers, notes, comments and text
//! boxes.
//!
//! Each is a [`story`](StoryId) of its own, a list of paragraphs that may
//! hold all the body may. They are edited like the body, by the ids of their
//! blocks, which no two blocks of a document share. What shows a story, such
//! as the mark of a footnote in the text, names it by its [`StoryId`].
//!
//! Inside, all stories stand in one list with the body: first the body, then
//! a block that ends it, then for each story a block that starts it and its
//! paragraphs. So a step that names the block it puts something after says
//! which story that is in, and steps need not know of stories at all.

use crate::{Block, BlockContent, BlockId, Document, EditError, Paragraph, Position, Tx};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Names a text of a document: its body, or one beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StoryId(pub(crate) BlockId);

/// What a story is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StoryKind {
    Header,
    Footer,
    Footnote,
    Endnote,
    Comment,
    TextBox,
}

/// The block that ends the body, before the first story. It is always there
/// and never saved.
pub(crate) const END: BlockId = BlockId(u64::MAX);

impl fmt::Display for StoryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self == StoryId::BODY {
            true => f.write_str("body"),
            false => write!(f, "s{}", self.0.0),
        }
    }
}

impl StoryId {
    /// The document's text.
    pub const BODY: StoryId = StoryId(END);

    /// What to give [`Tx::insert_paragraphs`](crate::Tx::insert_paragraphs)
    /// or [`Tx::move_blocks`](crate::Tx::move_blocks) to put something at
    /// the start of the story.
    pub fn start(self) -> Option<BlockId> {
        (self != StoryId::BODY).then_some(self.0)
    }
}

/// A story as a file holds it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct SavedStory {
    id: BlockId,
    kind: StoryKind,
    blocks: Vec<Block>,
}

impl SavedStory {
    /// The stories among blocks that follow the body.
    pub(crate) fn all_of(blocks: &[Block]) -> Vec<SavedStory> {
        let mut stories: Vec<SavedStory> = Vec::new();
        for block in blocks {
            match (&block.content, stories.last_mut()) {
                (BlockContent::Story(kind), _) => stories.push(SavedStory {
                    id: block.id,
                    kind: *kind,
                    blocks: Vec::new(),
                }),
                (BlockContent::Paragraph(_), Some(story)) => story.blocks.push(block.clone()),
                _ => {}
            }
        }
        stories
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// The blocks a story is among the others.
    pub(crate) fn into_blocks(self) -> impl Iterator<Item = Block> {
        let head = Block {
            id: self.id,
            content: BlockContent::Story(self.kind),
        };
        std::iter::once(head).chain(self.blocks)
    }
}

impl Block {
    /// Whether it starts a story, or ends the body.
    pub(crate) fn is_boundary(&self) -> bool {
        self.as_paragraph().is_none()
    }
}

impl Document {
    /// The stories beside the body, with what each is.
    pub fn stories(&self) -> impl Iterator<Item = (StoryId, StoryKind)> {
        let beside = &self.all_blocks()[self.blocks().len()..];
        beside.iter().filter_map(|block| match block.content {
            BlockContent::Story(kind) => Some((StoryId(block.id), kind)),
            _ => None,
        })
    }

    /// The blocks of a story, or of the body.
    pub fn story(&self, id: StoryId) -> Option<&[Block]> {
        if id == StoryId::BODY {
            return Some(self.blocks());
        }
        let start = self.place_of(id.0)? + 1;
        let is_story = matches!(self.all_blocks()[start - 1].content, BlockContent::Story(_));
        is_story.then(|| &self.all_blocks()[start..self.story_end(start)])
    }

    /// The story a block is in.
    pub fn story_of(&self, block: BlockId) -> Option<StoryId> {
        let place = self.place_of(block)?;
        if place < self.blocks().len() {
            return Some(StoryId::BODY);
        }
        let before = self.all_blocks()[..place].iter().rev();
        let head = before
            .take_while(|block| block.id != END)
            .find(|block| block.is_boundary())?;
        Some(StoryId(head.id))
    }

    /// Where the story that has the block at `place` ends among all blocks.
    pub(crate) fn story_end(&self, place: usize) -> usize {
        let after = &self.all_blocks()[place..];
        let len = after.iter().position(Block::is_boundary);
        place + len.unwrap_or(after.len())
    }

    /// The start of the paragraph after a block, or of the first one. If
    /// none follows in its story, the end of the block's, or of the body if
    /// it is none.
    pub(crate) fn place_after(&self, before: Option<BlockId>) -> Position {
        let place = before.and_then(|id| self.place_of(id));
        let next = self.all_blocks().get(place.map_or(0, |place| place + 1));
        if let Some(next) = next.filter(|block| !block.is_boundary()) {
            return Position::new(next.id, 0);
        }
        let last = before.and_then(|id| Some((id, self.paragraph(id)?)));
        last.map_or(self.end(), |(id, last)| Position::new(id, last.len()))
    }

    /// Whether a block is the only one of its story, which must stay.
    pub(crate) fn is_alone(&self, place: usize) -> bool {
        let blocks = self.all_blocks();
        let starts = place == 0 || blocks[place - 1].is_boundary();
        starts && self.story_end(place) == place + 1
    }
}

impl Tx<'_> {
    /// Adds a story with these paragraphs, or an empty one, and returns its
    /// id, for the text that shows it to name.
    pub fn add_story(
        &mut self,
        kind: StoryKind,
        paragraphs: Vec<Paragraph>,
    ) -> Result<StoryId, EditError> {
        let mut paragraphs = paragraphs;
        if paragraphs.is_empty() {
            paragraphs.push(Paragraph::new());
        }
        let mut blocks = self.new_blocks(paragraphs)?;
        let head = self.new_block(BlockContent::Story(kind));
        let id = StoryId(head.id);
        blocks.insert(0, head);
        self.insert_blocks(Some(END), blocks)?;
        Ok(id)
    }

    /// Removes a story with its text.
    pub fn remove_story(&mut self, id: StoryId) -> Result<(), EditError> {
        let place = self.doc().place_of(id.0);
        match (place, self.doc().story(id)) {
            (Some(head), Some(blocks)) if id != StoryId::BODY => {
                let end = head + 1 + blocks.len();
                self.delete_blocks(head..end)
            }
            _ => Err(EditError::StoryNotFound(id)),
        }
    }
}
