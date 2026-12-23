//! Comments on the text.
//!
//! The text of a comment is a [story](StoryId) beside the body, and what it
//! is on names it: each stretch of text has the ids of the comments on it
//! ([`RunProps::comments`]). So a comment stays on its text whatever is typed
//! or removed around it, moves with it, and goes when it does. A paragraph
//! without text has the comments on it itself.
//!
//! The first comment of a thread is the one the text names. Replies name
//! that one ([`Comment::reply_to`]) and are in the order of their ids.
//!
//! [`RunProps::comments`]: crate::RunProps::comments

use crate::step::{Part, Setting, Step};
use crate::{
    Attribute, Block, BlockId, Change, CommentAttribute, Document, EditError, Paragraph,
    ParagraphAttribute, Position, Range, Run, RunAttribute, Stamp, StoryId, StoryKind, Style,
    StyleId, Tx,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Who wrote a comment, when, and whether it is dealt with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    #[serde(flatten)]
    pub by: Stamp,
    /// The writer's initials, for where there is no room for the name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub initials: String,
    /// The first comment of the thread, if this one is not it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<StoryId>,
    /// Whether the thread is resolved. It is said of its first comment.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
}

impl Comment {
    /// A comment by someone, with the initials their name gives.
    pub fn new(by: Stamp) -> Self {
        Comment {
            initials: by.author.initials(),
            by,
            reply_to: None,
            done: false,
        }
    }
}

/// The comments on a stretch of text: those that start threads.
///
/// Nearly all text has none, so that takes next to no room.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct CommentMarks(Option<Box<Marks>>);

/// Ids in order, at least one.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Marks(Vec<StoryId>);

impl CommentMarks {
    fn ids(&self) -> &[StoryId] {
        self.0.as_ref().map_or(&[], |marks| &marks.0)
    }

    fn change(&mut self, f: impl FnOnce(&mut Vec<StoryId>)) {
        let mut ids = self.0.take().map_or(Vec::new(), |marks| marks.0);
        f(&mut ids);
        self.0 = (!ids.is_empty()).then(|| Box::new(Marks(ids)));
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub fn contains(&self, id: StoryId) -> bool {
        self.ids().binary_search(&id).is_ok()
    }

    /// The comments, in the order of their ids.
    pub fn iter(&self) -> impl Iterator<Item = StoryId> + '_ {
        self.ids().iter().copied()
    }

    pub fn insert(&mut self, id: StoryId) {
        if let Err(place) = self.ids().binary_search(&id) {
            self.change(|ids| ids.insert(place, id));
        }
    }

    pub fn remove(&mut self, id: StoryId) {
        self.retain(|other| other != id);
    }

    /// Leaves only those that `kept` says yes to.
    pub fn retain(&mut self, kept: impl Fn(StoryId) -> bool) {
        if !self.is_empty() {
            self.change(|ids| ids.retain(|id| kept(*id)));
        }
    }

    /// Leaves only those that are among `others` too.
    pub fn keep(&mut self, others: &CommentMarks) {
        self.retain(|id| others.contains(id));
    }
}

impl std::fmt::Debug for CommentMarks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.ids().fmt(f)
    }
}

impl Serialize for CommentMarks {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.ids().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for CommentMarks {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Vec::<StoryId>::deserialize(deserializer)?
            .into_iter()
            .collect())
    }
}

impl FromIterator<StoryId> for CommentMarks {
    fn from_iter<T: IntoIterator<Item = StoryId>>(ids: T) -> Self {
        let mut marks = CommentMarks::default();
        ids.into_iter().for_each(|id| marks.insert(id));
        marks
    }
}

/// Whether one comment is on a stretch of text. Each is a setting of its
/// own, so that two people can comment on the same text at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommentMark {
    pub comment: StoryId,
    pub is_on: bool,
}

impl Attribute for CommentMark {
    type Owner = CommentMarks;

    fn compare(old: &CommentMarks, new: &CommentMarks, changes: &mut Vec<Change<Self>>) {
        let all: BTreeSet<StoryId> = old.iter().chain(new.iter()).collect();
        for comment in all {
            let mark = |marks: &CommentMarks| CommentMark {
                comment,
                is_on: marks.contains(comment),
            };
            if mark(old) != mark(new) {
                changes.push(Change::new(mark(old), mark(new)));
            }
        }
    }

    fn of(&self, owner: &CommentMarks) -> Self {
        CommentMark {
            is_on: owner.contains(self.comment),
            ..*self
        }
    }

    fn put(&self, owner: &mut CommentMarks) {
        match self.is_on {
            true => owner.insert(self.comment),
            false => owner.remove(self.comment),
        }
    }

    fn is_same_setting(&self, other: &Self) -> bool {
        self.comment == other.comment
    }
}

/// A comment with its replies, and what it is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentThread {
    /// The first comment.
    pub id: StoryId,
    /// From the first character it is on to the last. There may be some in
    /// between it is not on.
    pub on: Range,
    pub replies: Vec<StoryId>,
}

impl CommentThread {
    /// The first comment and its replies.
    pub fn comments(&self) -> impl Iterator<Item = StoryId> + '_ {
        std::iter::once(self.id).chain(self.replies.iter().copied())
    }
}

/// A thread copied with the text it is on, to go with it wherever it is
/// pasted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CopiedThread {
    /// What the copied text names it by.
    pub id: StoryId,
    /// The first comment and its replies, each with its text.
    pub comments: Vec<(Comment, Vec<Paragraph>)>,
}

impl Paragraph {
    /// The comments on it, each with the stretch from the first character it
    /// is on to the last, in the order they start in.
    pub fn comment_ranges(&self) -> Vec<(StoryId, std::ops::Range<usize>)> {
        let mut ranges: Vec<(StoryId, std::ops::Range<usize>)> = Vec::new();
        let len = self.len();
        ranges.extend(self.comments.iter().map(|id| (id, 0..len)));
        let mut start = 0;
        for run in &self.runs {
            let end = start + run.text.len();
            for id in run.props.comments.iter() {
                match ranges.iter_mut().find(|(other, _)| *other == id) {
                    Some((_, range)) => range.end = range.end.max(end),
                    None => ranges.push((id, start..end)),
                }
            }
            start = end;
        }
        ranges
    }

    /// Whether any comment is on it.
    pub fn has_comments(&self) -> bool {
        !self.comments.is_empty() || self.runs.iter().any(|run| !run.props.comments.is_empty())
    }

    /// Leaves only the comments that `kept` says yes to.
    pub fn retain_comments(&mut self, kept: impl Fn(StoryId) -> bool) {
        if !self.has_comments() {
            return;
        }
        let marks = self.runs.iter_mut().map(|run| &mut run.props.comments);
        for marks in marks.chain([&mut self.comments]) {
            marks.retain(&kept);
        }
        self.normalize();
    }

    /// The character a comment made at `offset` is on: the one before it, or
    /// the one after it at the start. None if there is no text.
    fn character_at(&self, offset: usize) -> std::ops::Range<usize> {
        let text = self.text();
        let len = |c: Option<char>| c.map_or(0, char::len_utf8);
        match len(text[..offset].chars().next_back()) {
            0 => 0..len(text.chars().next()),
            before => offset - before..offset,
        }
    }

    /// Puts a comment on the character before `offset`, or after it at the
    /// start, or on the paragraph as a whole if it has no text.
    pub fn comment_at(&mut self, offset: usize, comment: StoryId) {
        let on = self.character_at(offset);
        match on.is_empty() {
            true => self.comments.insert(comment),
            false => self.format(on, |props| props.comments.insert(comment)),
        }
    }

    /// Puts the comments on `old` on this paragraph, which is to take its
    /// place: on the text that stayed the same, or on all of it for one none
    /// of whose text did. It loses any it has.
    pub fn take_comments_of(&mut self, old: &Paragraph) {
        self.retain_comments(|_| false);
        self.comments = old.comments.clone();
        if !old.has_comments() {
            return;
        }
        let kept = kernova_history::kept_text(&old.text(), &self.text());
        for (id, _) in old.comment_ranges() {
            let mut on: Vec<std::ops::Range<usize>> = Vec::new();
            let mut start = 0;
            for run in &old.runs {
                let end = start + run.text.len();
                if run.props.comments.contains(id) {
                    for (from, to) in &kept {
                        // Where both are the same, `to` is as long as `from`.
                        let (first, last) = (from.start.max(start), from.end.min(end));
                        if first < last {
                            let moved = |at: usize| at - from.start + to.start;
                            on.push(moved(first)..moved(last));
                        }
                    }
                }
                start = end;
            }
            if old.comments.contains(id) {
                continue;
            }
            match (on.first(), on.last()) {
                // What was put in between is on it too.
                (Some(first), Some(last)) => {
                    let all = first.start..last.end;
                    self.format(all, |props| props.comments.insert(id));
                }
                _ if self.is_empty() => self.comments.insert(id),
                _ => self.format(0..self.len(), |props| props.comments.insert(id)),
            }
        }
        self.normalize();
    }
}

impl Document {
    /// The comments on the body, in the order of what they are on.
    pub fn comment_threads(&self) -> Vec<CommentThread> {
        if self.comments().is_empty() {
            return Vec::new();
        }
        let marked = self.paragraphs();
        let marked = marked.filter(|(_, paragraph)| paragraph.has_comments());
        self.comment_threads_in(
            marked.map(|(block, paragraph)| (block, paragraph.comment_ranges())),
        )
    }

    /// The comments, from what is on each block of the body, in order, as
    /// [`Paragraph::comment_ranges`] says it. For one who keeps that.
    pub fn comment_threads_in<R: AsRef<[(StoryId, std::ops::Range<usize>)]>>(
        &self,
        blocks: impl IntoIterator<Item = (BlockId, R)>,
    ) -> Vec<CommentThread> {
        let mut threads: Vec<CommentThread> = Vec::new();
        let mut places: BTreeMap<StoryId, usize> = BTreeMap::new();
        for (block, ranges) in blocks {
            for (id, range) in ranges.as_ref() {
                let end = Position::new(block, range.end);
                if let Some(place) = places.get(id) {
                    threads[*place].on.end = end;
                } else if self.starts_thread(*id) {
                    let id = *id;
                    places.insert(id, threads.len());
                    threads.push(CommentThread {
                        id,
                        on: Range::new(Position::new(block, range.start), end),
                        replies: Vec::new(),
                    });
                }
            }
        }
        for (id, comment) in self.comments() {
            let thread = comment.reply_to.and_then(|first| places.get(&first));
            if let Some(place) = thread.filter(|_| self.story(*id).is_some()) {
                threads[*place].replies.push(*id);
            }
        }
        threads
    }

    /// The threads on text that was copied from this document.
    pub fn copy_comments(&self, fragment: &[Paragraph]) -> Vec<CopiedThread> {
        let marked = fragment.iter().flat_map(Paragraph::comment_ranges);
        let ids: BTreeSet<StoryId> = marked.map(|(id, _)| id).collect();
        if ids.is_empty() {
            return Vec::new();
        }
        let copy = |id: StoryId| {
            let texts = self.story(id)?.iter().filter_map(Block::as_paragraph);
            Some((self.comment(id)?.clone(), texts.cloned().collect()))
        };
        let threads = self.comment_threads().into_iter();
        let threads = threads.filter(|thread| ids.contains(&thread.id));
        let threads = threads.map(|thread| CopiedThread {
            id: thread.id,
            comments: thread.comments().filter_map(copy).collect(),
        });
        threads.collect()
    }

    /// Whether text that names a comment is commented on: it is there, and
    /// no reply.
    pub fn starts_thread(&self, id: StoryId) -> bool {
        self.comment(id)
            .is_some_and(|comment| comment.reply_to.is_none())
            && self.story(id).is_some()
    }

    /// The comments no text has and that reply to none that some has. An
    /// edit takes them away with the text they were on, but two edits made
    /// at once may leave some.
    pub fn loose_comments(&self) -> Vec<StoryId> {
        if self.comments().is_empty() {
            return Vec::new();
        }
        let threads = self.comment_threads();
        let shown: BTreeSet<StoryId> = threads.iter().flat_map(CommentThread::comments).collect();
        let all = self.comments().keys().copied();
        all.filter(|id| !shown.contains(id)).collect()
    }

    /// Whether all is as edits leave it: every comment has its text and is on
    /// some, or replies to one that is, and no text names another.
    pub(crate) fn has_settled_comments(&self) -> bool {
        let text_only = |(id, kind)| kind == StoryKind::Comment && self.comment(id).is_none();
        let names_none = |(_, paragraph): (BlockId, &Paragraph)| {
            let mut named = paragraph.comment_ranges().into_iter();
            named.all(|(id, _)| self.starts_thread(id))
        };
        self.loose_comments().is_empty()
            && !self.stories().any(text_only)
            && self.all_paragraphs().all(names_none)
    }

    /// Leaves out what a file says of comments that are not there.
    pub(crate) fn repair_comments(&mut self) {
        let texts: BTreeSet<StoryId> = self
            .stories()
            .filter(|(_, kind)| *kind == StoryKind::Comment)
            .map(|(id, _)| id)
            .collect();
        self.comments_mut().retain(|id, _| texts.contains(id));
        let all = self.comments().keys().copied();
        let first: BTreeSet<StoryId> = all.filter(|id| self.starts_thread(*id)).collect();
        let body = self.blocks().len();
        for (place, block) in self.all_blocks_mut().iter_mut().enumerate() {
            if let Some(paragraph) = block.as_paragraph_mut() {
                // Only the body is commented on.
                paragraph.retain_comments(|id| place < body && first.contains(&id));
            }
        }
        for id in self.loose_comments() {
            self.comments_mut().remove(&id);
        }
        for id in texts {
            if self.comment(id).is_none() {
                self.take_story(id);
            }
        }
    }
}

fn is_on_runs(runs: &[Run], id: StoryId) -> bool {
    runs.iter().any(|run| run.props.comments.contains(id))
}

/// The style of the text of comments.
fn comment_style() -> Style {
    let mut style = Style::paragraph(StyleId::COMMENT_TEXT, "annotation text");
    style.based_on = Some(StyleId::NORMAL);
    style.run.font_size = Some(10.0);
    style
}

impl Tx<'_> {
    /// Comments on a range of the body, and returns the comment. A range
    /// without text is on the character before it, or after it at a
    /// paragraph's start, or on the paragraph if it has none.
    pub fn add_comment(
        &mut self,
        on: Range,
        comment: Comment,
        paragraphs: Vec<Paragraph>,
    ) -> Result<StoryId, EditError> {
        let (start, end) = self.doc().ordered(on)?;
        if self.doc().story_of(start.block) != Some(StoryId::BODY) {
            return Err(EditError::NoCommentHere);
        }
        let comment = Comment {
            reply_to: None,
            ..comment
        };
        let id = self.put_comment(comment, paragraphs)?;
        let (_, paragraph) = self.doc().checked(start)?;
        let range = match start == end {
            false => Range::new(start, end),
            true => {
                let on = paragraph.character_at(start.offset);
                let at = |offset| Position::new(start.block, offset);
                Range::new(at(on.start), at(on.end))
            }
        };
        self.format_text(range, |props| props.comments.insert(id))?;
        if self.on_no_text(range) {
            self.mark_paragraph(range.start.block, id)?;
        }
        Ok(id)
    }

    /// Inserts a [fragment](Self::insert_fragment) that was copied with the
    /// threads on it. They are new threads, with the same comments.
    pub fn insert_fragment_with_comments(
        &mut self,
        at: Position,
        mut fragment: Vec<Paragraph>,
        threads: Vec<CopiedThread>,
    ) -> Result<Position, EditError> {
        let in_body = self.doc().story_of(at.block) == Some(StoryId::BODY);
        let mut ids: BTreeMap<StoryId, StoryId> = BTreeMap::new();
        for thread in threads.into_iter().filter(|_| in_body) {
            let mut comments = thread.comments.into_iter();
            let mut named = fragment.iter().flat_map(Paragraph::comment_ranges);
            if !named.any(|(id, _)| id == thread.id) {
                continue;
            }
            let Some((first, texts)) = comments.next() else {
                continue;
            };
            let first = Comment {
                reply_to: None,
                ..first
            };
            let first = self.put_comment(first, self.known_texts(texts))?;
            for (reply, texts) in comments {
                self.reply_to_comment(first, reply, self.known_texts(texts))?;
            }
            ids.insert(thread.id, first);
        }
        for paragraph in &mut fragment {
            let marks = paragraph.runs.iter_mut().map(|run| &mut run.props.comments);
            for marks in marks.chain([&mut paragraph.comments]) {
                let named = marks.iter().filter_map(|id| ids.get(&id).copied());
                *marks = named.collect();
            }
            paragraph.normalize();
        }
        self.insert_fragment(at, fragment)
    }

    /// Texts from another document without what only that one has: pictures,
    /// lists, tables and styles this one lacks.
    fn known_texts(&self, mut texts: Vec<Paragraph>) -> Vec<Paragraph> {
        let styles = self.doc().styles();
        for paragraph in &mut texts {
            if !styles.contains(&paragraph.style) {
                paragraph.style = StyleId::NORMAL;
            }
            paragraph.cell = None;
            paragraph.section = None;
            paragraph.list = (paragraph.list).filter(|list| self.doc().list(list.list).is_some());
            paragraph.runs.retain(|run| run.props.image.is_none());
            for run in &mut paragraph.runs {
                let style = run.props.style.take();
                run.props.style = style.filter(|style| styles.contains(style));
            }
        }
        texts
    }

    /// Whether a range has no text at all.
    fn on_no_text(&self, range: Range) -> bool {
        let fragment = self.doc().copy_fragment(range).unwrap_or_default();
        fragment.iter().all(Paragraph::is_empty)
    }

    /// Puts a comment on a paragraph as a whole.
    fn mark_paragraph(&mut self, block: BlockId, comment: StoryId) -> Result<(), EditError> {
        let mark = |is_on| ParagraphAttribute::Comment(CommentMark { comment, is_on });
        let change = Change::new(mark(false), mark(true));
        self.push(Step::Set(Setting::Paragraph(block, change)))
    }

    /// Adds a reply to a thread, whichever of its comments is given, and
    /// returns it.
    pub fn reply_to_comment(
        &mut self,
        to: StoryId,
        comment: Comment,
        paragraphs: Vec<Paragraph>,
    ) -> Result<StoryId, EditError> {
        let first = self.first_comment(to)?;
        let comment = Comment {
            reply_to: Some(first),
            done: false,
            ..comment
        };
        self.put_comment(comment, paragraphs)
    }

    /// The first comment of the thread one is in.
    fn first_comment(&self, id: StoryId) -> Result<StoryId, EditError> {
        let comment = self.doc().comment(id);
        let comment = comment.ok_or(EditError::StoryNotFound(id))?;
        Ok(comment.reply_to.unwrap_or(id))
    }

    /// Adds a comment that nothing names yet. Paragraphs in no style of
    /// their own get that of comments, which the document gets if it lacks
    /// it.
    fn put_comment(
        &mut self,
        comment: Comment,
        mut paragraphs: Vec<Paragraph>,
    ) -> Result<StoryId, EditError> {
        if paragraphs.is_empty() {
            paragraphs.push(Paragraph::new());
        }
        let style = comment_style();
        for paragraph in &mut paragraphs {
            if paragraph.style == StyleId::NORMAL {
                paragraph.style = style.id.clone();
            }
        }
        let is_used = paragraphs
            .iter()
            .any(|paragraph| paragraph.style == style.id);
        if is_used && !self.doc().styles().contains(&style.id) {
            self.set_style(style)?;
        }
        let id = self.add_story(StoryKind::Comment, paragraphs)?;
        self.push(Step::Add(Box::new(Part::Comment(id, comment))))?;
        Ok(id)
    }

    /// Changes what is said of a comment, such as whether it is dealt with.
    pub fn update_comment(
        &mut self,
        id: StoryId,
        f: impl FnOnce(&mut Comment),
    ) -> Result<(), EditError> {
        let old = self.doc().comment(id);
        let old = old.ok_or(EditError::StoryNotFound(id))?;
        let mut comment = old.clone();
        f(&mut comment);
        let changes = CommentAttribute::changes(old, &comment);
        self.set_all(changes, |change| Setting::Comment(id, change))
    }

    /// Removes a comment: a whole thread with its first one, or a reply
    /// alone.
    pub fn remove_comment(&mut self, id: StoryId) -> Result<(), EditError> {
        if self.doc().comment(id).is_none() {
            return Err(EditError::StoryNotFound(id));
        }
        let marked = self.doc().paragraphs();
        let marked = marked.filter(|(_, paragraph)| paragraph.has_comments());
        let marked: Vec<BlockId> = marked.map(|(block, _)| block).collect();
        for block in marked {
            self.unmark(block, id)?;
        }
        self.forget_comments([id].into())
    }

    /// Removes comments nothing is to name any more, with the replies to
    /// them.
    fn forget_comments(&mut self, ids: BTreeSet<StoryId>) -> Result<(), EditError> {
        let gone: Vec<(StoryId, Comment)> = self
            .doc()
            .comments()
            .iter()
            .filter(|(id, comment)| {
                ids.contains(id) || comment.reply_to.is_some_and(|first| ids.contains(&first))
            })
            .map(|(id, comment)| (*id, comment.clone()))
            .collect();
        for (id, comment) in gone {
            self.push(Step::Remove(Box::new(Part::Comment(id, comment))))?;
            if self.doc().story(id).is_some() {
                self.remove_story(id)?;
            }
        }
        Ok(())
    }

    /// Removes the comments whose text the edit took away, all of it.
    pub(crate) fn drop_loose_comments(&mut self) -> Result<(), EditError> {
        if self.doc().comments().is_empty() {
            return Ok(());
        }
        let mut lost: BTreeSet<StoryId> = BTreeSet::new();
        for step in self.steps() {
            step.comments_taken(&mut lost);
        }
        if lost.is_empty() {
            return Ok(());
        }
        for (_, paragraph) in self.doc().paragraphs() {
            if paragraph.has_comments() {
                for (id, _) in paragraph.comment_ranges() {
                    lost.remove(&id);
                }
            }
        }
        self.forget_comments(lost)
    }

    /// Puts right what two edits made at once may leave of comments, such as
    /// one that removed a comment and one that replied to it.
    pub(crate) fn settle_comments(&mut self) -> Result<(), EditError> {
        self.forget_comments(self.doc().loose_comments().into_iter().collect())?;
        let texts = self
            .doc()
            .stories()
            .filter(|(id, kind)| *kind == StoryKind::Comment && self.doc().comment(*id).is_none());
        let texts: Vec<StoryId> = texts.map(|(id, _)| id).collect();
        for id in texts {
            self.remove_story(id)?;
        }
        let mut unknown: Vec<(BlockId, StoryId)> = Vec::new();
        for (block, paragraph) in self.doc().all_paragraphs() {
            let named = paragraph.comment_ranges().into_iter();
            let named = named.filter(|(id, _)| !self.doc().starts_thread(*id));
            unknown.extend(named.map(|(id, _)| (block, id)));
        }
        for (block, id) in unknown {
            self.unmark(block, id)?;
        }
        Ok(())
    }

    /// Takes a comment off a paragraph and its text.
    fn unmark(&mut self, block: BlockId, comment: StoryId) -> Result<(), EditError> {
        let Some(paragraph) = self.doc().paragraph(block) else {
            return Ok(());
        };
        let (len, whole) = (paragraph.len(), paragraph.comments.contains(comment));
        let all = Range::new(Position::new(block, 0), Position::new(block, len));
        self.format_text(all, |props| props.comments.remove(comment))?;
        if !whole {
            return Ok(());
        }
        let mark = |is_on| ParagraphAttribute::Comment(CommentMark { comment, is_on });
        let change = Change::new(mark(true), mark(false));
        self.push(Step::Set(Setting::Paragraph(block, change)))
    }

    /// Takes comments away that are not in the document, from text that is
    /// to go into it, or all of them if it does not go into the body.
    pub(crate) fn drop_unknown_comments(&self, paragraph: &mut Paragraph, in_body: bool) {
        paragraph.retain_comments(|id| in_body && self.doc().starts_thread(id));
    }
}

impl Step {
    /// Whether it puts a comment on some text, or puts text in that has it.
    fn puts_comment(&self, id: StoryId) -> bool {
        let on = CommentMark {
            comment: id,
            is_on: true,
        };
        let has = |paragraph: &Paragraph| {
            paragraph.comments.contains(id) || is_on_runs(&paragraph.runs, id)
        };
        match self {
            Step::InsertText { runs, .. } => is_on_runs(runs, id),
            Step::InsertBlocks { blocks, .. } => {
                blocks.iter().filter_map(Block::as_paragraph).any(has)
            }
            Step::FormatText { stretches, .. } => {
                let mut changes = stretches.iter().flat_map(|stretch| &stretch.changes);
                changes.any(|change| change.new == RunAttribute::Comment(on))
            }
            Step::Set(Setting::Paragraph(_, change)) => {
                change.new == ParagraphAttribute::Comment(on)
            }
            _ => false,
        }
    }

    /// Adds the comments it took from some text.
    fn comments_taken(&self, taken: &mut BTreeSet<StoryId>) {
        let of_runs = |runs: &[Run], taken: &mut BTreeSet<StoryId>| {
            taken.extend(runs.iter().flat_map(|run| run.props.comments.iter()));
        };
        match self {
            Step::DeleteText { runs, .. } => of_runs(runs, taken),
            Step::DeleteBlocks { blocks, .. } => {
                for paragraph in blocks.iter().filter_map(Block::as_paragraph) {
                    of_runs(&paragraph.runs, taken);
                    taken.extend(paragraph.comments.iter());
                }
            }
            Step::Join { format, .. } => taken.extend(format.comments.iter()),
            Step::FormatText { stretches, .. } => {
                let changes = stretches.iter().flat_map(|stretch| &stretch.changes);
                taken.extend(changes.filter_map(|change| match &change.new {
                    RunAttribute::Comment(mark) if !mark.is_on => Some(mark.comment),
                    _ => None,
                }));
            }
            Step::Set(Setting::Paragraph(_, change)) => {
                if let ParagraphAttribute::Comment(mark) = &change.new
                    && !mark.is_on
                {
                    taken.insert(mark.comment);
                }
            }
            _ => {}
        }
    }
}

/// Whether a comment `added` by steps goes with what other steps take away,
/// made to the same document: `added_after` and `others_after` are the two
/// each after the other. A comment does if none of its text is left, and a
/// reply if its thread is not.
pub(crate) fn loses_comments(added: &[Step], added_after: &[Step], others_after: &[Step]) -> bool {
    let new = added.iter().filter_map(|step| match step {
        Step::Add(part) => match &**part {
            Part::Comment(id, comment) => Some((*id, comment.reply_to)),
            _ => None,
        },
        _ => None,
    });
    let is_gone = |first: StoryId| {
        others_after.iter().any(|step| match step {
            Step::Remove(part) => matches!(**part, Part::Comment(id, _) if id == first),
            _ => false,
        })
    };
    new.into_iter().any(|(id, reply_to)| match reply_to {
        Some(first) => is_gone(first),
        None => !added_after.iter().any(|step| step.puts_comment(id)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Rng, random_edit};
    use crate::{Moment, Origin, RunProps, SectionStart};

    fn letter(texts: &[&str]) -> Document {
        let mut builder = Document::builder();
        for text in texts {
            builder.push(Paragraph::with_text(*text));
        }
        builder.build()
    }

    fn by(name: &str) -> Comment {
        Comment::new(Stamp::new(name, Moment::new(0, 480)))
    }

    fn at(doc: &Document, block: usize, offset: usize) -> Position {
        Position::new(doc.blocks()[block].id, offset)
    }

    fn says(text: &str) -> Vec<Paragraph> {
        vec![Paragraph::with_text(text)]
    }

    /// Comments on a range of the document and returns the comment.
    fn comment(doc: &mut Document, from: (usize, usize), to: (usize, usize)) -> StoryId {
        let on = Range::new(at(doc, from.0, from.1), at(doc, to.0, to.1));
        let added = doc.edit(Origin::User, |tx| {
            tx.add_comment(on, by("Ada"), says("why?"))
        });
        added.unwrap().0
    }

    /// The text each thread is on, from its first character to the last.
    fn commented(doc: &Document) -> Vec<String> {
        let texts = doc.comment_threads().into_iter().map(|thread| {
            let fragment = doc.copy_fragment(thread.on).unwrap();
            let texts: Vec<String> = fragment.iter().map(Paragraph::text).collect();
            texts.join("|")
        });
        texts.collect()
    }

    fn edit(doc: &mut Document, f: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>) {
        doc.edit(Origin::User, f).unwrap();
    }

    #[test]
    fn a_comment_stays_on_its_text() {
        let mut doc = letter(&["one two three", "four"]);
        let id = comment(&mut doc, (0, 4), (0, 7));
        assert_eq!(commented(&doc), ["two"]);
        let info = doc.comment(id).unwrap();
        assert_eq!(
            (info.by.author.name(), info.initials.as_str()),
            ("Ada", "A")
        );
        assert_eq!(
            doc.story(id).unwrap()[0].as_paragraph().unwrap().text(),
            "why?"
        );

        // Typed before it, into it and right after it.
        let start = at(&doc, 0, 0);
        edit(&mut doc, |tx| tx.insert_text(start, "zero ").map(drop));
        assert_eq!(commented(&doc), ["two"]);
        let inside = at(&doc, 0, 10);
        edit(&mut doc, |tx| tx.insert_text(inside, "--").map(drop));
        assert_eq!(commented(&doc), ["t--wo"]);
        let after = at(&doc, 0, 14);
        edit(&mut doc, |tx| tx.insert_text(after, "!").map(drop));
        assert_eq!(commented(&doc), ["t--wo"]);

        // Its paragraph cut in two inside it, and put together again.
        let cut = at(&doc, 0, 11);
        edit(&mut doc, |tx| tx.split_block(cut).map(drop));
        assert_eq!(commented(&doc), ["t-|-wo"]);
        let gap = Range::new(at(&doc, 0, 11), at(&doc, 1, 0));
        edit(&mut doc, |tx| tx.delete(gap).map(drop));
        assert_eq!(commented(&doc), ["t--wo"]);
        // A section break before it does not touch it.
        let last = at(&doc, 1, 0);
        edit(&mut doc, |tx| {
            tx.insert_section_break(last, SectionStart::NextPage)
                .map(drop)
        });
        assert_eq!(commented(&doc), ["t--wo"]);
    }

    #[test]
    fn a_comment_goes_with_its_text_and_comes_back_with_it() {
        let mut doc = letter(&["one two three", "four"]);
        let id = comment(&mut doc, (0, 4), (0, 7));
        edit(&mut doc, |tx| {
            tx.reply_to_comment(id, by("Bo"), says("so")).map(drop)
        });
        let before = doc.clone();
        let some = Range::new(at(&doc, 0, 4), at(&doc, 0, 6));
        edit(&mut doc, |tx| tx.delete(some).map(drop));
        assert_eq!(commented(&doc), ["o"]);

        let mut doc = before.clone();
        let all = Range::new(at(&doc, 0, 3), at(&doc, 1, 1));
        let (_, gone) = doc.edit(Origin::User, |tx| tx.delete(all)).unwrap();
        assert!(doc.comments().is_empty());
        assert_eq!(doc.stories().count(), 0);
        for step in gone.steps.iter().rev() {
            doc.apply_step(&step.inverted()).unwrap();
        }
        assert_eq!(doc, before);
    }

    /// A comment on a paragraph without text comes to nothing when the
    /// paragraph is put into another: it is not to hide in a file.
    #[test]
    fn a_comment_on_nothing_is_not_saved() {
        let mut doc = letter(&["one", ""]);
        let whole = comment(&mut doc, (1, 0), (1, 0));
        let on = at(&doc, 1, 0);
        let copied = doc.copy_fragment(Range::new(on, on)).unwrap();
        let threads = doc.copy_comments(&copied);
        edit(&mut doc, |tx| {
            let to = Position::new(tx.doc().blocks()[0].id, 1);
            tx.insert_fragment_with_comments(to, copied, threads)
                .map(|_| ())
        });
        let saved = doc.without_unused();
        assert_eq!(saved.comments().keys().collect::<Vec<_>>(), [&whole]);
        assert_eq!(saved.stories().count(), 1);
    }

    #[test]
    fn threads_are_in_the_order_of_the_text() {
        let mut doc = letter(&["one two three", "", "four"]);
        let later = comment(&mut doc, (2, 0), (2, 4));
        // Without a selection, on the character before the cursor; on the
        // paragraph if it has none.
        let earlier = comment(&mut doc, (0, 3), (0, 3));
        let whole = comment(&mut doc, (1, 0), (1, 0));
        let wide = comment(&mut doc, (0, 8), (2, 2));
        assert_eq!(commented(&doc), ["e", "three||fo", "", "four"]);
        let reply = |doc: &mut Document, to| {
            let add = doc.edit(Origin::User, |tx| {
                tx.reply_to_comment(to, by("Bo"), says("so"))
            });
            add.unwrap().0
        };
        let first = reply(&mut doc, later);
        // A reply to a reply is one to the thread.
        let second = reply(&mut doc, first);
        let threads = doc.comment_threads();
        let ids: Vec<StoryId> = threads.iter().map(|thread| thread.id).collect();
        assert_eq!(ids, [earlier, wide, whole, later]);
        assert_eq!(threads[3].replies, [first, second]);
        assert!(doc.loose_comments().is_empty());

        edit(&mut doc, |tx| tx.remove_comment(first));
        assert_eq!(doc.comment_threads()[3].replies, [second]);
        edit(&mut doc, |tx| {
            tx.update_comment(later, |comment| comment.done = true)
        });
        assert!(doc.comment(later).unwrap().done);
        for id in [later, whole, wide, earlier] {
            edit(&mut doc, |tx| tx.remove_comment(id));
        }
        assert_eq!(doc.stories().count(), 0);
        assert!(
            doc.paragraphs()
                .all(|(_, paragraph)| !paragraph.has_comments())
        );
    }

    #[test]
    fn a_paragraph_written_anew_keeps_its_comments() {
        let mut doc = letter(&["The quick brown fox jumps over the lazy dog"]);
        let quick = comment(&mut doc, (0, 4), (0, 9));
        let dog = comment(&mut doc, (0, 35), (0, 43));
        let mut write = |text: &str| {
            let block = doc.blocks()[0].id;
            let write = |paragraph: &mut Paragraph| {
                let mut new = Paragraph::with_text(text);
                new.take_comments_of(paragraph);
                *paragraph = new;
            };
            edit(&mut doc, |tx| tx.update_paragraph(block, write));
            commented(&doc)
        };
        assert_eq!(
            write("A quick brown fox jumped over the lazy old dog"),
            ["quick", "lazy old dog"]
        );
        // None of what the first was on is left, so it is on all of it.
        let new = write("A slow brown fox jumped over the lazy old dog");
        assert_eq!(
            new,
            [
                "A slow brown fox jumped over the lazy old dog",
                "lazy old dog"
            ]
        );
        assert_ne!(quick, dog);
    }

    #[test]
    fn a_file_has_comments_only_if_the_document_does() {
        let mut doc = letter(&["one two three"]);
        assert!(
            serde_json::to_value(&doc)
                .unwrap()
                .get("comments")
                .is_none()
        );
        assert_eq!(doc.format_version(), 1);
        let id = comment(&mut doc, (0, 4), (0, 7));
        assert_eq!(doc.format_version(), 2);
        let json = serde_json::to_value(&doc).unwrap();
        let key = json["comments"]
            .as_object()
            .unwrap()
            .keys()
            .next()
            .unwrap()
            .clone();
        assert_eq!(json["comments"][&key]["author"], "Ada");
        assert_eq!(json["comments"][&key]["at"], "1970-01-01T08:00:00+08:00");
        assert!(json["comments"][&key].get("done").is_none());
        let back: Document = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(back, doc);

        // What names a comment that is not there says nothing.
        let mut broken = json;
        broken["comments"] = serde_json::json!({});
        let back: Document = serde_json::from_value(broken).unwrap();
        assert!(!back.blocks()[0].as_paragraph().unwrap().has_comments());
        assert!(back.comment(id).is_none());
    }

    #[test]
    fn copied_text_takes_its_comments_along() {
        let mut doc = letter(&["第一段文字", "第二段"]);
        let id = comment(&mut doc, (0, 3), (0, 9));
        edit(&mut doc, |tx| {
            tx.reply_to_comment(id, by("李四"), says("好"))?;
            Ok(())
        });
        let on = Range::new(at(&doc, 0, 0), at(&doc, 0, 6));
        let fragment = doc.copy_fragment(on).unwrap();
        let threads = doc.copy_comments(&fragment);
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].comments.len(), 2);
        // Within the document it is a second thread.
        let before = doc.clone();
        let to = at(&doc, 1, 0);
        let (_, tx) = doc
            .edit(Origin::User, |tx| {
                tx.insert_fragment_with_comments(to, fragment.clone(), threads.clone())
            })
            .unwrap();
        assert_eq!(commented(&doc), ["一段", "一"]);
        assert_eq!(doc.comments().len(), 4);
        assert!(doc.has_settled_comments());
        doc.apply(&tx.inverted()).unwrap();
        assert_eq!(doc, before);
        // In another they come too, and into a header without them.
        let mut other = letter(&["别处"]);
        let to = at(&other, 0, 0);
        edit(&mut other, |tx| {
            tx.insert_fragment_with_comments(to, fragment.clone(), threads.clone())?;
            let header = tx.add_story(StoryKind::Header, says("页眉"))?;
            let to = Position::new(tx.doc().story(header).unwrap()[0].id, 0);
            tx.insert_fragment_with_comments(to, fragment, threads)?;
            Ok(())
        });
        assert_eq!(commented(&other), ["一"]);
        assert_eq!(other.comments().len(), 2);
        assert!(other.has_settled_comments());
    }

    #[test]
    fn a_file_with_comments_nobody_names_loses_them() {
        let mut builder = Document::builder();
        let first = builder.add_comment(by("张三"), says("在"));
        let loose = builder.add_comment(by("李四"), says("丢了"));
        let reply = Comment {
            reply_to: Some(loose),
            ..by("王五")
        };
        builder.add_comment(reply, says("也丢了"));
        builder.add_story(StoryKind::Comment, says("没有作者"));
        let mut paragraph = Paragraph::with_text("文字");
        paragraph.comment_at(3, first);
        builder.push(paragraph);
        let doc = builder.build();
        assert_eq!(commented(&doc), ["文"]);
        assert_eq!(doc.comments().len(), 1);
        assert_eq!(doc.stories().count(), 1);
        assert!(doc.has_settled_comments());
    }

    #[test]
    fn text_from_elsewhere_brings_no_comments() {
        let mut doc = letter(&["one two three"]);
        comment(&mut doc, (0, 4), (0, 7));
        let copied = doc.copy_fragment(Range::new(at(&doc, 0, 0), at(&doc, 0, 13)));
        let mut other = letter(&["four"]);
        let end = at(&other, 0, 4);
        edit(&mut other, |tx| {
            tx.insert_fragment(end, copied.unwrap()).map(drop)
        });
        let paragraph = other.blocks()[0].as_paragraph().unwrap();
        assert_eq!(
            paragraph.runs,
            [Run::styled("fourone two three", RunProps::default())]
        );
    }

    #[test]
    fn no_comment_is_left_loose() {
        let mut doc = letter(&["one two three", "four", ""]);
        let mut rng = Rng::new(11);
        let mut most = 0;
        for _ in 0..4000 {
            random_edit(&mut doc, &mut rng);
            assert_eq!(doc.loose_comments(), []);
            most = most.max(doc.comments().len());
        }
        assert!(most > 3, "{most}");
    }

    /// Taking back what an assistant did never takes along what the person
    /// wrote about it since.
    #[test]
    fn a_comment_or_reply_keeps_a_request_from_being_taken_back() {
        use crate::{History, RequestId, RequestState, Tx};
        type Edit<'a> = &'a dyn Fn(&mut Tx<'_>) -> Result<(), EditError>;
        let state = |doc: &Document, asked: Edit<'_>, since: Edit<'_>| {
            let (mut doc, mut history) = (doc.clone(), History::default());
            let request = RequestId::new();
            let (_, edit) = doc.edit(Origin::Ai, |tx| asked(tx)).unwrap();
            history.record_for(request, edit);
            let (_, edit) = doc.edit(Origin::User, |tx| since(tx)).unwrap();
            history.record(edit);
            let state = history.request_state(request);
            let taken = history.take_back(request, &mut doc).unwrap();
            assert_eq!(taken.is_some(), state == RequestState::Ready);
            (state, doc)
        };
        let mut doc = letter(&["First paragraph", "Second"]);
        let old = comment(&mut doc, (1, 0), (1, 6));
        let word = |doc: &Document, from, to| Range::new(at(doc, 0, from), at(doc, 0, to));
        let types: Edit<'_> = &|tx| {
            let place = at(tx.doc(), 0, 5);
            tx.insert_text(place, " new").map(drop)
        };
        let comments = |from, to| {
            move |tx: &mut Tx<'_>| {
                let on = word(tx.doc(), from, to);
                tx.add_comment(on, by("Ada"), says("Why?")).map(drop)
            }
        };
        let newest = |tx: &Tx<'_>| *tx.doc().comments().keys().next_back().unwrap();
        let replies: Edit<'_> = &|tx| {
            let to = newest(tx);
            tx.reply_to_comment(to, by("Ada"), says("No")).map(drop)
        };
        let resolves: Edit<'_> = &|tx| {
            let id = newest(tx);
            tx.update_comment(id, |comment| comment.done = true)
        };

        // On nothing but the new text, and on some that was there.
        let (on_new, on_both) = (comments(6, 9), comments(0, 9));
        assert_eq!(state(&doc, types, &on_new).0, RequestState::Covered);
        let (ready, left) = state(&doc, types, &on_both);
        assert_eq!((ready, left.comments().len()), (RequestState::Ready, 2));
        assert_eq!(left.plain_text(), doc.plain_text());
        // To a comment of the assistant's, which can go if it is only
        // resolved, and to one that was there.
        assert_eq!(state(&doc, &on_new, replies).0, RequestState::Covered);
        let (ready, left) = state(&doc, &on_new, resolves);
        assert_eq!((ready, &left), (RequestState::Ready, &doc));
        let (ready, left) = state(&doc, resolves, replies);
        assert_eq!((ready, left.comments().len()), (RequestState::Ready, 2));
        assert!(!left.comment(old).unwrap().done);
    }
}
