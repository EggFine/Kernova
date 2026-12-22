use crate::{BlockId, ImageId, ListId, SectionId, StoryId, StyleId, StyleKind, TableId};

/// Why an edit could not be made. A failed [`Document::edit`](crate::Document::edit)
/// leaves the document as it was.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum EditError {
    #[error("block {0} does not exist")]
    BlockNotFound(BlockId),
    #[error("block {0} is not a paragraph")]
    NotAParagraph(BlockId),
    #[error("offset {offset} is not a valid position in block {block}")]
    InvalidPosition { block: BlockId, offset: usize },
    #[error("story {0} does not exist, or cannot be removed")]
    StoryNotFound(StoryId),
    #[error("the range goes from one text of the document into another")]
    AcrossStories,
    #[error("style {0} does not exist")]
    UnknownStyle(StyleId),
    #[error("style {id} is not a {expected:?} style")]
    WrongStyleKind { id: StyleId, expected: StyleKind },
    #[error("list {0} does not exist")]
    UnknownList(ListId),
    #[error("image {0} does not exist")]
    UnknownImage(ImageId),
    #[error("table {0} does not exist")]
    UnknownTable(TableId),
    /// The edit would leave a table with a cell without paragraphs, with
    /// its paragraphs out of order or apart, or with an unusable grid.
    #[error("the change would break table {0}")]
    BrokenTable(TableId),
    #[error("{0} does not exist, or cannot end there")]
    UnknownSection(SectionId),
    #[error("a section can only end in the body of the document, outside tables")]
    NoSectionHere,
    #[error("only the body of the document can be commented on")]
    NoCommentHere,
    #[error("a table cannot be put inside another table")]
    TableInTable,
    #[error("list level {0} is deeper than the deepest level")]
    InvalidListLevel(u8),
    #[error("the document, and each text beside it, must keep at least one block")]
    LastBlock,
    #[error("the change does not match the current document")]
    Mismatch,
}
