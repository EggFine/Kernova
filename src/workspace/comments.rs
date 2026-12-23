//! The comments' cards: beside the pages, each by the text it is on, or
//! over them, behind a small bubble, where the window has no room for that.

mod card;
mod note;
#[cfg(test)]
mod tests;

use super::revisions::ChangeCard;
use super::{GoToComment, LeaveComment, NewComment, Workspace};
use crate::author;
use card::Card;
use gpui_kit::base::{Transition, TransitionState};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use kernova_document::{Paragraph, StoryId, StyleId};
use kernova_editor::card_stack::{fit_between, stack};
use kernova_editor::{CardColumn, CommentPlaces, Editor, EditorEvent};
use neo_look::Motion;
use std::collections::HashMap;
use std::time::Duration;

/// The key context of the cards.
pub(super) const CONTEXT: &str = "Comments";

/// How wide the column of the cards is, and a card in it.
const COLUMN: f32 = 17.5;
const CARD: f32 = 15.5;
/// The space between a page and the cards beside it.
const BESIDE: Pixels = px(14.);
/// The space kept clear at the edges of the view.
const EDGE: Pixels = px(12.);
/// How large a bubble is.
const BUBBLE: Pixels = px(26.);
/// How far down a card its first line is, in the middle.
const FIRST_LINE: Pixels = px(23.);
/// How high a note is about what was formatted anew.
const NOTE: Rems = Rems(1.625);

/// The thread of a card, or none for the comment being written.
type Which = Option<StoryId>;

/// A text being written on a card.
struct Writing {
    text: Entity<TextareaState>,
    _events: Subscription,
}

/// What is known of a card that shows.
#[derive(Default)]
struct Placed {
    /// How high it is, as long as it says this.
    height: Option<(Card, Pixels)>,
    /// How far it is from where it wants to be.
    offset: TransitionState<f32>,
}

pub(super) struct CommentCards {
    editor: Entity<Editor>,
    /// Which shows by the text of a note that is clicked.
    change_card: Entity<ChangeCard>,
    /// The new comment.
    draft: Option<Writing>,
    replies: HashMap<StoryId, Writing>,
    /// The comment being changed.
    rewriting: Option<(StoryId, Writing)>,
    /// The card open over the page, where there is no room beside it.
    open: Option<Which>,
    placed: HashMap<Which, Placed>,
    focus: HashMap<StoryId, (FocusHandle, Subscription)>,
    /// The card the pointer is on.
    hovered: Option<Which>,
    /// How far up from its text the card at work in is, for all of it to
    /// show, and whether to see to that again.
    lifted: Option<(Which, Pixels)>,
    brings_into_view: bool,
    _subscriptions: Vec<Subscription>,
    _minutes: Task<()>,
}

impl CommentCards {
    pub(super) fn new(
        editor: &Entity<Editor>,
        change_card: &Entity<ChangeCard>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let edited = cx.observe(editor, |_, _, cx| cx.notify());
        let events = cx.subscribe_in(editor, window, |this, editor, event, window, cx| {
            match event {
                // The cursor went elsewhere: the card over the page has had
                // its time.
                EditorEvent::SelectionChanged => {
                    let active = editor.read(cx).active_comment();
                    this.open = this.open.filter(|open| open.is_none() || *open == active);
                }
                EditorEvent::CommentClicked(id) => this.open = Some(Some(*id)),
                // It would cover what is being typed.
                EditorEvent::Edited if editor.focus_handle(cx).is_focused(window) => {
                    this.open = this.open.filter(Option::is_none);
                }
                _ => return,
            }
            cx.notify();
        });
        // 刚刚 becomes 1 分钟前.
        let minutes = cx.spawn(async move |this: WeakEntity<Self>, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                let passed = this.update(cx, |this, cx| {
                    if !this.editor.read(cx).comment_threads().is_empty() {
                        cx.notify();
                    }
                });
                if passed.is_err() {
                    break;
                }
            }
        });
        CommentCards {
            editor: editor.clone(),
            change_card: change_card.clone(),
            draft: None,
            replies: HashMap::new(),
            rewriting: None,
            open: None,
            placed: HashMap::new(),
            focus: HashMap::new(),
            hovered: None,
            lifted: None,
            brings_into_view: false,
            _subscriptions: vec![edited, events],
            _minutes: minutes,
        }
    }

    // ----- Writing ---------------------------------------------------------

    /// A text to write in, which `done` is called with once it is to be
    /// posted.
    fn writing(
        &self,
        text: &str,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) -> Writing {
        let state = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 12)
                .placeholder(placeholder)
                .default_value(text.to_owned())
        });
        let events = cx.subscribe_in(&state, window, move |this, _, event, window, cx| {
            match event {
                InputEvent::PressEnter {
                    secondary: true, ..
                } => done(this, window, cx),
                InputEvent::Change => this.brings_into_view = true,
                // An empty new comment goes when it is left, but not for
                // another window, where what it is to say may be.
                InputEvent::Blur if window.is_window_active() => this.drop_empty_draft(cx),
                _ => {}
            }
            cx.notify();
        });
        Writing {
            text: state,
            _events: events,
        }
    }

    /// Starts a comment on what is selected, or goes on with the one being
    /// written.
    pub(super) fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_written = self.draft_text(cx).is_some_and(|text| !text.is_empty());
        if !is_written {
            let me = author::me(cx);
            let begun = self
                .editor
                .update(cx, |editor, cx| editor.begin_comment(me, window, cx));
            if !begun {
                return;
            }
            self.draft = Some(self.writing("", "写批注…", window, cx, Self::post));
        }
        if let Some(draft) = &self.draft {
            draft.text.update(cx, |text, cx| text.focus(window, cx));
        }
        self.open = Some(None);
        self.brings_into_view = true;
        cx.notify();
    }

    fn draft_text(&self, cx: &App) -> Option<String> {
        let draft = self.draft.as_ref()?;
        Some(said(&draft.text, cx))
    }

    fn drop_empty_draft(&mut self, cx: &mut Context<Self>) {
        if self.draft_text(cx).is_some_and(|text| text.is_empty()) {
            self.drop_draft(cx);
        }
    }

    fn drop_draft(&mut self, cx: &mut Context<Self>) {
        self.draft = None;
        self.open = self.open.filter(Option::is_some);
        self.editor
            .update(cx, |editor, cx| editor.drop_comment_draft(cx));
        cx.notify();
    }

    /// 取消 on a new comment.
    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_draft(cx);
        self.focus_text(window, cx);
    }

    /// 发布 on a new comment.
    fn post(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.draft_text(cx).filter(|text| !text.is_empty()) else {
            return;
        };
        let comment = author::new_comment(cx);
        let added = self.editor.update(cx, |editor, cx| {
            editor.add_comment(comment, paragraphs(&text), window, cx)
        });
        self.draft = None;
        if let Some(id) = added {
            self.go_to_card(id, window, cx);
        }
    }

    /// 回复 on a thread.
    fn reply(&mut self, thread: StoryId, window: &mut Window, cx: &mut Context<Self>) {
        let reply = self.replies.get(&thread);
        let text = reply.map(|reply| said(&reply.text, cx));
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return;
        };
        let comment = author::new_comment(cx);
        self.editor.update(cx, |editor, cx| {
            editor.reply_to_comment(thread, comment, paragraphs(&text), window, cx)
        });
        self.replies.remove(&thread);
        self.go_to_card(thread, window, cx);
    }

    /// 编辑 on a comment.
    fn rewrite(&mut self, id: StoryId, window: &mut Window, cx: &mut Context<Self>) {
        let text = kernova_editor::comment_text(self.editor.read(cx).document(), id);
        let writing = self.writing(&text, "写批注…", window, cx, Self::keep_rewritten);
        writing.text.update(cx, |text, cx| text.focus(window, cx));
        self.rewriting = Some((id, writing));
        self.brings_into_view = true;
        cx.notify();
    }

    /// 保存 on a comment being changed.
    fn keep_rewritten(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, writing)) = self.rewriting.take() else {
            return;
        };
        let text = said(&writing.text, cx);
        if !text.is_empty() {
            self.editor.update(cx, |editor, cx| {
                editor.rewrite_comment(id, &text, window, cx)
            });
        }
        self.go_to_card_of(id, window, cx);
    }

    fn stop_rewriting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, _)) = self.rewriting.take() {
            self.go_to_card_of(id, window, cx);
        }
    }

    // ----- Commands --------------------------------------------------------

    fn resolve(&mut self, id: StoryId, done: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.resolve_comment(id, done, window, cx)
        });
        if done {
            self.editor
                .update(cx, |editor, cx| editor.set_active_comment(None, cx));
            self.open = None;
            self.focus_text(window, cx);
        }
        cx.notify();
    }

    /// Removes a thread, or a reply.
    pub(super) fn remove(&mut self, id: StoryId, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.thread_of(id, cx);
        self.editor
            .update(cx, |editor, cx| editor.remove_comment(id, window, cx));
        match thread {
            Some(thread) if thread != id => self.go_to_card(thread, window, cx),
            _ => {
                self.open = None;
                self.focus_text(window, cx);
            }
        }
        cx.notify();
    }

    /// The thread at work in.
    pub(super) fn active(&self, cx: &App) -> Which {
        self.editor.read(cx).active_comment()
    }

    /// 上一条 and 下一条: goes to the text of the next thread, whose card
    /// shows.
    pub(super) fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.show_comments(true, cx);
            editor.step_comment(forward, window, cx)
        });
        self.open = self.active(cx).map(Some);
        self.brings_into_view = true;
        cx.notify();
    }

    fn thread_of(&self, id: StoryId, cx: &App) -> Option<StoryId> {
        let comment = self.editor.read(cx).document().comment(id)?;
        Some(comment.reply_to.unwrap_or(id))
    }

    // ----- Focus -----------------------------------------------------------

    /// Alt+F12: from the text to the card of its comment and back.
    pub(super) fn switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_focus(window, cx) {
            self.leave(window, cx);
        } else if let Some(draft) = &self.draft {
            draft.text.update(cx, |text, cx| text.focus(window, cx));
        } else if let Some(id) = self.active(cx) {
            self.go_to_card(id, window, cx);
        } else {
            self.step(true, window, cx);
            if let Some(id) = self.active(cx) {
                self.go_to_card(id, window, cx);
            }
        }
    }

    fn has_focus(&self, window: &Window, cx: &App) -> bool {
        let is_in = |writing: &Writing| writing.text.focus_handle(cx).is_focused(window);
        self.draft.iter().any(is_in)
            || self
                .focus
                .values()
                .any(|(card, _)| card.contains_focused(window, cx))
    }

    /// Esc: from a card back to the text it is on. What was written on it
    /// stays, but for a new comment that says nothing.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rewriting.is_some() {
            return self.stop_rewriting(window, cx);
        }
        self.drop_empty_draft(cx);
        self.open = None;
        self.focus_text(window, cx);
        cx.notify();
    }

    fn focus_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.editor.focus_handle(cx), cx);
    }

    /// Opens a thread's card and puts the focus on it.
    fn go_to_card(&mut self, id: StoryId, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.set_active_comment(Some(id), cx));
        self.open = Some(Some(id));
        self.brings_into_view = true;
        let card = self.card_focus(id, window, cx);
        window.focus(&card, cx);
        cx.notify();
    }

    fn go_to_card_of(&mut self, id: StoryId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(thread) = self.thread_of(id, cx) {
            self.go_to_card(thread, window, cx);
        }
    }

    fn card_focus(
        &mut self,
        id: StoryId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        let (focus, _) = self.focus.entry(id).or_insert_with(|| {
            let focus = cx.focus_handle().tab_stop(true);
            let entered = cx.on_focus_in(&focus, window, move |this, _, cx| {
                this.editor
                    .update(cx, |editor, cx| editor.set_active_comment(Some(id), cx));
            });
            (focus, entered)
        });
        focus.clone()
    }

    fn on_card_key(
        &mut self,
        id: StoryId,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on_card = self.focus.get(&id);
        if !on_card.is_some_and(|(card, _)| card.is_focused(window)) {
            return;
        }
        match event.keystroke.key.as_str() {
            "enter" => {
                if let Some(reply) = self.replies.get(&id) {
                    reply.text.update(cx, |text, cx| text.focus(window, cx));
                }
            }
            key @ ("up" | "down") => {
                self.step(key == "down", window, cx);
                if let Some(id) = self.active(cx) {
                    self.go_to_card(id, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    // ----- Placing ---------------------------------------------------------

    /// Forgets what is about comments that are no more.
    fn tidy(&mut self, cx: &App) {
        let editor = self.editor.read(cx);
        let doc = editor.document();
        let is_there = |id: &StoryId| doc.comment(*id).is_some();
        self.replies.retain(|id, _| is_there(id));
        self.focus.retain(|id, _| is_there(id));
        self.rewriting = self.rewriting.take().filter(|(id, _)| is_there(id));
        self.open = self.open.filter(|open| open.iter().all(is_there));
        if !editor.has_comment_draft() {
            self.draft = None;
        }
    }

    fn hover(&mut self, which: Which, hovered: bool, cx: &mut Context<Self>) {
        let now = match hovered {
            true => Some(which),
            false => self.hovered.filter(|on| *on != which),
        };
        if self.hovered != now {
            self.hovered = now;
            self.editor
                .update(cx, |editor, cx| editor.hover_comment(now.flatten(), cx));
            cx.notify();
        }
    }

    /// The card to be at its text's height, whichever others are there.
    fn pinned(&self, cx: &App) -> Option<Which> {
        match self.active(cx) {
            Some(id) => Some(Some(id)),
            None => self.draft.as_ref().map(|_| None),
        }
    }

    /// The card's height, if it still says what it did when it was measured.
    fn known_height(&self, card: &Card) -> Option<Pixels> {
        let (known, height) = self.placed.get(&card.which)?.height.as_ref()?;
        (known == card && !card.is_open).then_some(*height)
    }

    /// Lays the cards beside the pages in a stack.
    fn beside(
        this: &Entity<Self>,
        places: &CommentPlaces,
        window: &mut Window,
        cx: &mut App,
    ) -> Drawn {
        let width = window.rem_size() * CARD;
        let pinned = this.read(cx).pinned(cx);
        let mut cards = Vec::new();
        for anchor in &places.anchors {
            let card = this.update(cx, |this, cx| this.card(anchor.id, None, window, cx));
            let known = this.read(cx).known_height(&card);
            let (element, height) = match known {
                Some(height) => (None, height),
                None => {
                    let mut element =
                        this.update(cx, |this, cx| this.draw(&card, width, None, window, cx));
                    let height = measure(&mut element, width, window, cx);
                    (Some(element), height)
                }
            };
            this.update(cx, |this, _| {
                let placed = this.placed.entry(card.which).or_default();
                placed.height = Some((card.clone(), height));
            });
            cards.push((card, element, f32::from(height)));
        }
        let by_text: Vec<f32> = (places.anchors.iter())
            .map(|anchor| f32::from((anchor.top + anchor.bottom) / 2. - FIRST_LINE))
            .collect();
        let heights: Vec<f32> = cards.iter().map(|(_, _, height)| *height).collect();
        let at_work = pinned.and_then(|id| cards.iter().position(|(card, ..)| card.which == id));
        let mut wanted = by_text.clone();
        if let Some(at) = at_work {
            let which = places.anchors[at].id;
            let own = px(wanted[at])..px(wanted[at] + heights[at]);
            let lift = this.update(cx, |this, _| this.lift(which, own, places.view));
            wanted[at] -= f32::from(lift);
        }
        let room = f32::from(places.top + EDGE)..f32::from(places.bottom - EDGE);
        let tops = stack(&wanted, &heights, at_work, room);
        let reach = match (tops.last(), heights.last()) {
            (Some(top), Some(height)) => px(top + height) - places.top + EDGE,
            _ => px(0.),
        };
        let mut drawn = Drawn {
            reach,
            ..Drawn::default()
        };
        let motion = moves(cx);
        for (at, (card, element, height)) in cards.into_iter().enumerate() {
            let anchor = &places.anchors[at];
            let offset = this.read(cx).placed.get(&card.which);
            let offset = offset
                .map(|placed| placed.offset.clone())
                .unwrap_or_default();
            let offset = offset.sample(tops[at] - by_text[at], motion.clone(), window, cx);
            let top = px(by_text[at] + offset.value);
            let left = anchor.page_right + BESIDE;
            let is_in_view = top < places.view.bottom() && top + px(height) > places.view.top();
            // The one at work in keeps its focus out of view too.
            if !is_in_view && Some(at) != at_work {
                continue;
            }
            let element = element.unwrap_or_else(|| {
                let mut element =
                    this.update(cx, |this, cx| this.draw(&card, width, None, window, cx));
                measure(&mut element, width, window, cx);
                element
            });
            if Some(at) == at_work {
                drawn.line = Some(Line {
                    from: point(
                        anchor.text_right + px(6.),
                        (anchor.top + anchor.bottom) / 2.,
                    ),
                    page_right: anchor.page_right,
                    to: point(left, top + FIRST_LINE),
                    color: card.color,
                });
            }
            drawn.elements.push((element, point(left, top)));
        }
        let cards: Vec<_> = (tops.iter().zip(&heights))
            .map(|(top, height)| *top..top + height)
            .collect();
        let room = f32::from(places.top + EDGE)..f32::from(places.bottom - EDGE);
        Self::notes(this, places, &cards, room, &mut drawn, window, cx);
        this.update(cx, |this, _| {
            let shown = |which: &Which| places.anchors.iter().any(|anchor| anchor.id == *which);
            this.placed.retain(|which, _| shown(which));
        });
        drawn
    }

    /// Puts the notes about what was formatted anew where the cards leave
    /// room for them by their text.
    fn notes(
        this: &Entity<Self>,
        places: &CommentPlaces,
        cards: &[std::ops::Range<f32>],
        room: std::ops::Range<f32>,
        drawn: &mut Drawn,
        window: &mut Window,
        cx: &mut App,
    ) {
        let height = NOTE.to_pixels(window.rem_size());
        let wanted: Vec<f32> = (places.notes.iter())
            .map(|note| f32::from((note.top + note.bottom - height) / 2.))
            .collect();
        let tops = fit_between(&wanted, &vec![height.into(); wanted.len()], cards, room);
        for (note, top) in places.notes.iter().zip(tops) {
            let Some(top) = top.map(px) else {
                continue;
            };
            if top > places.view.bottom() || top + height < places.view.top() {
                continue;
            }
            let width = window.rem_size() * CARD;
            let mut element = this.update(cx, |this, cx| this.draw_note(&note.change, cx));
            measure(&mut element, width, window, cx);
            let at = point(note.page_right + BESIDE, top);
            drawn.elements.push((element, at));
        }
    }

    /// Puts a bubble at the page's edge for each comment, and the card of
    /// the open one over the page.
    fn over(
        this: &Entity<Self>,
        places: &CommentPlaces,
        window: &mut Window,
        cx: &mut App,
    ) -> Drawn {
        let view = places.view;
        let wanted: Vec<f32> = (places.anchors.iter())
            .map(|anchor| f32::from((anchor.top + anchor.bottom - BUBBLE) / 2.))
            .collect();
        let heights = vec![f32::from(BUBBLE); wanted.len()];
        let room = f32::from(places.top)..f32::from(places.bottom);
        let tops = stack(&wanted, &heights, None, room);
        let mut drawn = Drawn::default();
        let mut open = None;
        for (anchor, top) in places.anchors.iter().zip(tops) {
            // Where the page's edge is not in sight it is not either: over
            // the text it would cover that.
            let at = point(anchor.page_right - BUBBLE / 2., px(top));
            if this.read(cx).open == Some(anchor.id) {
                open = Some((anchor, at));
            }
            if at.y > view.bottom() || at.y + BUBBLE < view.top() {
                continue;
            }
            let mut bubble = this.update(cx, |this, cx| {
                let card = this.card(anchor.id, None, window, cx);
                this.bubble(&card, cx)
            });
            measure(&mut bubble, BUBBLE, window, cx);
            drawn.elements.push((bubble, at));
        }
        let Some((anchor, bubble)) = open else {
            return drawn;
        };
        let width = (window.rem_size() * CARD).min(view.size.width - EDGE * 2.);
        let most = view.size.height - EDGE * 2.;
        let mut element = this.update(cx, |this, cx| {
            let card = this.card(anchor.id, Some(anchor.id), window, cx);
            this.draw(&card, width, Some(most), window, cx)
        });
        let height = measure(&mut element, width, window, cx);
        // Clear of the text it is on, and of the other bubbles.
        let below = anchor.bottom + px(6.);
        let above = anchor.top - px(6.) - height;
        let top = match below + height > view.bottom() - EDGE {
            true if above >= view.top() + EDGE => above,
            true => (view.bottom() - EDGE - height).max(view.top() + EDGE),
            false => below,
        };
        let most = view.right() - kernova_editor::SCROLLBAR_WIDTH - px(4.) - width;
        let left = (bubble.x - px(8.) - width).min(most);
        let left = left.max(view.left() + EDGE);
        drawn.elements.push((element, point(left, top)));
        drawn
    }

    /// How far up from its text the card at work in goes, for all of it to
    /// be in view. The text stays where it is.
    fn lift(
        &mut self,
        which: Which,
        card: std::ops::Range<Pixels>,
        view: Bounds<Pixels>,
    ) -> Pixels {
        if std::mem::take(&mut self.brings_into_view) {
            let past = card.end + EDGE - view.bottom();
            let spare = card.start - EDGE - view.top();
            self.lifted = Some((which, past.min(spare).max(px(0.))));
        }
        self.lifted = self.lifted.filter(|(lifted, _)| *lifted == which);
        self.lifted.map_or(px(0.), |(_, by)| by)
    }

    /// Tells the editor how far the cards reach.
    fn tell_reach(&self, reach: Pixels, window: &Window, cx: &mut Context<Self>) {
        let editor = self.editor.clone();
        let cards = CardColumn {
            width: window.rem_size() * COLUMN,
            reach,
            motion: moves(cx),
        };
        cx.defer(move |cx| editor.update(cx, |editor, cx| editor.set_comment_column(cards, cx)));
    }
}

impl Render for CommentCards {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tidy(cx);
        let accent = component::ActiveTheme::theme(&**cx).primary;
        let width = window.rem_size() * COLUMN;
        let motion = moves(cx);
        self.editor.update(cx, |editor, cx| {
            editor.keep_author_colors_off(accent);
            let cards = CardColumn {
                width,
                motion,
                reach: editor.comment_column().reach,
            };
            editor.set_comment_column(cards, cx);
        });
        div()
            .id("comments")
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &LeaveComment, window, cx| this.leave(window, cx)))
            .absolute()
            .inset_0()
            .child(CardLayer { cards: cx.entity() })
    }
}

/// How cards and pages move as things stand.
fn moves(cx: &App) -> Transition {
    let time = match neo_look::motion(cx) {
        Motion::Full => neo_look::BASE,
        Motion::Reduced | Motion::Off => Duration::ZERO,
    };
    Transition::new(time).ease(neo_look::ease_out_quint)
}

fn measure(element: &mut AnyElement, width: Pixels, window: &mut Window, cx: &mut App) -> Pixels {
    let room = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
    element.layout_as_root(room, window, cx).height
}

/// What a text says, without the space around it.
fn said(text: &Entity<TextareaState>, cx: &App) -> String {
    text.read(cx).value().trim().to_owned()
}

/// The paragraphs of a comment that says `text`.
fn paragraphs(text: &str) -> Vec<Paragraph> {
    text.lines()
        .map(|line| Paragraph::with_text(line).with_style(StyleId::COMMENT_TEXT))
        .collect()
}

/// The line from the text to the card at work in. It starts in the margin:
/// under the text it would look like an underline.
struct Line {
    from: Point<Pixels>,
    page_right: Pixels,
    to: Point<Pixels>,
    color: Hsla,
}

/// The cards of a frame, each with where it is in the window.
#[derive(Default)]
struct Drawn {
    elements: Vec<(AnyElement, Point<Pixels>)>,
    line: Option<Line>,
    reach: Pixels,
}

/// Draws the cards. It comes after the editor, which knows only once it is
/// laid out where on the pages the comments are.
struct CardLayer {
    cards: Entity<CommentCards>,
}

impl Element for CardLayer {
    type RequestLayoutState = ();
    type PrepaintState = Drawn;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Drawn {
        let editor = self.cards.read(cx).editor.clone();
        let places = editor.read(cx).comment_places();
        let mut drawn = match &places {
            Some(places) if places.is_beside => {
                CommentCards::beside(&self.cards, places, window, cx)
            }
            Some(places) => CommentCards::over(&self.cards, places, window, cx),
            None => Drawn::default(),
        };
        if editor.read(cx).comment_column().reach != drawn.reach {
            self.cards
                .update(cx, |cards, cx| cards.tell_reach(drawn.reach, window, cx));
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (element, at) in &mut drawn.elements {
                element.prepaint_at(*at, window, cx);
            }
        });
        drawn
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        drawn: &mut Drawn,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(line) = &drawn.line {
                line.paint(window);
            }
            for (element, _) in &mut drawn.elements {
                element.paint(window, cx);
            }
        });
    }
}

impl Line {
    /// Across the margin to the page's edge, then to the card.
    fn paint(&self, window: &mut Window) {
        let mut path = PathBuilder::stroke(px(1.));
        path.move_to(self.from);
        path.line_to(point(self.page_right.max(self.from.x), self.from.y));
        path.line_to(self.to);
        if let Ok(path) = path.build() {
            window.paint_path(path, self.color.opacity(0.7));
        }
    }
}

impl Workspace {
    pub(super) fn new_comment(
        &mut self,
        _: &NewComment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.comments
            .update(cx, |comments, cx| comments.begin(window, cx));
    }

    pub(super) fn go_to_comment(
        &mut self,
        _: &GoToComment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.comments
            .update(cx, |comments, cx| comments.switch(window, cx));
    }
}
