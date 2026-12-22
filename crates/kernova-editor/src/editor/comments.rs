//! Comments on the text: where they are on the pages, the one the cursor is
//! in, and the commands that add, change and remove them. The cards that
//! show what they say are the owner's to draw, in the room the editor keeps
//! for them beside the pages.

use super::{EditKind, Editor, EditorEvent, PAGE_GAP, Selection, navigation, per_block::PerBlock};
use crate::layout::DocumentLayout;
use gpui_kit::{Bounds, Context, Hsla, Pixels, Point, Window, hsla, point, px};
use kernova_document::{
    Author, Block, Changes, Comment, CommentThread, Document, Paragraph, Position, Range, StoryId,
    Transaction,
};
use std::rc::Rc;

/// What the editor keeps about comments.
#[derive(Default)]
pub(super) struct Comments {
    /// The comments on each block and on which of its text they are, while
    /// the document has any.
    by_block: Option<PerBlock<CommentRanges>>,
    /// The threads, in the order of the text they are on.
    threads: Rc<[CommentThread]>,
    /// Who wrote them, in the order they came.
    authors: Vec<Author>,
    /// The thread at work in.
    active: Option<StoryId>,
    /// What a comment being written is to be on.
    draft: Option<Range>,
    are_hidden: bool,
    /// How wide the cards beside the pages are, with the space around them.
    column: Pixels,
}

type CommentRanges = Vec<(StoryId, std::ops::Range<usize>)>;

fn ranges_on(block: &Block) -> CommentRanges {
    let paragraph = block.as_paragraph();
    paragraph.map_or_else(Vec::new, Paragraph::comment_ranges)
}

/// Where a comment is in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CommentAnchor {
    /// The first comment of the thread. None for the one being written.
    pub id: Option<StoryId>,
    /// The top and the bottom of the line its text starts on.
    pub top: Pixels,
    pub bottom: Pixels,
    /// Where its text ends on that line.
    pub end: Pixels,
}

/// Where the comments on the pages in view are, and the room for their
/// cards.
#[derive(Clone, Debug, PartialEq)]
pub struct CommentPlaces {
    pub anchors: Vec<CommentAnchor>,
    /// The view the pages scroll in.
    pub view: Bounds<Pixels>,
    /// The right edge of the widest page in view.
    pub page_right: Pixels,
    /// Whether there is room for the cards beside the pages. If not they go
    /// over them.
    pub is_beside: bool,
}

/// The tint of the text a comment is on: where it is on the pages, and its
/// colour.
pub(crate) struct CommentTint {
    pub rects: Vec<(usize, Bounds<Pixels>)>,
    pub color: Hsla,
}

/// The hue each author gets, in the order they come, as far apart as eight
/// can be told.
const HUES: [f32; 8] = [330., 210., 145., 35., 270., 185., 5., 60.];

/// The colour of an author's comments: on the paper, and where the cards say
/// who it was.
pub fn author_color(index: usize) -> Hsla {
    hsla(HUES[index % HUES.len()] / 360., 0.65, 0.45, 1.)
}

impl Editor {
    /// The threads of comments on the body, in the order of the text they
    /// are on.
    pub fn comment_threads(&self) -> Rc<[CommentThread]> {
        self.comments.threads.clone()
    }

    /// The thread at work in: the one the cursor is in the text of, or the
    /// one gone to last.
    pub fn active_comment(&self) -> Option<StoryId> {
        self.comments.active
    }

    /// Makes a thread the one at work in, or none.
    pub fn set_active_comment(&mut self, id: Option<StoryId>, cx: &mut Context<Self>) {
        if self.comments.active != id {
            self.comments.active = id;
            cx.notify();
        }
    }

    pub fn shows_comments(&self) -> bool {
        !self.comments.are_hidden
    }

    pub fn show_comments(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.comments.are_hidden = !shown;
        cx.notify();
    }

    /// Sets how wide the cards beside the pages are, with the space around
    /// them.
    pub fn set_comment_column(&mut self, width: Pixels) {
        self.comments.column = width;
    }

    /// Which colour of [`author_color`] an author has.
    pub fn author_index(&self, author: &Author) -> usize {
        let mut authors = self.comments.authors.iter();
        let known = authors.position(|known| known == author);
        known.unwrap_or(self.comments.authors.len())
    }

    /// Lines the comments up again after the document changed.
    pub(super) fn follow_comments(&mut self, changes: &Changes) {
        let comments = &mut self.comments;
        if self.doc.comments().is_empty() {
            if !comments.threads.is_empty() {
                comments.by_block = None;
                comments.threads = Rc::default();
                comments.active = None;
            }
            return;
        }
        match &mut comments.by_block {
            Some(by_block) => by_block.update(&self.doc, changes, ranges_on),
            None => comments.by_block = Some(PerBlock::new(&self.doc, ranges_on)),
        }
        self.line_up_comments();
    }

    /// Finds the comments of a document that took the place of another.
    pub(super) fn find_comments(&mut self) {
        let known = Comments {
            are_hidden: self.comments.are_hidden,
            column: self.comments.column,
            ..Comments::default()
        };
        self.comments = known;
        if !self.doc.comments().is_empty() {
            self.comments.by_block = Some(PerBlock::new(&self.doc, ranges_on));
            self.line_up_comments();
        }
    }

    fn line_up_comments(&mut self) {
        let comments = &mut self.comments;
        let Some(by_block) = &comments.by_block else {
            return;
        };
        let blocks = self.doc.blocks().iter().map(|block| block.id);
        let ranges = blocks.zip(by_block.iter().map(Vec::as_slice));
        comments.threads = self.doc.comment_threads_in(ranges).into();
        comments.authors.clear();
        for comment in self.doc.comments().values() {
            if !comments.authors.contains(&comment.by.author) {
                comments.authors.push(comment.by.author.clone());
            }
        }
        let is_there = |id: &StoryId| comments.threads.iter().any(|thread| thread.id == *id);
        comments.active = comments.active.filter(is_there);
    }

    /// Keeps what a comment being written is to be on in step with an edit.
    pub(super) fn follow_comment_draft(&mut self, transaction: &Transaction) {
        if let Some(on) = &mut self.comments.draft {
            on.start = transaction.map_position(&self.doc, on.start);
            on.end = transaction.map_position(&self.doc, on.end);
        }
    }

    /// Makes the thread whose text the cursor is in the one at work in, or
    /// none.
    pub(super) fn follow_cursor_to_comment(&mut self) {
        if !self.comments.threads.is_empty() {
            self.comments.active = self.comment_at(self.selection.head);
        }
    }

    /// The thread on the text at a position. Of several the one that starts
    /// last.
    pub fn comment_at(&self, at: Position) -> Option<StoryId> {
        let ranges = self.doc.paragraph(at.block)?.comment_ranges().into_iter();
        let on = ranges.filter(|(_, on)| on.start <= at.offset && at.offset <= on.end);
        on.max_by_key(|(_, on)| on.start).map(|(id, _)| id)
    }

    /// The room the cards take beside the pages, if there is any for them.
    pub(super) fn comment_room(&self, layout: &DocumentLayout) -> Pixels {
        let comments = &self.comments;
        let has_any = !comments.threads.is_empty() || comments.draft.is_some();
        let pages = layout.width() * self.zoom() + PAGE_GAP * 2.;
        let fits = self.viewport.size.width >= pages + comments.column;
        match has_any && !comments.are_hidden && fits {
            true => comments.column,
            false => px(0.),
        }
    }

    /// Where the comments on the pages in view, and just off them, are.
    pub fn comment_places(&self) -> Option<CommentPlaces> {
        let layout = self.layout.as_ref()?;
        let comments = &self.comments;
        if comments.are_hidden {
            return None;
        }
        // Cards that have no room by their text reach over to other pages.
        let pages = self.visible_pages(layout);
        let near = pages.start.saturating_sub(1)..(pages.end + 1).min(layout.page_count());
        let threads = comments.threads.iter();
        let mut anchors: Vec<CommentAnchor> = threads
            .filter_map(|thread| self.comment_anchor(layout, Some(thread.id), thread.on, &near))
            .collect();
        let draft = comments.draft;
        if let Some(on) = draft.and_then(|on| self.comment_anchor(layout, None, on, &near)) {
            let place = anchors.partition_point(|anchor| anchor.top <= on.top);
            anchors.insert(place, on);
        }
        if anchors.is_empty() {
            return None;
        }
        let right = |page: usize| {
            let width = layout.pages[page].geometry.width;
            self.page_in_window(layout, page).x + width * self.zoom()
        };
        Some(CommentPlaces {
            anchors,
            view: self.viewport,
            page_right: pages.map(right).fold(px(0.), Pixels::max),
            is_beside: self.comment_room(layout) > px(0.),
        })
    }

    fn comment_anchor(
        &self,
        layout: &DocumentLayout,
        id: Option<StoryId>,
        on: Range,
        pages: &std::ops::Range<usize>,
    ) -> Option<CommentAnchor> {
        let caret = layout.caret(on.start, false)?;
        if !pages.contains(&caret.page) {
            return None;
        }
        let first = layout.range_rects(on.start, on.end, caret.page..caret.page + 1);
        let end = first.first().map_or(caret.x, |(_, rect)| rect.right());
        let at = |x, y| -> Point<Pixels> {
            self.page_in_window(layout, caret.page) + point(x, y) * self.zoom()
        };
        Some(CommentAnchor {
            id,
            top: at(caret.x, caret.top).y,
            bottom: at(caret.x, caret.top + caret.height).y,
            end: at(end, caret.top).x,
        })
    }

    /// The tints of the text on the pages `pages` that has comments.
    pub(super) fn comment_tints(
        &self,
        layout: &DocumentLayout,
        pages: &std::ops::Range<usize>,
    ) -> Vec<CommentTint> {
        let comments = &self.comments;
        if comments.are_hidden {
            return Vec::new();
        }
        let tint = |on: Range, color: Hsla| {
            let rects = layout.range_rects(on.start, on.end, pages.clone());
            (!rects.is_empty()).then_some(CommentTint { rects, color })
        };
        let threads = comments.threads.iter().filter_map(|thread| {
            let comment = self.doc.comment(thread.id)?;
            let strength = match (comments.active == Some(thread.id), comment.done) {
                (true, _) => 0.32,
                (false, false) => 0.14,
                (false, true) => return None,
            };
            let color = author_color(self.author_index(&comment.by.author));
            tint(thread.on, color.opacity(strength))
        });
        let mut tints: Vec<CommentTint> = threads.collect();
        if let Some(on) = comments.draft {
            tints.extend(tint(on, author_color(0).opacity(0.32)));
        }
        tints
    }

    /// Whether what is selected can be commented on: only the body can.
    pub fn can_comment(&self) -> bool {
        !self.is_editing_page_text()
    }

    /// What a comment made now would be on: the selection, or the word the
    /// cursor is in.
    fn to_comment_on(&self) -> Range {
        let (start, end) = self.ordered_selection();
        if start != end {
            return Range::new(start, end);
        }
        let text = self.paragraph_text(start.block);
        let (first, last) = navigation::word_at(&text, start.offset);
        let word = &text[first..last];
        if word.trim().is_empty() {
            return Range::new(start, start);
        }
        let at = |offset| Position::new(start.block, offset);
        Range::new(at(first), at(last))
    }

    /// Starts a comment on the selection, which its owner has a card for
    /// until it is [added](Self::add_comment) or [dropped](Self::drop_comment_draft).
    pub fn begin_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.can_comment() {
            return false;
        }
        self.commit_composition();
        self.comments.draft = Some(self.to_comment_on());
        self.comments.active = None;
        self.comments.are_hidden = false;
        if let Some(layout) = self.layout.clone() {
            self.reveal(&layout, self.selection.head, self.selection.upstream);
        }
        window.refresh();
        cx.notify();
        true
    }

    pub fn has_comment_draft(&self) -> bool {
        self.comments.draft.is_some()
    }

    pub fn drop_comment_draft(&mut self, cx: &mut Context<Self>) {
        self.comments.draft = None;
        cx.notify();
    }

    /// Adds the comment that was started, and makes it the one at work in.
    pub fn add_comment(
        &mut self,
        comment: Comment,
        paragraphs: Vec<Paragraph>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<StoryId> {
        let on = self.comments.draft.take()?;
        self.comment_edit(window, cx, |tx| tx.add_comment(on, comment, paragraphs))
    }

    /// Adds a reply to a thread.
    pub fn reply_to_comment(
        &mut self,
        thread: StoryId,
        comment: Comment,
        paragraphs: Vec<Paragraph>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<StoryId> {
        let added = self.comment_edit(window, cx, |tx| {
            tx.reply_to_comment(thread, comment, paragraphs)
        });
        self.comments.active = Some(thread);
        added
    }

    /// Puts another text in a comment, whose text that stays keeps its
    /// formatting.
    pub fn rewrite_comment(
        &mut self,
        id: StoryId,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.comment_edit(window, cx, |tx| tx.rewrite_story(id, text).map(|()| id));
    }

    /// Marks a thread as dealt with, or as not.
    pub fn resolve_comment(
        &mut self,
        thread: StoryId,
        done: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.comment_edit(window, cx, |tx| {
            tx.update_comment(thread, |comment| comment.done = done)?;
            Ok(thread)
        });
    }

    /// Removes a comment: a whole thread with its first one, or a reply
    /// alone.
    pub fn remove_comment(&mut self, id: StoryId, window: &mut Window, cx: &mut Context<Self>) {
        self.comment_edit(window, cx, |tx| tx.remove_comment(id).map(|()| id));
    }

    /// Removes every comment there is.
    pub fn remove_all_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let threads = self.comment_threads();
        self.comment_edit(window, cx, |tx| {
            for thread in threads.iter() {
                tx.remove_comment(thread.id)?;
            }
            Ok(StoryId::BODY)
        });
    }

    /// An edit of the comments, which leaves the selection where it is.
    fn comment_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut kernova_document::Tx<'_>) -> Result<StoryId, kernova_document::EditError>,
    ) -> Option<StoryId> {
        let mut made = None;
        let autoscroll = self.autoscroll;
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            made = Some(f(tx)?);
            Ok(selection)
        });
        self.autoscroll = autoscroll;
        if let Some(id) = made.filter(|id| self.doc.starts_thread(*id)) {
            self.comments.active = Some(id);
        }
        made
    }

    /// Puts the cursor at the text of a thread, scrolls there and makes it
    /// the one at work in.
    pub fn go_to_comment(&mut self, id: StoryId, window: &mut Window, cx: &mut Context<Self>) {
        let threads = self.comment_threads();
        let Some(thread) = threads.iter().find(|thread| thread.id == id) else {
            return;
        };
        if self.is_editing_page_text() {
            self.end_page_text_edit(window, cx);
        }
        self.select(Selection::collapsed(thread.on.start), window, cx);
        self.comments.active = Some(id);
    }

    /// Goes to the next thread after the one at work in, or after the
    /// cursor; after the last to the first. The other way for `forward`
    /// false.
    pub fn step_comment(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let threads = self.comment_threads();
        let Some(last) = threads.len().checked_sub(1) else {
            return;
        };
        let place = |id| threads.iter().position(|thread| thread.id == id);
        let next = match self.comments.active.and_then(place) {
            Some(place) if forward => (place < last).then_some(place + 1),
            Some(place) => place.checked_sub(1),
            None => {
                let is_before = |thread: &CommentThread| {
                    let order = self.doc.compare(thread.on.start, self.selection.head);
                    order == Some(std::cmp::Ordering::Less)
                };
                let after = threads
                    .iter()
                    .take_while(|thread| is_before(thread))
                    .count();
                match forward {
                    true => (after <= last).then_some(after),
                    false => after.checked_sub(1),
                }
            }
        };
        let next = next.unwrap_or(if forward { 0 } else { last });
        self.go_to_comment(threads[next].id, window, cx);
        cx.emit(EditorEvent::SelectionChanged);
    }
}

/// What a comment says, as plain text.
pub fn comment_text(doc: &Document, id: StoryId) -> String {
    let blocks = doc.story(id).unwrap_or_default().iter();
    let texts: Vec<String> = blocks
        .filter_map(|block| Some(block.as_paragraph()?.text()))
        .collect();
    texts.join("\n")
}
