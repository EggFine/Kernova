//! Comments on the text: where they are on the pages, the one the cursor is
//! in, and the commands that add, change and remove them. The cards that
//! show what they say are the owner's to draw, in the room the editor keeps
//! for them beside the pages.

use super::{EditKind, Editor, EditorEvent, PAGE_GAP, Selection, navigation, per_block::PerBlock};
use crate::layout::DocumentLayout;
use crate::pdf::PrintedComments;
use gpui_kit::base::{ReducedMotion, Transition, TransitionState};
use gpui_kit::{App, Bounds, Context, Hsla, Pixels, Point, Window, point, px, rgb};
use kernova_document::{
    Author, Block, Changes, Comment, CommentThread, Document, Moment, Paragraph, Position, Range,
    StoryId, Transaction,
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
    /// What a comment being written is to be on, and who writes it.
    draft: Option<(Range, Author)>,
    /// The thread the pointer is on the card of.
    hovered: Option<StoryId>,
    are_hidden: bool,
    cards: CardColumn,
    /// The room for the cards now, which grows as the pages move out of
    /// their way.
    room: Pixels,
    moving: TransitionState<f32>,
    /// Which of the authors' colours the first one gets.
    first_color: usize,
}

/// The column the cards are in beside the pages, as their owner says.
#[derive(Clone)]
pub struct CardColumn {
    /// How wide it is, with the space around the cards.
    pub width: Pixels,
    /// How far down the cards reach, from the top of the first page's gap.
    /// The pages scroll at least that far.
    pub reach: Pixels,
    /// How the pages move to make room for it.
    pub motion: Transition,
}

impl Default for CardColumn {
    fn default() -> Self {
        CardColumn {
            width: px(0.),
            reach: px(0.),
            motion: Transition::new(std::time::Duration::ZERO),
        }
    }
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
    /// Where the text on that line has ended, whatever is on it.
    pub text_right: Pixels,
    /// The right edge of the page it is on.
    pub page_right: Pixels,
}

/// Where the comments on the pages in view are, and the room for their
/// cards.
#[derive(Clone, Debug, PartialEq)]
pub struct CommentPlaces {
    pub anchors: Vec<CommentAnchor>,
    /// The view the pages scroll in.
    pub view: Bounds<Pixels>,
    /// Where what scrolls in it starts and ends, but for how far the cards
    /// reach.
    pub top: Pixels,
    pub bottom: Pixels,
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

/// The colour of each author's comments and changes, in the order they
/// come. On white each has a contrast of at least 4.5 to 1, and two that
/// follow each other can be told apart without seeing red and green.
const AUTHOR_COLORS: [u32; 8] = [
    0x307E6E, 0x4D2489, 0xB93131, 0x14527B, 0x603010, 0x951863, 0x71601E, 0x9E31B9,
];

/// The colour of an author's comments: on the paper, and where the cards say
/// who it was.
pub fn author_color(index: usize) -> Hsla {
    rgb(AUTHOR_COLORS[index % AUTHOR_COLORS.len()]).into()
}

/// Who wrote a document's comments, in the order of their first ones.
pub(crate) fn authors_in(doc: &Document) -> Vec<Author> {
    let mut authors: Vec<Author> = Vec::new();
    for comment in doc.comments().values() {
        if !authors.contains(&comment.by.author) {
            authors.push(comment.by.author.clone());
        }
    }
    authors
}

/// The line some text starts on, as it is on its page.
pub(crate) struct Beside {
    pub page: usize,
    pub top: Pixels,
    pub height: Pixels,
    /// Where all text on the line has ended.
    pub right: Pixels,
}

/// Where what is said beside some text belongs.
pub(crate) fn text_beside(layout: &DocumentLayout, on: Range) -> Option<Beside> {
    let caret = layout.caret(on.start, false)?;
    let first = layout.range_rects(on.start, on.end, caret.page..caret.page + 1);
    let end = first.first().map_or(caret.x, |(_, rect)| rect.right());
    let page = &layout.pages[caret.page].geometry;
    Some(Beside {
        page: caret.page,
        top: caret.top,
        height: caret.height,
        right: (page.margin_left + page.content_width).max(end),
    })
}

/// How near two hues may be, of the whole circle, before the colours look
/// the same.
const SAME_HUE: f32 = 0.09;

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

    /// The column the cards beside the pages take.
    pub fn comment_column(&self) -> &CardColumn {
        &self.comments.cards
    }

    /// Says what column the cards beside the pages take.
    pub fn set_comment_column(&mut self, cards: CardColumn, cx: &mut Context<Self>) {
        let was = &self.comments.cards;
        if (was.width, was.reach) != (cards.width, cards.reach) {
            cx.notify();
        }
        self.comments.cards = cards;
    }

    /// Makes the first author's colour another one than `taken`, which
    /// means something else around the pages.
    pub fn keep_author_colors_off(&mut self, taken: Hsla) {
        let is_free = |index: &usize| {
            let apart = (author_color(*index).h - taken.h).abs();
            taken.s < 0.1 || apart.min(1. - apart) > SAME_HUE
        };
        let free = (0..AUTHOR_COLORS.len()).find(is_free);
        self.comments.first_color = free.unwrap_or(0);
    }

    /// How a PDF shows the comments as they show here, saying when they were
    /// written as `say_when` does.
    pub fn printed_comments(&self, say_when: fn(Moment) -> String) -> PrintedComments {
        PrintedComments {
            first_color: self.comments.first_color,
            say_when,
        }
    }

    /// The colour of an author's comments. Someone who has written none has
    /// the one they would get.
    pub fn color_of(&self, author: &Author) -> Hsla {
        let mut authors = self.comments.authors.iter();
        let known = authors.position(|known| known == author);
        let index = known.unwrap_or(self.comments.authors.len());
        author_color(self.comments.first_color + index)
    }

    /// Says which thread the pointer is on the card of, whose text shows it.
    pub fn hover_comment(&mut self, id: Option<StoryId>, cx: &mut Context<Self>) {
        if self.comments.hovered != id {
            self.comments.hovered = id;
            cx.notify();
        }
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
            cards: self.comments.cards.clone(),
            first_color: self.comments.first_color,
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
        comments.authors = authors_in(&self.doc);
        let is_there = |id: &StoryId| comments.threads.iter().any(|thread| thread.id == *id);
        comments.active = comments.active.filter(is_there);
    }

    /// Keeps what a comment being written is to be on in step with an edit.
    pub(super) fn follow_comment_draft(&mut self, transaction: &Transaction) {
        if let Some((on, _)) = &mut self.comments.draft {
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

    /// The room the cards take beside the pages now.
    pub(super) fn comment_room(&self) -> Pixels {
        self.comments.room
    }

    /// The room the cards take beside the pages once these have moved: none
    /// if there are no cards, or if it is not there.
    fn comment_room_wanted(&self, layout: &DocumentLayout) -> Pixels {
        let comments = &self.comments;
        let has_any = !comments.threads.is_empty() || comments.draft.is_some();
        let width = comments.cards.width;
        let pages = layout.width() * self.zoom() + PAGE_GAP * 2.;
        let fits = self.viewport.size.width >= pages + width;
        match has_any && !comments.are_hidden && fits {
            true => width,
            false => px(0.),
        }
    }

    /// Moves the pages out of the way of the cards, or back. Only sideways:
    /// the line the cursor is on stays at its height.
    pub(super) fn make_comment_room(
        &mut self,
        layout: &DocumentLayout,
        window: &mut Window,
        cx: &mut App,
    ) {
        let wanted = f32::from(self.comment_room_wanted(layout));
        let motion = self.comments.cards.motion.clone();
        let motion = motion.reduced_motion(ReducedMotion::Finish);
        let now = self.comments.moving.sample(wanted, motion, window, cx);
        self.comments.room = px(now.value);
    }

    /// How far down the cards reach, if there are any.
    pub(super) fn comment_reach(&self) -> Pixels {
        match self.comments.room > px(0.) {
            true => self.comments.cards.reach,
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
        let draft = comments.draft.as_ref().map(|(on, _)| *on);
        if let Some(on) = draft.and_then(|on| self.comment_anchor(layout, None, on, &near)) {
            let place = anchors.partition_point(|anchor| anchor.top <= on.top);
            anchors.insert(place, on);
        }
        if anchors.is_empty() {
            return None;
        }
        let top = self.viewport.top() - self.scroll.y;
        Some(CommentPlaces {
            anchors,
            view: self.viewport,
            top,
            bottom: top + self.pages_height(layout),
            is_beside: self.comment_room_wanted(layout) > px(0.),
        })
    }

    fn comment_anchor(
        &self,
        layout: &DocumentLayout,
        id: Option<StoryId>,
        on: Range,
        pages: &std::ops::Range<usize>,
    ) -> Option<CommentAnchor> {
        let beside = text_beside(layout, on)?;
        if !pages.contains(&beside.page) {
            return None;
        }
        let corner = self.page_in_window(layout, beside.page);
        let page_width = layout.pages[beside.page].geometry.width;
        let at = |x, y| -> Point<Pixels> { corner + point(x, y) * self.zoom() };
        let top = at(beside.right, beside.top);
        Some(CommentAnchor {
            id,
            top: top.y,
            bottom: at(beside.right, beside.top + beside.height).y,
            text_right: top.x,
            page_right: at(page_width, beside.top).x,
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
            let is = |which: Option<StoryId>| which == Some(thread.id);
            let strength = match (is(comments.active), is(comments.hovered)) {
                (true, _) => 0.32,
                (false, true) => 0.22,
                (false, false) if comment.done => return None,
                (false, false) => 0.14,
            };
            let color = self.color_of(&comment.by.author);
            tint(thread.on, color.opacity(strength))
        });
        let mut tints: Vec<CommentTint> = threads.collect();
        if let Some((on, by)) = &comments.draft {
            tints.extend(tint(*on, self.color_of(by).opacity(0.32)));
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
    pub fn begin_comment(
        &mut self,
        by: Author,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_comment() {
            return false;
        }
        self.commit_composition();
        self.comments.draft = Some((self.to_comment_on(), by));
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
        let (on, _) = self.comments.draft.take()?;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// How light a part of a colour is, from how it is written.
    fn linear(part: f64) -> f64 {
        match part <= 0.04045 {
            true => part / 12.92,
            false => ((part + 0.055) / 1.055).powf(2.4),
        }
    }

    fn parts(color: u32) -> [f64; 3] {
        [16, 8, 0].map(|shift| linear(f64::from(color >> shift & 0xFF) / 255.))
    }

    /// As someone sees a colour who does not see `red` or else green: the
    /// matrices of Machado, Oliveira and Fernandes (2009).
    fn seen_without(red: bool, color: [f64; 3]) -> [f64; 3] {
        let matrix = match red {
            true => [
                [0.152286, 1.052583, -0.204868],
                [0.114503, 0.786281, 0.099216],
                [-0.003882, -0.048116, 1.051998],
            ],
            false => [
                [0.367322, 0.860646, -0.227968],
                [0.280085, 0.672501, 0.047413],
                [-0.011820, 0.042940, 0.968881],
            ],
        };
        matrix.map(|row| {
            let mixed: f64 = row.iter().zip(color).map(|(of, part)| of * part).sum();
            mixed.clamp(0., 1.)
        })
    }

    /// A colour's place in CIE Lab, where distances are as seen.
    fn lab([r, g, b]: [f64; 3]) -> [f64; 3] {
        let f = |t: f64| match t > 0.008856 {
            true => t.cbrt(),
            false => 7.787 * t + 16. / 116.,
        };
        let x = f((0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047);
        let y = f(0.2126729 * r + 0.7151522 * g + 0.0721750 * b);
        let z = f((0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883);
        [116. * y - 16., 500. * (x - y), 200. * (y - z)]
    }

    fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
        let (a, b) = (lab(a), lab(b));
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    #[test]
    fn authors_colors_can_be_read_on_paper() {
        for color in AUTHOR_COLORS {
            let [r, g, b] = parts(color);
            let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let contrast = 1.05 / (light + 0.05);
            assert!(contrast >= 4.5, "{color:06X}: {contrast:.2}");
        }
    }

    #[test]
    fn two_authors_in_a_row_can_be_told_apart_without_seeing_red_or_green() {
        let count = AUTHOR_COLORS.len();
        for at in 0..count {
            let pair = [at, (at + 1) % count].map(|at| parts(AUTHOR_COLORS[at]));
            let distances = [
                apart(pair[0], pair[1]),
                apart(seen_without(true, pair[0]), seen_without(true, pair[1])),
                apart(seen_without(false, pair[0]), seen_without(false, pair[1])),
            ];
            // 2.3 is the least anyone sees.
            assert!(
                distances.iter().all(|far| *far > 20.),
                "{at}: {distances:?}"
            );
        }
    }
}
