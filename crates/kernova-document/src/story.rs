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

use crate::{
    Block, BlockContent, BlockId, Document, EditError, Paragraph, Position, Range, Run, Tx,
};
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

    /// The story that a block of this id starts, in whatever document has it.
    pub fn starting_at(block: BlockId) -> StoryId {
        StoryId(block)
    }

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

    /// The story a block is in, and which of the story's blocks it is.
    pub fn place_in_story(&self, block: BlockId) -> Option<(StoryId, usize)> {
        let story = self.story_of(block)?;
        let place = self.place_of(block)?;
        let first = story
            .start()
            .map_or(Some(0), |head| Some(self.place_of(head)? + 1))?;
        Some((story, place.checked_sub(first)?))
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
        let mut blocks = self.new_blocks(paragraphs, false)?;
        let head = self.new_block(BlockContent::Story(kind));
        let id = StoryId(head.id);
        blocks.insert(0, head);
        self.insert_blocks(Some(END), blocks)?;
        Ok(id)
    }

    /// Puts other paragraphs in a story, beside the body, in place of its
    /// own. Its first paragraph keeps its id.
    pub fn replace_story(
        &mut self,
        id: StoryId,
        paragraphs: Vec<Paragraph>,
    ) -> Result<(), EditError> {
        let blocks = self.doc().story(id).filter(|_| id != StoryId::BODY);
        let blocks = blocks.ok_or(EditError::StoryNotFound(id))?;
        let (mut old, mut tables) = (Vec::new(), Vec::new());
        for block in blocks {
            match block.as_paragraph().and_then(|paragraph| paragraph.cell) {
                Some(cell) if tables.contains(&cell.table) => {}
                Some(cell) => tables.push(cell.table),
                None => old.push(block.id),
            }
        }
        let last = blocks.last().map(|block| block.id);
        let mut new = paragraphs.into_iter();
        let first = new.next().unwrap_or_default();
        match old.first().copied() {
            Some(keep) => {
                self.update_paragraph(keep, |paragraph| *paragraph = first)?;
                self.insert_paragraphs(last, new.collect())?;
                old.remove(0);
            }
            None => {
                self.insert_paragraphs(last, std::iter::once(first).chain(new).collect())?;
            }
        }
        for table in tables {
            self.remove_table(table)?;
        }
        for id in old {
            self.remove_block(id)?;
        }
        Ok(())
    }

    /// Makes a story say `text`, each line a paragraph. The text that stays
    /// keeps its formatting, and what is new takes that of the text it is put
    /// at.
    pub fn rewrite_story(&mut self, id: StoryId, text: &str) -> Result<(), EditError> {
        let blocks = self.doc().story(id).filter(|_| id != StoryId::BODY);
        let blocks = blocks.ok_or(EditError::StoryNotFound(id))?;
        let old: Vec<(BlockId, &Paragraph)> = (blocks.iter())
            .filter_map(|block| Some((block.id, block.as_paragraph()?)))
            .collect();
        let lines: Vec<&str> = text.split('\n').collect();
        if old.iter().any(|(_, paragraph)| paragraph.cell.is_some()) {
            let lines = lines.into_iter().map(Paragraph::with_text);
            return self.replace_story(id, lines.collect());
        }
        let texts: Vec<(BlockId, String)> = (old.iter())
            .map(|(id, paragraph)| (*id, paragraph.text()))
            .collect();
        let like = |place: usize| {
            let paragraph = old[place.min(old.len() - 1)].1;
            Paragraph {
                runs: Vec::new(),
                comments: Default::default(),
                section: None,
                ..paragraph.clone()
            }
        };
        let same = |((_, old), new): &(&(BlockId, String), &&str)| old == *new;
        let first = texts.iter().zip(&lines).take_while(same).count();
        let last = texts[first..].iter().rev().zip(lines[first..].iter().rev());
        let last = last.take_while(same).count();
        let changed = &texts[first..texts.len() - last];
        let new = &lines[first..lines.len() - last];
        let paired = changed.len().min(new.len());
        let added: Vec<Paragraph> = (new[paired..].iter())
            .map(|line| like(first + paired).with_run(Run::new(*line)))
            .collect();
        for ((block, old), new) in changed.iter().zip(new) {
            self.rewrite_text(*block, old, new)?;
        }
        if !added.is_empty() {
            let after = (first + paired).checked_sub(1).map(|place| texts[place].0);
            self.insert_paragraphs(after.or(id.start()), added)?;
        }
        for (block, _) in &changed[paired..] {
            self.remove_block(*block)?;
        }
        Ok(())
    }

    /// Makes a paragraph with the text `old` have the text `new`, by the least
    /// change.
    fn rewrite_text(&mut self, block: BlockId, old: &str, new: &str) -> Result<(), EditError> {
        for (removed, added) in kernova_history::text_changes(old, new).into_iter().rev() {
            let at = |offset| Position::new(block, offset);
            self.insert_text(at(removed.end), &new[added])?;
            self.delete(Range::new(at(removed.start), at(removed.end)))?;
        }
        Ok(())
    }

    /// Removes a story with its text, and a comment from what it is on.
    pub fn remove_story(&mut self, id: StoryId) -> Result<(), EditError> {
        if self.doc().comment(id).is_some() {
            return self.remove_comment(id);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DocumentBuilder, Origin, Range, RequestId, RequestState, TableDef};

    fn text(blocks: &[Block]) -> Vec<String> {
        let paragraphs = blocks.iter().filter_map(Block::as_paragraph);
        paragraphs.map(Paragraph::text).collect()
    }

    /// A body of two paragraphs, a footnote and an empty comment.
    fn sample() -> (Document, StoryId, StoryId) {
        let mut builder = DocumentBuilder::default();
        let note = vec![Paragraph::with_text("脚注"), Paragraph::with_text("第二段")];
        let note = builder.add_story(StoryKind::Footnote, note);
        let comment = builder.add_story(StoryKind::Endnote, Vec::new());
        builder.push(Paragraph::with_text("正文"));
        builder.push(Paragraph::with_text("结尾"));
        (builder.build(), note, comment)
    }

    #[test]
    fn stories_stand_beside_the_body() {
        let (doc, note, comment) = sample();
        assert_eq!(doc.plain_text(), "正文\n结尾");
        let stories: Vec<_> = doc.stories().collect();
        assert_eq!(
            stories,
            [(note, StoryKind::Footnote), (comment, StoryKind::Endnote)]
        );
        assert_eq!(text(doc.story(note).unwrap()), ["脚注", "第二段"]);
        assert_eq!(text(doc.story(comment).unwrap()), [""]);
        assert_eq!(doc.story(StoryId::BODY), Some(doc.blocks()));

        let first = doc.story(note).unwrap()[0].id;
        assert_eq!(doc.story_of(first), Some(note));
        let second = doc.story(note).unwrap()[1].id;
        assert_eq!(doc.place_in_story(second), Some((note, 1)));
        let last = doc.blocks()[1].id;
        assert_eq!(doc.place_in_story(last), Some((StoryId::BODY, 1)));
        assert_eq!(doc.place_in_story(note.0), None);
        assert_eq!(doc.story_of(doc.start().block), Some(StoryId::BODY));
        // Not one of the body's blocks, but a paragraph like them.
        assert_eq!(doc.index_of(first), None);
        assert_eq!(doc.paragraph(first).unwrap().text(), "脚注");
        let end = doc.end();
        assert_eq!(doc.compare(Position::new(first, 0), end), None);
        // What starts a story is no block to the outside.
        assert_eq!(doc.story(StoryId(end.block)), None);
    }

    #[test]
    fn a_file_has_stories_only_if_the_document_does() {
        let (doc, note, _) = sample();
        let json = serde_json::to_value(&doc).unwrap();
        assert_eq!(json["stories"].as_array().unwrap().len(), 2);
        assert_eq!(json["stories"][0]["kind"], "footnote");
        assert_eq!(json["blocks"].as_array().unwrap().len(), 2);
        let back: Document = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(back, doc);

        // Ids are not given out twice, not even those of stories.
        let mut back = back;
        let (added, _) = back
            .edit(Origin::User, |tx| {
                tx.add_story(StoryKind::Header, Vec::new())
            })
            .unwrap();
        assert!(back.stories().filter(|(id, _)| *id == added).count() == 1);

        let mut same_id = json.clone();
        same_id["stories"][0]["blocks"][0]["id"] = json["blocks"][0]["id"].clone();
        assert!(serde_json::from_value::<Document>(same_id).is_err());
        let mut empty = json;
        empty["stories"][0]["blocks"] = serde_json::json!([]);
        assert!(serde_json::from_value::<Document>(empty).is_err());

        let plain = serde_json::to_value(Document::new()).unwrap();
        assert!(plain.get("stories").is_none());
        assert_ne!(note, StoryId::BODY);
    }

    #[test]
    fn a_story_is_edited_like_the_body() {
        let (mut doc, note, comment) = sample();
        let before = doc.clone();
        let [first, second] = [0, 1].map(|index| doc.story(note).unwrap()[index].id);
        let (_, tx) = doc
            .edit(Origin::User, |tx| {
                let at = tx.insert_text(Position::new(first, 6), "一")?;
                tx.split_block(at)?;
                tx.insert_paragraphs(note.start(), vec![Paragraph::with_text("最前")])?;
                let table = TableDef::new(1, 2, 100.0);
                tx.insert_table(Position::new(second, 0), table)?;
                tx.remove_block(second)
            })
            .unwrap();
        // The table ends the note, so a paragraph follows it.
        let story = doc.story(note).unwrap();
        assert_eq!(text(story), ["最前", "脚注一", "", "", "", ""]);
        assert!(story[5].as_paragraph().unwrap().cell.is_none());
        let table = story[4].as_paragraph().unwrap().cell.unwrap().table;
        assert_eq!(doc.table_blocks(table), None);
        let cell = doc.table(table).unwrap().cells(table).next().unwrap();
        assert_eq!(doc.cell_blocks(cell), [story[3].id]);
        assert_eq!(text(doc.story(comment).unwrap()), [""]);
        assert_eq!(text(doc.blocks()), ["正文", "结尾"]);

        let changes = tx.changes(&doc);
        assert!(changes.blocks.is_empty());
        assert!(changes.stories.iter().eq([&note]));
        doc.apply(&tx.inverted()).unwrap();
        assert_eq!(doc, before);
        doc.apply(&tx).unwrap();
        assert_eq!(text(doc.story(note).unwrap()).len(), 6);

        doc.edit(Origin::User, |tx| tx.remove_table(table)).unwrap();
        assert_eq!(text(doc.story(note).unwrap()), ["最前", "脚注一", "", ""]);
    }

    #[test]
    fn edits_stay_within_a_story() {
        let (mut doc, note, comment) = sample();
        let before = doc.clone();
        let start = doc.start();
        let [first, second] = [0, 1].map(|index| doc.story(note).unwrap()[index].id);
        let alone = doc.story(comment).unwrap()[0].id;
        let mut refused = |f: &dyn Fn(&mut Tx<'_>) -> Result<(), EditError>| {
            let result = doc.edit(Origin::User, |tx| f(tx));
            assert_eq!(doc, before);
            result.unwrap_err()
        };
        let across = Range::new(start, Position::new(first, 3));
        assert_eq!(
            refused(&|tx| tx.delete(across).map(drop)),
            EditError::AcrossStories
        );
        assert_eq!(
            refused(&|tx| tx.format_text(across, |props| props.bold = Some(true))),
            EditError::AcrossStories
        );
        assert_eq!(
            refused(&|tx| tx.move_blocks(second, second, None)),
            EditError::AcrossStories
        );
        assert_eq!(
            refused(&|tx| tx.move_blocks(start.block, start.block, Some(second))),
            EditError::AcrossStories
        );
        assert_eq!(refused(&|tx| tx.remove_block(alone)), EditError::LastBlock);
        for id in [note.0, END] {
            let _ = refused(&|tx| tx.remove_block(id));
            let at = Position::new(id, 0);
            let _ = refused(&|tx| tx.insert_text(at, "x").map(drop));
            let _ = refused(&|tx| tx.split_block(at).map(drop));
        }
        let new = || vec![Paragraph::new()];
        let _ = refused(&|tx| tx.insert_paragraphs(Some(END), new()).map(drop));
        assert_eq!(
            refused(&|tx| tx.remove_story(StoryId::BODY)),
            EditError::StoryNotFound(StoryId::BODY)
        );

        doc.edit(Origin::User, |tx| {
            tx.move_blocks(second, second, note.start())
        })
        .unwrap();
        assert_eq!(text(doc.story(note).unwrap()), ["第二段", "脚注"]);
    }

    #[test]
    fn a_removed_story_takes_along_what_is_put_in_it() {
        let (mut doc, note, _) = sample();
        let last = doc.story(note).unwrap()[1].id;
        let (_, removed) = doc.edit(Origin::User, |tx| tx.remove_story(note)).unwrap();
        assert!(removed.changes(&doc).stories.iter().eq([&note]));
        assert_eq!(doc.story(note), None);
        // The cursor that was in it goes to the body.
        let cursor = Position::new(last, 3);
        assert_eq!(removed.map_position(&doc, cursor), doc.start());

        doc.apply(&removed.inverted()).unwrap();
        let mut history = crate::History::default();
        let request = RequestId::new();
        history.record_for(request, {
            let new = vec![Paragraph::with_text("AI 的脚注")];
            let add = |tx: &mut Tx<'_>| tx.add_story(StoryKind::Footnote, new);
            doc.edit(Origin::Ai, add).unwrap().1
        });
        assert_eq!(history.request_state(request), RequestState::Ready);
        let (id, _) = doc.stories().next().unwrap();
        let last = doc.story(id).unwrap()[0].id;
        let add = |tx: &mut Tx<'_>| {
            tx.insert_paragraphs(Some(last), vec![Paragraph::with_text("我加的")])
        };
        history.record(doc.edit(Origin::User, add).unwrap().1);
        assert_eq!(history.request_state(request), RequestState::Covered);
    }

    #[test]
    fn a_rewritten_story_keeps_the_formatting_of_what_stays() {
        let bold = crate::RunProps {
            bold: Some(true),
            ..crate::RunProps::default()
        };
        let mut builder = Document::builder();
        builder.push(Paragraph::with_text("正文"));
        let line = Paragraph::with_text("请把").with_run(Run::styled("这里", bold.clone()));
        let line = line.with_run(Run::new("改一下"));
        let texts = vec![Paragraph::with_text("一"), line, Paragraph::with_text("三")];
        let note = builder.add_story(StoryKind::Footnote, texts);
        let mut doc = builder.build();
        let texts = |doc: &Document| -> Vec<String> {
            let blocks = doc.story(note).unwrap().iter();
            blocks
                .map(|block| block.as_paragraph().unwrap().text())
                .collect()
        };
        for lines in [
            vec!["一", "请把这里再改一下", "三"],
            vec!["一", "请把这里再改一下", "又一段", "还有", "三"],
            vec!["请把这里再改两下", "三"],
            vec![""],
            vec!["", "", "x"],
        ] {
            let before = doc.clone();
            let text = lines.join("\n");
            let (_, tx) = doc
                .edit(Origin::User, |tx| tx.rewrite_story(note, &text))
                .unwrap();
            assert_eq!(texts(&doc), lines);
            assert_eq!(doc.plain_text(), "正文");
            if lines.len() > 2 && lines[0] == "一" {
                let changed = doc.story(note).unwrap()[1].as_paragraph().unwrap();
                assert_eq!(changed.runs[1], Run::styled("这里再", bold.clone()));
                assert_eq!(changed.runs[2].text, "改一下");
            }
            let mut undone = doc.clone();
            undone.apply(&tx.inverted()).unwrap();
            assert_eq!(undone, before);
        }
    }
}
